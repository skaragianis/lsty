//! The text line of the status line: the one filter text, whose list
//! follows it, or the last text typed that parsed, and the prompts that
//! share its keys.

use std::{borrow::Cow, ops::Range};

use lsty_core::{
    case::lower,
    keys::{Action, Fed, Outcome},
    query::{in_open_quote, split_sigil, state_words},
    todotxt::starts_key,
};

use crate::{
    field::{Field, Stop},
    filter::Filter,
    line::{Line, LineKind},
    model::Model,
    msg::Cmd,
    text::{width, width_of},
};

/// The most steps `undo_filter` takes back: enough for any one session,
/// without growing without bound.
const FILTER_UNDO_LIMIT: usize = 100;

impl Model {
    /// `search`: opens the prompt with the filter text, a space after it
    /// so that the next word typed is a term of its own.
    pub(crate) fn open_search(&mut self) {
        let text = self.search_fill();
        let kind = LineKind::Search(self.search.clone(), None);
        self.line = Some(Line::new(kind, &text));
        self.session.prefill(!text.is_empty());
    }

    /// What the search prompt opens with: the filter text, with a
    /// trailing space when it is not empty.
    fn search_fill(&self) -> String {
        if self.search.is_empty() {
            String::new()
        } else {
            format!("{} ", self.search.text())
        }
    }

    /// The filter text as the view reads it now: the last text typed
    /// into an open search that parsed, else the filter text kept.
    pub(crate) fn effective_filter(&self) -> &Filter {
        match &self.line {
            Some(Line {
                kind: LineKind::Search(parsed, _),
                ..
            }) => parsed,
            _ => &self.search,
        }
    }

    /// Replaces the filter text, remembering the old one so `undo_filter`
    /// can bring it back, and keeping the new one in the `/` history.
    /// Does nothing when `filter` is no different.
    pub(crate) fn set_filter(&mut self, filter: Filter) {
        if filter.text() == self.search.text() {
            return;
        }
        self.filter_undo
            .push(std::mem::replace(&mut self.search, filter));
        if self.filter_undo.len() > FILTER_UNDO_LIMIT {
            self.filter_undo.remove(0);
        }
        let text = self.search.text().to_owned();
        self.remember_search(&text);
    }

    /// `undo_filter` (`<Esc>`, `<C-l>`): takes back the last change to the
    /// filter text, whatever made it. With nothing to take back it does
    /// nothing.
    pub(crate) fn undo_filter(&mut self) {
        let Some(before) = self.filter_undo.pop() else {
            return;
        };
        self.search = before;
        self.refresh();
    }

    /// Closes the text line, whichever it is.
    pub(crate) fn close_input(&mut self) {
        if self.choosing.is_none() {
            self.end_preview();
        }
        self.line = None;
        self.session.typed();
        self.reset_keys();
    }

    /// Drops term `at` of the filter text, which a chip click comes to.
    pub(crate) fn drop_filter_term(&mut self, at: usize) {
        if at >= self.search.terms().len() {
            return;
        }
        self.set_filter(self.search.splice(&[at], Vec::new()));
        self.refresh();
    }

    /// `Enter` on the search: the typed text becomes the filter text.
    /// Text that does not parse leaves the prompt open. The field is
    /// parsed here, not taken from the line's last parse, which runs
    /// after the key's action and so lags text that came with the Enter.
    fn keep_search(&mut self) {
        let typed = self.line.as_ref().map_or_default(|l| l.field.text());
        let Ok(filter) = Filter::parse(typed) else {
            return;
        };
        self.set_filter(filter);
        self.close_input();
        self.rebuild_panels();
        self.scroll_panels();
    }

    /// Takes the keys that the command table made of a stroke while the
    /// text line is open, and narrows the list to the new text when it
    /// is the search.
    pub(crate) fn prompt_keys(&mut self, fed: Fed) -> Vec<Cmd> {
        let action = self.prompt_action_of(fed.outcome);
        if !fed.text.is_empty() {
            self.session.typed();
        }
        self.in_line(action, |field| {
            for stroke in fed.text {
                field.typed(stroke);
            }
        })
    }

    /// Puts pasted text into the open text line.
    pub(crate) fn paste_line(&mut self, text: &str) {
        self.session.typed();
        drop(self.in_line(None, |field| field.paste(text)));
    }

    /// Changes the text of the open line by `put`, then does `action`: what
    /// follows the typing of a key, and the paste of a text.
    fn in_line(
        &mut self,
        action: Option<Action>,
        put: impl FnOnce(&mut Field),
    ) -> Vec<Cmd> {
        let searching = self
            .line
            .as_ref()
            .is_some_and(|l| matches!(l.kind, LineKind::Search(..)));
        let completing = matches!(
            action,
            Some(Action::CompleteNext | Action::CompletePrev)
        );
        if !completing && let Some(line) = &mut self.line {
            line.close_strip(action == Some(Action::Close));
            self.preview_completed();
        }
        if let Some(line) = &mut self.line {
            put(&mut line.field);
        }
        let mut cmds = Vec::new();
        if let Some(action) = action {
            cmds = self.prompt_action(action);
        }
        if let Some(Line {
            kind: LineKind::Search(parsed, error),
            field,
            ..
        }) = &mut self.line
        {
            match Filter::parse(field.text()) {
                Ok(filter) => {
                    *parsed = filter;
                    *error = None;
                }
                Err(e) => *error = Some(e),
            }
        }
        if searching {
            self.reshow();
        }
        self.keep_refusal();
        cmds
    }

    /// The action a key has on the text line; while candidates are
    /// shown, the arrows move through them.
    fn prompt_action_of(&self, outcome: Outcome) -> Option<Action> {
        let Outcome::Matched { action, .. } = outcome else {
            return None;
        };
        let Some(comp) = self.line.as_ref().and_then(|l| l.comp.as_ref())
        else {
            return Some(action);
        };
        let sideways =
            matches!(action, Action::CursorLeft | Action::CursorRight);
        Some(if sideways && !comp.stepped() {
            action
        } else {
            menu(action)
        })
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the prompt takes only the editing actions"
    )]
    fn prompt_action(&mut self, action: Action) -> Vec<Cmd> {
        if !matches!(action, Action::HistoryPrev | Action::HistoryNext) {
            self.session.typed();
        }
        match action {
            Action::HistoryPrev | Action::HistoryNext => {
                self.recall_step(action);
            }
            Action::Execute => match self.line.as_ref().map(|l| &l.kind) {
                Some(LineKind::Command) => return self.execute_line(),
                Some(LineKind::Tasks(_)) => self.execute_prompt(),
                _ => self.keep_search(),
            },
            Action::Cancel => {
                if matches!(
                    self.line.as_ref().map(|l| &l.kind),
                    Some(LineKind::Command)
                ) {
                    self.exit_visual();
                }
                self.close_input();
            }
            Action::CompleteNext | Action::CompletePrev => {
                self.complete(action);
            }
            _ => {
                if let Some(line) = &mut self.line {
                    line.field.act(action);
                }
            }
        }
        Vec::new()
    }

    /// What completes `word` in a filter term: nothing inside a quoted
    /// phrase or name left open in `before`, the projects or the contexts
    /// for a word with a sigil, the paths for `file:`, the states for a
    /// word that starts `is:` or one of its starts, the values of the key
    /// for any other `key:`.
    pub(crate) fn search_pool(
        &mut self,
        word: &str,
        before: &str,
    ) -> Cow<'_, [String]> {
        if in_open_quote(before) {
            Cow::default()
        } else if let Some((kind, _)) = split_sigil(word) {
            self.name_pool(kind).spelled.as_slice().into()
        } else if word.starts_with("file:") {
            self.file_pool(word).into()
        } else if starts_state(word) {
            Cow::Owned(state_words().map(|w| format!("is:{w}")).collect())
        } else if let Some((key, _)) =
            word.split_once(':').filter(|_| starts_key(word.as_bytes()))
        {
            self.value_pool(key).into()
        } else {
            Cow::default()
        }
    }

    /// Where the text cursor is on the screen, when the field of
    /// INSERT mode or the prompt is open.
    pub(crate) fn cursor_at(&self) -> Option<(u16, u16)> {
        if self.edit.is_some() {
            return self.field_cursor();
        }
        if self.typing_help() {
            return self.help_cursor();
        }
        if self.typing_theme() {
            return self.theme_cursor();
        }
        let line = self.line.as_ref()?;
        let start = width(&self.status_start());
        let x = start + width_of(line.kind.label()) + line.field.cells();
        let y = self.height.checked_sub(1)?;
        Some((u16::try_from(x).ok()?.min(self.width.saturating_sub(1)), y))
    }
}

/// Whether `word` is `is:` or a start of it, or starts with it, in any case.
fn starts_state(word: &str) -> bool {
    let low = lower(word);
    !word.is_empty() && ("is:".starts_with(&low) || low.starts_with("is:"))
}

/// What a key does while candidates are shown: the arrows move through
/// them (`Left` and `Right` only once a candidate is in the text).
#[expect(clippy::wildcard_enum_match_arm, reason = "only the arrows change")]
const fn menu(action: Action) -> Action {
    match action {
        Action::CursorRight | Action::HistoryNext => Action::CompleteNext,
        Action::CursorLeft | Action::HistoryPrev => Action::CompletePrev,
        other => other,
    }
}

/// Where the alternative under the cursor of a filter term starts and
/// ends: within the term from `from` to `to`, after a leading `-` and
/// the last `|` before the cursor, up to the next `|`.
pub(crate) fn alternative(field: &Field, term: &Range<Stop>) -> Range<Stop> {
    let at = field.cursor();
    let mut pieces = field.pieces_in(term.clone());
    let bar = |(_, text): &(Range<Stop>, &str)| text.contains('|');
    let dash = pieces.clone().next().filter(|(_, t)| t.starts_with('-'));
    let before = pieces.clone().take_while(|(p, _)| p.start < at);
    let start = before
        .filter(bar)
        .last()
        .or(dash)
        .map_or(term.start, |p| p.0.end);
    let end = pieces.find(|p| p.0.start >= at && bar(p));
    start..end.map_or(term.end, |p| p.0.start)
}

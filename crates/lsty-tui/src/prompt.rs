//! The prompts of `gd`, `gt` and `gT`: a line in the status line that
//! asks for one thing and writes it to the tasks it was opened on.

use std::borrow::Cow;

use lsty_core::{
    case::lower,
    dates::Clock,
    errs::{self, Code},
    keys::Action,
    list::{Snapshot, Task, TaskId},
    ops::{self, Env, Landing, Outcome, Target},
    theme::{Parts, Slot},
    todotxt::{Kind as TokenKind, SEPARATORS},
};
use ratatui::layout::Rect;

use crate::{
    actions::{Chosen, places},
    cmdpool::filter_span,
    complete::{Candidate, Put, ring},
    counts::ids_of,
    field::{Field, is_sep},
    history::Again,
    line::{Line, LineKind},
    messages,
    model::Model,
    press::{Answer, Summary, decide},
    search::alternative,
    text::{Span, fit, pad, put, width, width_of},
    track::{Place, landed_at},
};

/// The keys a tag may have that completion offers.
pub(crate) const KNOWN_KEYS: [&str; 6] =
    ["due:", "t:", "rec:", "file:", "id:", "dep:"];

/// What stands between two candidates.
const GAP: &str = "  ";

/// What a prompt asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `set_due`: a fuzzy date; empty clears the date.
    SetDue,
    /// `add_tag`: tags to add.
    AddTag,
    /// `remove_tag`: tags to remove.
    RemoveTag,
}

impl Kind {
    /// The action that opens the prompt.
    pub(crate) const fn action(self) -> Action {
        match self {
            Self::SetDue => Action::SetDue,
            Self::AddTag => Action::AddTag,
            Self::RemoveTag => Action::RemoveTag,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::SetDue => "due: ",
            Self::AddTag => "tag: ",
            Self::RemoveTag => "untag: ",
        }
    }

    /// What `<CR>` does, for its hint.
    const fn enter(self) -> &'static str {
        match self {
            Self::SetDue => "set",
            Self::AddTag => "add",
            Self::RemoveTag => "remove",
        }
    }

    /// Whether an empty text closes the prompt without a write.
    const fn needs_text(self) -> bool {
        !matches!(self, Self::SetDue)
    }
}

/// The candidates for the word under the cursor, and which one is in
/// the text. At 0 the word is as typed; at `i` it is the `i`-th
/// candidate.
#[derive(Debug)]
pub(crate) struct Completion {
    from: usize,
    to: usize,
    typed: String,
    cands: Vec<Candidate>,
    at: usize,
}

impl Completion {
    /// Moves `by` places round the list and puts that word in `field`.
    pub(crate) fn step(&mut self, field: &mut Field, by: isize) {
        self.at = ring(self.at, by, self.cands.len() + 1);
        let word = self.chosen().unwrap_or(self.typed.as_str());
        field.replace(self.from, self.to, word);
        self.to = field.cursor;
    }

    /// The candidate in the text, if one is.
    pub(crate) fn chosen(&self) -> Option<&str> {
        let i = self.at.checked_sub(1)?;
        let Put::Text(text) = &self.cands.get(i)?.put else {
            return None;
        };
        Some(text)
    }

    /// Whether a candidate rather than the typed word is in the text.
    pub(crate) const fn stepped(&self) -> bool {
        self.at > 0
    }

    /// The candidates that fit in `w` cells, from one that leaves the
    /// candidate in the text in sight.
    pub(crate) fn spans(&self, w: usize) -> Vec<Span<'_>> {
        let first = self.first_shown(w);
        let mut out = Vec::new();
        for (i, cand) in self.cands.iter().enumerate().skip(first) {
            if i > first {
                out.push(Span::new(GAP, None));
            }
            let slot = if i + 1 == self.at {
                Slot::Selection
            } else {
                Parts::default().word(&cand.label)
            };
            out.push(Span::new(cand.label.as_str(), Some(slot)));
        }
        out
    }

    /// The first candidate shown: as many as fit before the one in the
    /// text, which ends within `w` cells, or one cell less when later
    /// candidates follow and `fit` ends the line with an ellipsis.
    fn first_shown(&self, w: usize) -> usize {
        let Some(at) = self.at.checked_sub(1) else {
            return 0;
        };
        let gap = width_of(GAP);
        let room = w.saturating_sub(usize::from(at + 1 < self.cands.len()));
        let mut used = self.cands.get(at).map_or(0, |c| width_of(&c.label));
        let mut first = at;
        while let Some(prev) = first.checked_sub(1) {
            used +=
                gap + self.cands.get(prev).map_or(0, |c| width_of(&c.label));
            if used > room {
                break;
            }
            first = prev;
        }
        first
    }
}

/// A prompt that is open on tasks fixed when it opened.
#[derive(Debug)]
pub(crate) struct Prompt {
    /// What the prompt writes.
    kind: Kind,
    /// The count the prompt was opened with.
    count: usize,
    /// The lines of the tasks, as they stand in the reading drawn.
    places: Vec<Place>,
}

impl LineKind {
    /// What the status line shows before the text of the line.
    pub(crate) const fn label(&self) -> &'static str {
        match self {
            Self::Search(..) => "/",
            Self::Command => ":",
            Self::Tasks(prompt) => prompt.kind.label(),
        }
    }

    /// What `<CR>` does on the line, for its hint.
    pub(crate) const fn enter(&self) -> &'static str {
        match self {
            Self::Search(..) => "keep",
            Self::Command => Action::Execute.hint(),
            Self::Tasks(prompt) => prompt.kind.enter(),
        }
    }
}

impl Model {
    /// Opens the prompt of `kind` on the task under the cursor, or
    /// `count` tasks from it, unless one of them is archived.
    pub(crate) fn open_prompt(&mut self, kind: Kind, count: usize) {
        if self.refused(kind.action(), count) {
            return;
        }
        let tasks = self.tasks_of(count);
        let count = self.count_for(count, tasks.len());
        let places = places(&self.snap, &tasks);
        let prompt = Prompt {
            kind,
            count,
            places,
        };
        self.line = Some(Line::new(LineKind::Tasks(prompt), ""));
    }

    /// Takes the lines of the prompt's tasks to a new reading. If any of
    /// them changed, the prompt has no tasks left to write on.
    pub(crate) fn land_prompt(&mut self, old: &Snapshot) {
        if let Some(Line {
            kind: LineKind::Tasks(prompt),
            comp,
            ..
        }) = &mut self.line
        {
            // an open menu shows labels of the old reading
            *comp = None;
            let landing = Landing::of(old, &self.snap);
            prompt.places = prompt
                .places
                .iter()
                .map(|at| landed_at(&landing, *at))
                .collect::<Option<_>>()
                .unwrap_or_default();
        }
    }

    /// The tasks of the prompt.
    fn prompt_tasks(&self) -> Vec<TaskId> {
        let Some(Line {
            kind: LineKind::Tasks(prompt),
            ..
        }) = &self.line
        else {
            return Vec::new();
        };
        prompt
            .places
            .iter()
            .filter_map(|&(source, nr)| self.snap.at(source, nr))
            .map(Task::task_id)
            .collect()
    }

    /// `execute`: one operation over the tasks. On an error the prompt
    /// stays open with its text, unless the list changed.
    pub(crate) fn execute_prompt(&mut self) {
        let Some(Line {
            kind: LineKind::Tasks(prompt),
            field,
            ..
        }) = &self.line
        else {
            return;
        };
        let (kind, count) = (prompt.kind, prompt.count);
        let text = field.text().trim_matches(is_sep).to_owned();
        let tasks = self.prompt_tasks();
        if tasks.is_empty() {
            self.close_input();
            self.say_changed();
            return;
        }
        if text.is_empty() && kind.needs_text() {
            self.close_input();
            return;
        }
        let chosen = self.chosen(&tasks);
        let mut kept = None;
        self.ending(&tasks, |m| {
            let result = m.attempt(|env| write(env, kind, &chosen, &text));
            if !result
                .as_ref()
                .is_err_and(|e| e.code() != Code::ExpectMismatch)
            {
                m.close_input();
            }
            kept = m.took(result);
            kept.is_some()
        });
        if let Some(kept) = kept {
            self.again = Some(Again::Prompt { kind, count, text });
            self.summarize(chosen.len(), kept);
        }
    }

    /// `repeat` of a prompt's action: the same text over the tasks under
    /// the cursor, without opening the prompt. One that changes nothing
    /// says why, and leaves what `.` repeats alone.
    pub(crate) fn repeat_prompt(
        &mut self,
        kind: Kind,
        count: usize,
        text: String,
    ) {
        let rows = self.picked_rows(count);
        let s = Summary::of(&self.snap, self.clock.today(), self.cursor, rows);
        let answer = decide(kind.action(), self, &s);
        let chosen = self.chosen(&ids_of(rows));
        if let Answer::Refused(why) = answer {
            self.refuse(why, &chosen);
            return;
        }
        let result = self.attempt(|env| write(env, kind, &chosen, &text));
        let Some(kept) = self.took(result) else {
            return;
        };
        self.again = Some(Again::Prompt { kind, count, text });
        self.summarize(chosen.len(), kept);
    }

    /// Takes what a prompt's action or a move did: one that changed nothing
    /// says why in the alert tone, with what to do about it when it was typed
    /// wrong. Once it wrote, the number of its tasks it left as they were.
    pub(crate) fn took(
        &mut self,
        result: errs::Result<(Outcome, Clock)>,
    ) -> Option<usize> {
        let kept = match &result {
            Ok((outcome, _)) if !outcome.no_op() => Some(unchanged(outcome)),
            Err(e) if matches!(e.code(), Code::Usage | Code::InvalidValue) => {
                self.fail_hinted(e);
                return None;
            }
            Ok(_) | Err(_) => None,
        };
        if self.settle(result).is_some() && kept.is_none() {
            self.message.tone = messages::Tone::Alert;
        }
        kept
    }

    /// Replaces the messages of several tasks, `kept` of them left as
    /// they were, by a count when they do not fit the status line.
    fn summarize(&mut self, n: usize, kept: usize) {
        let Some(shown) = self.message.text().map(str::to_owned) else {
            return;
        };
        self.message.put(None);
        let used = width(&self.status_base());
        let room = usize::from(self.width).saturating_sub(used + 2);
        let long = width_of(&shown) > room;
        self.message.say(if n > 1 && long {
            let changed =
                format!("{} changed", ops::counted(n - kept, "task"));
            if kept == 0 {
                changed
            } else {
                format!("{changed}; {} unchanged", ops::counted(kept, "task"))
            }
        } else {
            shown
        });
    }

    /// `complete_next` and `complete_prev`: the word under the cursor
    /// takes the next or the previous candidate.
    pub(crate) fn complete(&mut self, action: Action) {
        let by = if action == Action::CompletePrev {
            -1
        } else {
            1
        };
        if self.line.as_ref().is_some_and(|l| l.comp.is_none()) {
            let comp = self.start_completion();
            if let Some(line) = &mut self.line {
                line.comp = comp;
            }
        }
        if let Some(Line {
            field,
            comp: Some(comp),
            ..
        }) = &mut self.line
        {
            comp.step(field, by);
        }
        self.preview_completed();
    }

    /// Notes for the hint of `<Tab>` whether the key would start anything.
    /// With candidates open the key moves through them, whatever a new start
    /// would find.
    pub(crate) fn note_candidates(&mut self) {
        let Some(line) = &self.line else { return };
        let key = line.comp.is_none().then(|| {
            (line.field.text(), line.field.cursor, self.snap.serial())
        });
        if line.noted == key {
            return;
        }
        let none = key.is_some() && self.start_completion().is_none();
        if let Some(line) = &mut self.line {
            line.no_candidates = none;
            line.noted = key;
        }
    }

    /// Starts the candidates for the word under the cursor; in a filter
    /// term, for the alternative of the term under the cursor.
    fn start_completion(&mut self) -> Option<Completion> {
        let line = self.line.as_ref()?;
        let field = &line.field;
        let terms = match &line.kind {
            LineKind::Search(..) => Some(field.word_span()),
            LineKind::Command => filter_span(field),
            LineKind::Tasks(_) => None,
        };
        let is_filter =
            matches!(line.kind, LineKind::Search(..) | LineKind::Command);
        let (from, to) = terms.map_or_else(
            || field.word_span(),
            |span| alternative(field, span),
        );
        let typed = field.slice(from, to);
        let before = field.slice(0, from);
        let pool = match (&line.kind, terms) {
            (LineKind::Command, Some((start, _))) => {
                let quoted = field.slice(start, from);
                self.search_pool(&typed, &quoted)
            }
            (LineKind::Search(..), _) => self.search_pool(&typed, &before),
            (LineKind::Tasks(prompt), _) => {
                let kind = prompt.kind;
                self.pool(kind, &typed)
            }
            (LineKind::Command, None) => self.command_pool(&typed, &before),
        };
        let texts = matching(&pool, &typed);
        let mut cands = self.labelled(texts);
        if is_filter {
            self.quote_name_puts(&typed, &mut cands);
        }
        (!cands.is_empty()).then_some(Completion {
            from,
            to,
            typed,
            cands,
            at: 0,
        })
    }

    /// In a filter term, rewrites a name candidate's `put` to the form
    /// that reads back as itself, so a name with a `|` or a byte that
    /// is not UTF-8 still spells as one name once accepted; the label
    /// stays the plain form, for reading.
    fn quote_name_puts(&mut self, typed: &str, cands: &mut [Candidate]) {
        let Some(sigil) =
            typed.chars().next().filter(|c| matches!(c, '+' | '@'))
        else {
            return;
        };
        let kind = if sigil == '@' {
            TokenKind::Context
        } else {
            TokenKind::Project
        };
        for cand in cands {
            if let Put::Text(text) = cand.put.clone() {
                cand.put = Put::Text(self.name_put(kind, &text));
            }
        }
    }

    /// Labels the candidates of the open prompt again, for the rows now
    /// shown.
    pub(crate) fn relabel_prompt(&mut self) {
        let Some(comp) = self.line.as_ref().and_then(|l| l.comp.as_ref())
        else {
            return;
        };
        let texts = comp
            .cands
            .iter()
            .filter_map(|c| match &c.put {
                Put::Text(text) => Some(text.clone()),
                Put::NeedsId(_) => None,
            })
            .collect();
        let cands = self.labelled(texts);
        if let Some(comp) = self.line.as_mut().and_then(|l| l.comp.as_mut()) {
            comp.cands = cands;
        }
    }

    /// What can complete `word` in the prompt of `kind`.
    fn pool(&mut self, kind: Kind, word: &str) -> Cow<'_, [String]> {
        match kind {
            Kind::SetDue => Cow::default(),
            Kind::AddTag => match word.chars().next() {
                Some('+' | '@') => self.name_pool(word).into(),
                _ => Cow::Owned(KNOWN_KEYS.map(String::from).into()),
            },
            Kind::RemoveTag => self.tokens_of_tasks().into(),
        }
    }

    /// The tokens other than words of the prompt's tasks, as written.
    fn tokens_of_tasks(&self) -> Vec<String> {
        self.prompt_tasks()
            .into_iter()
            .filter_map(|id| self.snap.task(id))
            .flat_map(|task| self.snap.line(task).tokens())
            .filter(|t| t.kind != TokenKind::Word)
            .map(|t| errs::lossy(t.name_text()))
            .collect()
    }

    /// The line above the status line: the candidates of the prompt, or
    /// its error, or why the search does not parse.
    fn above(&self) -> Option<Vec<Span<'_>>> {
        let line = self.line.as_ref()?;
        if let Some(comp) = &line.comp {
            return Some(comp.spans(usize::from(self.width)));
        }
        if let LineKind::Search(_, Some(error)) = &line.kind {
            let message = messages::hinted(error);
            return Some(vec![Span::new(message, Some(Slot::Error))]);
        }
        let message = self.message.text()?;
        (self.message.tone == messages::Tone::Alert)
            .then(|| vec![Span::new(message, Some(Slot::Error))])
    }

    /// Draws what the prompt has to say on row `y`, over the list.
    pub(crate) fn draw_above(
        &self,
        buf: &mut ratatui::buffer::Buffer,
        at: (u16, u16),
    ) {
        let Some(spans) = self.above() else {
            return;
        };
        let (cells, y) = at;
        let w = usize::from(cells);
        let mut line = fit(spans, w);
        pad(&mut line, w, None);
        crate::draw::clear(buf, Rect::new(0, y, cells, 1), &self.styles);
        put(buf, (0, y), w, &line, &self.styles);
    }
}

/// The candidates of `pool` that match `word`, whatever the case (see
/// [`rank`]): the word itself first, then those that start with it,
/// then names matched at a part, then those that hold it anywhere, each
/// group in byte order, each candidate once.
pub(crate) fn matching(pool: &[String], word: &str) -> Vec<String> {
    let typed = word;
    let word = lower(word);
    let mut out: Vec<(bool, Rank, String)> = pool
        .iter()
        .filter_map(|c| {
            rank(&lower(c), &word).map(|r| (c != typed, r, c.clone()))
        })
        .collect();
    out.sort();
    out.dedup();
    out.into_iter().map(|(.., c)| c).collect()
}

/// How a candidate matches a typed word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// The candidate starts with the word.
    Start,
    /// A part of a `+` or `@` name after `.` or `/` starts with the word
    /// after its sigil: `@r` matches `@people.russ`.
    Part,
    /// The candidate holds the word (for a `+` or `@` word, its name holds
    /// the word after the sigil): `+ork` matches `+work`.
    Anywhere,
}

/// How `candidate` matches `word`, both in lower case; `None` when it
/// does not.
fn rank(candidate: &str, word: &str) -> Option<Rank> {
    if candidate.starts_with(word) {
        return Some(Rank::Start);
    }
    let mut chars = word.chars();
    let (name, rest) = match chars.next().filter(|c| matches!(c, '+' | '@')) {
        Some(sigil) => (candidate.strip_prefix(sigil)?, chars.as_str()),
        None => (candidate, word),
    };
    if name
        .match_indices(SEPARATORS)
        .any(|(i, _)| name[i + 1..].starts_with(rest))
    {
        return Some(Rank::Part);
    }
    name.contains(rest).then_some(Rank::Anywhere)
}

/// The operation of the prompt over the tasks.
fn write(
    env: &Env<'_>,
    kind: Kind,
    tasks: &[Chosen],
    text: &str,
) -> errs::Result<Outcome> {
    let targets: Vec<Target> = tasks.iter().map(Chosen::target).collect();
    match kind {
        Kind::SetDue => ops::due(env, &targets, text),
        Kind::AddTag => ops::tag(env, &targets, &words(text)),
        Kind::RemoveTag => ops::untag(env, &targets, &words(text)),
    }
}

/// How many of the tasks `outcome` is about it left as they were.
fn unchanged(outcome: &Outcome) -> usize {
    fn line(snap: &Snapshot, id: TaskId) -> Option<&[u8]> {
        snap.task(id).map(|t| snap.line(t).raw())
    }
    let (read, after) = (outcome.read(), outcome.after());
    outcome
        .before()
        .iter()
        .zip(outcome.tasks())
        .filter(|&(&was, &now)| line(read, was) == line(after, now))
        .count()
}

/// The tags of a prompt's text.
fn words(text: &str) -> Vec<String> {
    text.split(is_sep)
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

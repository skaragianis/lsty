//! INSERT mode: the raw line of one task, or of a new task, edited in a
//! field. A commit is one write through the text path of the
//! operations.

use lsty_core::{
    dates::Clock,
    errs::{self, Code, Fixed, Notice, Source, Status},
    keys::{Action, Mods, Named, Stroke},
    list::{Snapshot, Task},
    ops::{self, AddParams, Landing, Outcome, Place as Where, Seen, Target},
    todotxt::Kind,
};

use crate::{
    actions::places,
    candidates::{tokens_of, word_of},
    complete::Completion,
    exact::{raw_of, same_word, text_of},
    field::{Field, is_sep},
    focus::Keys,
    line::{Line, LineKind},
    messages::{self, notice},
    model::{Model, Owed},
    segments::{at_end, cleared, described, line_field},
    track::{Moves, Place, landed_at},
};

/// What a draft is the line of.
#[derive(Debug)]
enum Subject {
    /// The line of a task.
    Task {
        /// The line the draft started from.
        raw: Vec<u8>,
        /// The text the field opened with, when it is that line with
        /// other gaps.
        opened: Option<String>,
    },
    /// A new task.
    New {
        /// The new task goes below its anchor, not above it.
        below: bool,
        /// What the new task started with.
        prefill: String,
        /// The task at the anchor waits for the new task.
        blocks: bool,
    },
}

/// The words of `s`, without the gaps between them.
fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(is_sep).filter(|w| !w.is_empty())
}

/// A line being edited: a task's, or a new task's.
#[derive(Debug)]
pub(crate) struct Draft {
    pub(crate) field: Field,
    subject: Subject,
    /// The line of the task, or of the anchor of a new task, in the
    /// reading shown; once `lost`, about where it was.
    pub(crate) at: Option<Place>,
    /// The line is not the one the field opened on, so a write on it
    /// refuses: the last reading it stood in, and where.
    lost: Option<(Snapshot, Place)>,
    /// A commit was refused, so `<Esc>` drops the text now: what the status
    /// line says.
    refused: Option<Notice>,
    /// The first row of a field taller than the list that is shown.
    pub(crate) window: usize,
    /// The popup and the ids the text waits to give.
    pub(crate) comp: Completion,
}

impl Draft {
    fn new(field: Field, at: Option<Place>, subject: Subject) -> Self {
        Self {
            field,
            subject,
            at,
            lost: None,
            refused: None,
            window: 0,
            comp: Completion::default(),
        }
    }

    /// `text` as the field holds it: that of a task holds the bytes of its
    /// line, as `text_of` gives them.
    pub(crate) fn as_held(&self, text: String) -> String {
        if self.is_task() {
            text_of(text.as_bytes())
        } else {
            text
        }
    }

    /// A word of the field as the file has it, `as_held` taken back:
    /// none when that of a task is not UTF-8.
    pub(crate) fn as_file(&self, word: String) -> Option<String> {
        if self.is_task() && !same_word(&word) {
            String::from_utf8(raw_of(&word)).ok()
        } else {
            Some(word)
        }
    }

    /// Whether a task is edited, and not a new task written.
    const fn is_task(&self) -> bool {
        matches!(self.subject, Subject::Task { .. })
    }

    /// Whether a new task goes below its anchor, not above it.
    pub(crate) const fn below(&self) -> bool {
        matches!(self.subject, Subject::New { below: true, .. })
    }

    /// The line of the task being edited, or of the anchor of a new
    /// task, while it is the line the field opened on.
    pub(crate) fn place(&self) -> Option<Place> {
        self.at.filter(|_| self.lost.is_none())
    }

    /// Whether the field stands in the row of its task.
    pub(crate) const fn replacing(&self) -> bool {
        self.is_task() && self.lost.is_none()
    }

    /// Whether a commit has to refuse: it would write on a line that
    /// changed.
    pub(crate) const fn refuses(&self) -> bool {
        self.lost.is_some() && self.bound()
    }

    /// Whether a write of the field depends on its line.
    const fn bound(&self) -> bool {
        self.is_task() || self.blocks()
    }

    /// Whether the anchor of a new task is to wait for it.
    pub(crate) const fn blocks(&self) -> bool {
        matches!(self.subject, Subject::New { blocks: true, .. })
    }

    /// Adds `word` to what a new task started with, and puts the cursor
    /// in front of it all.
    fn prefill_with(&mut self, word: &str) {
        if let Subject::New { prefill, .. } = &mut self.subject {
            prefill.push(' ');
            prefill.push_str(word);
            self.field = line_field(prefill, 0, true);
        }
    }

    /// Whether a new task has nothing typed beyond its prefill.
    fn blank(&self) -> bool {
        let Subject::New { prefill, .. } = &self.subject else {
            return false;
        };
        let text = self.field.text();
        text.trim().is_empty() || words(text).eq(words(prefill))
    }

    /// Whether committing writes nothing: a new task is [`Self::blank`], or
    /// a task's field shows its line, or is as it opened with the words of
    /// that line.
    pub(crate) fn unchanged(&self) -> bool {
        let Subject::Task { raw, opened } = &self.subject else {
            return self.blank();
        };
        let line = text_of(raw);
        let text = self.field.text();
        text == line || opened.as_deref() == Some(text)
    }

    /// Takes the draft to a later reading. A line that is not kept is lost
    /// until the rule keeps it again from the last reading it stood in; a new
    /// task goes about where its anchor was. Says what became of the line.
    fn follow(
        &mut self,
        moves: &Moves<'_>,
        landing: &Landing,
        now: &Snapshot,
    ) -> Change {
        for grant in &mut self.comp.grants {
            grant.land(landing);
        }
        let Some(at) = self.at else {
            return Change::Same;
        };
        let kept = match &self.lost {
            Some((known, was)) => landed_at(&Landing::of(known, now), *was),
            None => moves.kept(at),
        };
        let change = match (self.lost.is_some(), kept.is_some()) {
            (true, true) => {
                (self.lost, self.refused) = (None, None);
                Change::Found
            }
            (false, false) => {
                self.lost = Some((moves.old.clone(), at));
                Change::Lost
            }
            _ => Change::Same,
        };
        if moves.remap.track(at).is_none()
            && let Subject::New { below, .. } = &mut self.subject
        {
            *below = false;
        }
        self.at = kept.or_else(|| Some(moves.remap.place(at)));
        change
    }
}

/// What a later reading did to the line a draft stands on.
enum Change {
    Same,
    Lost,
    Found,
}

impl Model {
    /// The place of the first line an operation wrote, once it is shown.
    pub(crate) fn first_touched(
        &mut self,
        outcome: &Outcome,
    ) -> Option<Place> {
        let first = places(outcome.after(), outcome.tasks()).first().copied();
        first.filter(|_| !self.unread())
    }

    /// `edit_description`, `edit_append`, `edit_line_start` and
    /// `change_description`: opens the field on the line of the task
    /// under the cursor.
    pub(crate) fn open_edit(&mut self, action: Action) {
        if self.refused(action, 1) {
            return;
        }
        let Some(row) = self.rows.get(self.cursor) else {
            return;
        };
        let Some(task) = self.snap.task(row.id) else {
            return;
        };
        let raw = self.snap.line(task).raw().to_vec();
        let at = row.place();
        let text = text_of(&raw);
        let field = field_for(action, &text, !self.snap.twinned(task));
        let shown = field.text();
        let gapped = shown != text && words(shown).eq(words(&text));
        let opened = gapped.then(|| shown.to_owned());
        let subject = Subject::Task { raw, opened };
        self.begin(Draft::new(field, Some(at), subject));
    }

    /// `insert_below` and `insert_above`: opens the field of a new task
    /// next to the one under the cursor, or at the end of the todo file
    /// when that is archived or there is none.
    pub(crate) fn open_new(&mut self, below: bool) {
        let anchor =
            self.cursor_place().filter(|at| at.source == Source::Todo);
        self.open_new_at(anchor, below);
    }

    /// `insert_dependent`: opens the field of a new task below the one
    /// under the cursor, with the `dep:` that makes it wait for that
    /// one. Where `insert_below` has no anchor, it is `insert_below`.
    /// An archived task is the prerequisite only with an id that finds
    /// it, as for `dep`, and the new task goes at the end of the todo
    /// file. A task whose id finds no single task gets a new one on save.
    pub(crate) fn open_dependent(&mut self) {
        if self.refused(Action::InsertDependent, 1) {
            return;
        }
        let Some(task) = self.cursor_task() else {
            return self.open_new(true);
        };
        let task_id = task.task_id();
        let id = self.snap.found_id(task);
        self.open_new(true);
        let word = match id {
            Some(id) => {
                self.link_id(task_id, &id);
                Ok(id.dep_word())
            }
            None => self.give_id(task_id),
        };
        match word {
            Ok(word) => {
                if let Some(draft) = &mut self.edit {
                    draft.prefill_with(&word);
                }
            }
            Err(e) => self.fail(&e),
        }
    }

    /// `insert_prerequisite`: opens the field of a new task above the
    /// one under the cursor, which waits for it once it is written.
    /// Where `insert_above` has no anchor, it is `insert_above`.
    pub(crate) fn open_prerequisite(&mut self) {
        if self.refused(Action::InsertPrerequisite, 1) {
            return;
        }
        self.open_new(false);
        if let Some(Subject::New { blocks, .. }) =
            self.edit.as_mut().map(|d| &mut d.subject)
        {
            *blocks = true;
        }
    }

    /// The task at the anchor of the open field.
    fn anchor_task(&self) -> Option<&Task> {
        let Place { source, nr } = self.edit.as_ref()?.place()?;
        self.snap.at(source, nr)
    }

    /// What the status line says while the field of a new task will
    /// make the task at its anchor wait: the start of its text.
    pub(crate) fn blocking(&self) -> Option<String> {
        self.edit.as_ref().filter(|d| d.blocks())?;
        let task = self.anchor_task()?;
        let name = messages::words_of(self.snap.line(task));
        Some(Status::Blocks(name).words())
    }

    fn open_new_at(&mut self, anchor: Option<Place>, below: bool) {
        let prefill = self.prefill(anchor);
        let field = line_field(&prefill, 0, true);
        self.begin(Draft::new(
            field,
            anchor,
            Subject::New {
                below,
                prefill,
                blocks: false,
            },
        ));
    }

    /// What a new task starts with: the projects (with `inherit_project`)
    /// and then the contexts (with `inherit_context`) of the anchor task.
    fn prefill(&self, anchor: Option<Place>) -> String {
        let Some(line) = anchor
            .and_then(|at| self.snap.at(at.source, at.nr))
            .map(|task| self.snap.line(task))
        else {
            return String::new();
        };
        let config = &self.deps.config;
        let mut out = String::new();
        for (kind, on) in [
            (Kind::Project, config.inherit_project),
            (Kind::Context, config.inherit_context),
        ] {
            let names = tokens_of(line, kind).filter(|_| on);
            for name in names.filter_map(word_of) {
                out.push(' ');
                out.push_str(name);
            }
        }
        out
    }

    fn begin(&mut self, draft: Draft) {
        self.kept = None;
        self.edit = Some(draft);
        self.reset_keys();
        self.scroll();
    }

    pub(crate) fn end_edit(&mut self) {
        self.edit = None;
        self.reset_keys();
        self.scroll();
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the field takes only the editing actions"
    )]
    pub(crate) fn edit_action(&mut self, action: Action) {
        let width = self.field_box().1;
        match action {
            // A new task with nothing typed: end INSERT mode, keep nothing.
            Action::Cancel if self.edit.as_ref().is_some_and(Draft::blank) => {
                self.end_edit();
            }
            Action::Commit => self.commit(),
            Action::Cancel => self.cancel(),
            Action::Accept => self.take_candidate(),
            Action::Close => self.close_popup(),
            Action::Next => self.step_popup(1),
            Action::Prev => self.step_popup(-1),
            Action::CursorRowUp | Action::CursorRowDown => {
                if let Some(draft) = &mut self.edit {
                    draft.field.vertical(width, action == Action::CursorRowUp);
                }
            }
            _ => {
                if let Some(draft) = &mut self.edit {
                    draft.field.act(action);
                }
            }
        }
    }

    /// `commit`: ends INSERT mode and writes what was typed; with
    /// `keep_adding`, a new task written opens the field of another below
    /// it.
    fn commit(&mut self) {
        let Some(draft) = &self.edit else {
            return;
        };
        if draft.unchanged() {
            return self.end_edit();
        }
        let text = draft.field.text().to_owned();
        // A field opened after a reading took what the person saw says so
        // at a commit that writes on a line: its own, or one it gives an id.
        let lines = draft.bound() || !draft.live_grants(&text).is_empty();
        if self.lost.owed() == Owed::Seen && lines {
            return self.say_changed();
        }
        match &draft.subject {
            Subject::Task { .. } => self.commit_old(&text),
            Subject::New { .. } => self.commit_new(&text),
        }
    }

    fn commit_old(&mut self, text: &str) {
        let Some(draft) = &self.edit else {
            return;
        };
        let Some(Place { source, nr }) = draft.place() else {
            return self.refuse_input(Notice::Refused);
        };
        let target = Target::at(source, i64::from(nr.get()));
        let grants = draft.live_grants(text);
        let result = self.attempt(|env| {
            ops::edit_typed(env, &target, &raw_of(text), &grants)
        });
        self.finish(result, false);
    }

    fn commit_new(&mut self, text: &str) {
        let Some(draft) = &self.edit else {
            return;
        };
        if draft.refuses() {
            return self.refuse_input(Notice::Refused);
        }
        let place = draft.at.map_or(Where::End, |at| Where::Beside {
            seen: Seen::of(&self.snap),
            at: at.nr.index(),
            below: draft.below(),
        });
        let blocks = draft
            .place()
            .filter(|_| draft.blocks())
            .map(|at| Target::at(at.source, i64::from(at.nr.get())));
        let params = AddParams {
            texts: vec![text.to_owned()],
            place,
            grants: draft.live_grants(text),
            blocks,
            ..AddParams::default()
        };
        let result = self.attempt(|env| ops::add(env, &params));
        self.finish(result, self.deps.config.keep_adding);
    }

    /// Where the open field or prompt keeps what its last refusal said.
    fn refusal(&mut self) -> Option<&mut Option<Notice>> {
        if let Some(draft) = &mut self.edit {
            return Some(&mut draft.refused);
        }
        match &mut self.line {
            Some(Line {
                kind: LineKind::Tasks(prompt),
                ..
            }) => Some(&mut prompt.refused),
            _ => None,
        }
    }

    /// Refuses a commit of a field or prompt whose line changed: says why it
    /// stays open and how to leave it; a field's `<Esc>` drops the text from
    /// now on.
    pub(crate) fn refuse_input(&mut self, said: Notice) {
        if let Some(refused) = self.refusal() {
            *refused = Some(said);
        }
        self.look_again(notice(said));
    }

    /// Keeps the refusal on the status line while the field or prompt stays
    /// open.
    pub(crate) fn keep_refusal(&mut self) {
        let refused = self.refusal().and_then(|r| *r);
        if let Some(said) = refused.filter(|_| self.message.text().is_none()) {
            self.refuse_input(said);
        }
    }

    /// Whether `stroke` is a way out of a field that was refused.
    pub(crate) fn escapes_refused(&self, stroke: Stroke) -> bool {
        self.edit.as_ref().is_some_and(|d| d.refused.is_some())
            && self.popup().is_none()
            && (stroke == Stroke::named(Named::Esc)
                || stroke == Stroke::char('c').with_mods(Mods::CTRL))
    }

    /// Takes what a write did and ends the field, or shows why it was
    /// refused and keeps the field open. A new task's field opens again
    /// below the task added when `again`.
    fn finish(&mut self, result: errs::Result<(Outcome, Clock)>, again: bool) {
        match result {
            Err(mut e) => {
                let e = match self.regrant(&mut e) {
                    Ok(true) => return self.commit(),
                    Ok(false) => e,
                    Err(other) => other,
                };
                self.fail(&e);
                let dep = e.text(ops::DEAD_DEP).is_some();
                let said = if dep {
                    Notice::DepRefused
                } else {
                    Notice::Refused
                };
                if e.code() == Code::ExpectMismatch {
                    self.refuse_input(said);
                }
            }
            Ok((outcome, clock)) => {
                let first = self.first_touched(&outcome);
                // The field is as the person will see it when the message
                // names rows and notes the sticky one.
                self.adopt_then((outcome, clock), false, |m, _| {
                    m.end_edit();
                    again.then(|| m.open_new_at(first, true));
                });
                self.cursor_to(first);
            }
        }
    }

    /// `cancel`: ends INSERT mode, writes nothing and keeps the draft
    /// for `u`. A draft that `u` could not give back goes the way of a
    /// refused commit.
    fn cancel(&mut self) {
        if let Some(draft) = &mut self.edit {
            if draft.refused.is_some() {
                return self.end_edit();
            }
            if draft.refuses() {
                return self.refuse_input(Notice::Refused);
            }
            draft.comp.popup = None;
            draft.comp.under = None;
        }
        self.kept = self.edit.take();
        self.reset_keys();
        self.scroll();
        self.message.say(notice(Notice::Discarded));
    }

    /// `u` with a draft kept: opens the field again as it was.
    pub(crate) fn restore_draft(&mut self) {
        let Some(draft) = self.kept.take() else {
            return;
        };
        if draft.refuses() {
            self.look_again(Fixed::ListChanged);
            return;
        }
        let at = draft.place();
        if let Some(place) =
            at.filter(|&p| draft.replacing() && self.row_at(p).is_none())
        {
            self.sticky.hold(place);
            self.rebuild();
        }
        self.cursor_to(at);
        self.begin(draft);
    }

    /// Takes the drafts to a new reading, and says so once when the line
    /// being edited changed. A write of the session drops the kept draft,
    /// and the field it wrote from is about to end.
    pub(crate) fn remap_drafts(&mut self, moves: &Moves<'_>) {
        let Some(landing) = &moves.landing else {
            self.kept = None;
            return;
        };
        if let Some(draft) = &mut self.kept {
            draft.follow(moves, landing, &self.snap);
        }
        if let Some(draft) = &mut self.edit {
            match draft.follow(moves, landing, &self.snap) {
                Change::Lost if draft.bound() && draft.refused.is_none() => {
                    self.look_again(Fixed::ListChanged);
                }
                Change::Found if draft.bound() => {
                    self.message.put(Vec::new(), false);
                }
                Change::Lost | Change::Found | Change::Same => {}
            }
        }
    }

    /// Puts pasted text into the input that has the keys, as typing it
    /// would; a list or a popup of choices has no place for it.
    pub(crate) fn paste(&mut self, text: &str) {
        let held = self.waiting();
        match self.keys_to() {
            Keys::Field => {
                self.type_text(held.text);
                if let Some(draft) = &mut self.edit {
                    draft.field.paste(text);
                    self.follow_word(true, false);
                    self.scroll();
                }
            }
            Keys::Line => {
                drop(self.prompt_keys(held));
                self.paste_line(text);
            }
            Keys::Output => {
                self.output_keys(&held);
                self.paste_help(text);
            }
            Keys::Theme => {
                self.theme_keys(&held);
                self.paste_theme(text);
            }
            Keys::Picker | Keys::List => {}
        }
    }

    /// Puts the cursor on the row of the line at `at`, when it is shown;
    /// nothing moves without a place.
    pub(crate) fn cursor_to(&mut self, at: Option<Place>) {
        let Some(at) = at else { return };
        if let Some(i) = self.row_near(at, self.cursor) {
            self.cursor = i;
        }
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
        self.scroll();
    }
}

/// The field of a line as an action that opens it wants it.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "the other actions put the cursor at the description"
)]
fn field_for(action: Action, text: &str, lock_id: bool) -> Field {
    match action {
        Action::EditAppend => at_end(text, lock_id),
        Action::EditLineStart => line_field(text, 0, lock_id),
        Action::ChangeDescription => {
            let (cleared, at) = cleared(text);
            line_field(&cleared, at, lock_id)
        }
        _ => described(text, lock_id),
    }
}

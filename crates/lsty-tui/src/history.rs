//! The history of the session: what each write did, so that `u` and
//! `<C-r>` can put it back, and `.` can do the last change again.

use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use jiff::Timestamp;
use lsty_core::{
    errs::{self, Clause, Code, Hint, Msg, Notice, Nr, Source},
    keys::{Action, Outcome},
    list::Snapshot,
    ops::{self, FileRecord, UndoRecord},
};

use crate::{
    claimed,
    hints::dim,
    messages::notice,
    model::{MESSAGE_LIFE, Model},
    msg::Cmd,
    prompt::Kind as PromptKind,
    retell::{Missing, Retelling},
    rows::Row,
    track::{Place, Remap, Stepped, Touched, Wrote},
    yank::Given,
};

/// A todo line and the done line it moved to or came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pair {
    pub(crate) todo: Box<[u8]>,
    pub(crate) done: Box<[u8]>,
    /// The numbers of the todo line and of the done line, each in the
    /// list that held it.
    pub(crate) lines: Option<(Nr, Nr)>,
}

#[cfg(test)]
impl Pair {
    /// A todo line and a done line, wherever they stood.
    pub(crate) fn of(todo: impl AsRef<[u8]>, done: impl AsRef<[u8]>) -> Self {
        Self {
            todo: todo.as_ref().into(),
            done: done.as_ref().into(),
            lines: None,
        }
    }
}

/// Which write a step is, the same through its undos and redos; a later
/// one is greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StepId(u32);

/// One recorded action.
#[derive(Debug)]
pub(crate) struct Step {
    id: StepId,
    pub(crate) rec: UndoRecord,
    /// What it said, as data: shown again, naming each task by its place.
    said: Vec<Heard>,
    pairs: Vec<Pair>,
    /// Whether `rec` lands on the reading of this serial, kept so that a
    /// hint drawn every frame checks the file once per reading.
    landed: Cell<Option<(u32, bool)>>,
}

/// One message a step said: the line of a task, or a note after it (where
/// the task went, a move it finished) that a redo says again and an undo
/// does not: it puts the task back.
#[derive(Clone, Debug)]
pub(crate) struct Heard {
    pub(crate) msg: Msg,
    pub(crate) redo_only: bool,
}

impl Step {
    /// The write `id` as `rec` holds it, with what it said and the tasks
    /// it paired.
    pub(crate) fn new(
        id: StepId,
        rec: UndoRecord,
        said: Vec<Heard>,
        pairs: Vec<Pair>,
    ) -> Self {
        let said = if said.is_empty() {
            vec![Heard {
                msg: Clause::Command(rec.action.clone()).into(),
                redo_only: false,
            }]
        } else {
            said
        };
        Self {
            id,
            rec,
            said,
            pairs,
            landed: Cell::new(None),
        }
    }

    /// The todo lines it moved to the done file or back, each with its
    /// done line.
    #[cfg(any(test, feature = "fuzzing"))]
    pub(crate) fn pairs(&self) -> &[Pair] {
        &self.pairs
    }

    /// Whether putting this step back from `snap` would land: see
    /// [`ops::lands`].
    pub(crate) fn lands(&self, snap: &Snapshot) -> bool {
        match self.landed.get() {
            Some((serial, lands)) if serial == snap.serial() => lands,
            _ => {
                let lands = ops::lands(&self.rec, snap);
                self.landed.set(Some((snap.serial(), lands)));
                lands
            }
        }
    }
}

/// The window in which a second `t` puts back what the step on top of the
/// undo stack stopped.
#[derive(Debug)]
pub(crate) struct Stopped {
    until: Timestamp,
    /// Where the tasks it stopped stand in the last reading.
    at: Vec<Place>,
}

/// The undo and redo stacks of the session. Neither is stored.
#[derive(Debug, Default)]
pub(crate) struct History {
    pub(crate) undo: Vec<Step>,
    pub(crate) redo: Vec<Step>,
    /// The steps this input let go of whose lines may be nowhere else.
    pub(crate) dropped: Vec<Step>,
    /// The last write, when it stopped before it replaced the todo file: the
    /// last yank follows it once a reading shows it whole. A later write
    /// ends that, as the files may look so by chance after it.
    pub(crate) owed: Option<Stepped>,
    /// Any other key, or a mouse press, ends it; a message neither ends nor
    /// extends it.
    pub(crate) stopped: Option<Stopped>,
    /// What the pastes that stand gave the lines they put in, whatever was
    /// yanked since.
    pub(crate) given: Vec<Given>,
    /// The id of the next new step.
    next: u32,
}

impl History {
    /// The id of a new write.
    pub(crate) const fn new_step(&mut self) -> StepId {
        self.next += 1;
        StepId(self.next)
    }

    /// Keeps what a paste, a new step, gave the lines it put in, and lets go
    /// of what an undone one gave: a new step ends its redo.
    pub(crate) fn gave(&mut self, given: Vec<Given>) {
        let top = self.undo.last().map(|step| step.id);
        self.given.retain(|g| Some(g.paste) <= top);
        self.given.extend(given);
    }

    /// Follows the tasks of the window to the next reading.
    pub(crate) fn follow(&mut self, moved: &Remap) {
        let at = self.stopped.iter_mut().flat_map(|s| &mut s.at);
        at.for_each(|at| *at = moved.place(*at));
    }

    /// Keeps the step a new write made, if it has one to undo. Any write
    /// empties redo, one with nothing to undo too; an undo that stopped and
    /// was not finished has lines in no file.
    pub(crate) fn record(&mut self, step: Option<Step>) {
        self.dropped
            .extend(self.redo.drain(..).filter(|s| s.rec.unwritten.is_some()));
        self.undo.extend(step);
    }

    /// Notes that the files were read as `snap`, for the steps whose write
    /// stopped ([`UndoRecord::seen`]). Gives the write the last yank is owed
    /// when that shows it whole.
    pub(crate) fn seen(&mut self, snap: &Snapshot) -> Option<Stepped> {
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        let mut whole = None;
        for step in steps.chain(&mut self.dropped) {
            if step.rec.seen(snap) {
                whole = self.owed.take_if(|by| by.id() == step.id).or(whole);
            }
        }
        whole
    }

    /// The record of the write `by`, while its step is held.
    pub(crate) fn record_of(&self, by: Stepped) -> Option<&UndoRecord> {
        let steps = self.undo.iter().chain(&self.redo).chain(&self.dropped);
        let mut ours = steps.filter(|step| step.id == by.id());
        ours.next().map(|step| &step.rec)
    }

    const fn stack(&mut self, way: Way) -> &mut Vec<Step> {
        match way {
            Way::Undo => &mut self.undo,
            Way::Redo => &mut self.redo,
        }
    }
}

/// Which way a record is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Undo,
    Redo,
}

impl Way {
    const fn action(self) -> Action {
        match self {
            Self::Undo => Action::Undo,
            Self::Redo => Action::Redo,
        }
    }

    /// The way, as a message says it.
    pub(crate) const fn said(self) -> errs::Way {
        match self {
            Self::Undo => errs::Way::Undo,
            Self::Redo => errs::Way::Redo,
        }
    }

    const fn back(self) -> Self {
        match self {
            Self::Undo => Self::Redo,
            Self::Redo => Self::Undo,
        }
    }
}

/// The last change, as `.` runs it again. It is data: what to do and
/// with what, never the tasks it was done to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Again {
    /// An action of the keys, with the count it had.
    Task { action: Action, count: usize },
    /// A move of a block of rows, as many as were selected.
    Block { action: Action, count: usize },
    /// A prompt's action, with the count and the text it had.
    Prompt {
        kind: PromptKind,
        count: usize,
        text: String,
    },
}

impl Again {
    /// The action it runs again.
    pub(crate) const fn action(&self) -> Action {
        match self {
            Self::Task { action, .. } | Self::Block { action, .. } => *action,
            Self::Prompt { kind, .. } => kind.action(),
        }
    }

    /// The count it runs again with: the one typed, else the one it had.
    pub(crate) const fn count(&self, typed: usize) -> usize {
        let (Self::Task { count, .. }
        | Self::Block { count, .. }
        | Self::Prompt { count, .. }) = self;
        if typed > 0 { typed } else { *count }
    }
}

impl Model {
    /// `undo` or `redo`. Tells whether it met a busy lock.
    pub(crate) fn step(&mut self, way: Way) -> bool {
        if way == Way::Undo && self.kept.is_some() {
            self.restore_draft();
            return false;
        }
        self.rewind(way)
    }

    /// Applies the top step of one stack and moves it to the other. A
    /// step refused as its lines changed is dropped; one refused as its id
    /// is now on another line stays, to land once the id is free. One that
    /// met a busy lock stays too, which is what it tells.
    fn rewind(&mut self, way: Way) -> bool {
        let stack = match way {
            Way::Undo => &self.hist.undo,
            Way::Redo => &self.hist.redo,
        };
        // A step whose lines changed is refused by the write, which drops it.
        let Some(top) = stack.last() else {
            self.refused(way.action(), 1);
            return false;
        };
        let result = self.attempt(|env| match way {
            Way::Undo => ops::undo(env, &top.rec),
            Way::Redo => ops::redo(env, &top.rec),
        });
        match result {
            Ok((outcome, clock)) => {
                self.rewound(outcome, clock, way);
                false
            }
            Err(e) => {
                let hint = e.hint_said().and_then(Msg::clause);
                let taken =
                    matches!(hint, Some(Clause::Hint(Hint::NowOn(..))));
                if !taken
                    && matches!(e.code(), Code::ExpectMismatch | Code::Cycle)
                {
                    self.let_go(way, e.code());
                }
                self.fail(&e);
                e.code() == Code::LockTimeout
            }
        }
    }

    /// Drops the top step of the stack `way` turns, refused for `code`. One
    /// refused for a loop takes the links it cut or took with it: a paste
    /// that wrote them would close the same loop.
    fn let_go(&mut self, way: Way, code: Code) {
        let step = self.hist.stack(way).pop();
        let looped = step.as_ref().filter(|_| code == Code::Cycle);
        if let Some((step, yank)) = looped.zip(self.clip.as_mut()) {
            yank.forget(step.id);
        }
        self.hist.dropped.extend(step);
    }

    /// Shows the files an undo or redo wrote and keeps its record on
    /// the other stack.
    fn rewound(
        &mut self,
        mut outcome: ops::Outcome,
        clock: lsty_core::dates::Clock,
        way: Way,
    ) {
        let record = outcome.take_undo();
        // what it says only as its own write finds it
        let own = outcome.take_said();
        // What it read may show its own step whole, which is still held.
        let was = self.accept_read(outcome.read(), &clock);
        let step = self.hist.stack(way).pop();
        let (Some(record), Some(step)) = (record, step) else {
            return;
        };
        let touched = moves_of(&record, &step.pairs);
        let files = (outcome.read(), outcome.after());
        let retelling = Retelling::new(way, &step.rec, &record, files);
        let mut said = step.said;
        for heard in &mut said {
            retelling.turn(&mut heard.msg);
        }
        let notes = claimed::changed(&record, &step.pairs, files);
        let mut missing = Missing::default();
        let mut told = Vec::with_capacity(said.len() + notes.len());
        told.extend(
            (said.iter())
                .filter(|h| way == Way::Redo || !h.redo_only)
                .filter_map(|h| retelling.refound(&h.msg, &mut missing))
                .map(|msg| {
                    retelling.said_now(retelling.claim_now(msg).into_owned())
                }),
        );
        let snap = outcome.into_after();
        let wrote = Wrote {
            record: &record,
            touched: &touched,
            step: Stepped::Rewound(step.id, way),
        };
        self.land(snap, clock, Some(&wrote));
        let namer = self.namer(&was);
        let mut told: Vec<_> =
            told.into_iter().map(|m| namer.msg(m)).collect();
        claimed::place(&mut told, notes, |name| namer.name(name, true));
        let then = missing.said().into_iter().chain(own);
        told.extend(then.map(|m| namer.msg(m)));
        let mut shown = vec![Clause::Way(way.said(), true).into()];
        shown.extend(told);
        self.message.put(shown, self.visual.is_some());
        self.keep_sticky(&touched);
        let next = Step::new(step.id, record, said, step.pairs);
        self.hist.stack(way.back()).push(next);
    }

    /// Opens the window of the `t` that just stopped tasks.
    pub(crate) fn remember_stop(&mut self) {
        let until = (self.deps.now)().checked_add(MESSAGE_LIFE).ok();
        let at = self.hist.undo.last().map(|top| touched_by(&top.rec));
        self.hist.stopped =
            until.zip(at).map(|(until, at)| Stopped { until, at });
    }

    /// Whether the window is still open, when `rows` are exactly the tasks
    /// it is about.
    pub(crate) fn stopped_over(&self, rows: &[Row]) -> Option<bool> {
        let stopped = self.hist.stopped.as_ref()?;
        let mut asked: Vec<Place> = rows.iter().map(Row::place).collect();
        let mut own = stopped.at.clone();
        asked.sort_unstable();
        own.sort_unstable();
        (asked == own).then(|| (self.deps.now)() < stopped.until)
    }

    /// Ends the window unless `outcome` keeps it: keys still to come, a
    /// `t`, or a dim key that does nothing (a dim `.` runs with the window
    /// aside, in `repeat`).
    pub(crate) fn keep_stop_window(&mut self, outcome: Outcome) {
        self.hist.stopped = self.hist.stopped.take().filter(|_| {
            matches!(outcome, Outcome::Pending)
                || matches!(outcome, Outcome::Matched { action, count }
                    if action == Action::ToggleStart
                        || dim(self.answers_at(count)(action)))
        });
    }

    /// Tells whether the window is open over the tasks of `count`, and ends
    /// it if they are the tasks.
    pub(crate) fn just_stopped(&mut self, count: usize) -> bool {
        let over = self.stopped_over(self.rows_of(count));
        if over.is_some() {
            self.hist.stopped = None;
        }
        over == Some(true)
    }

    /// Puts back the lines of the step on top of the undo stack, as a
    /// write of its own, or refuses when one no longer stands: the press
    /// was aimed at the line as it was, and the next is a new one. Tells
    /// whether it ran.
    pub(crate) fn put_back(&mut self) -> bool {
        let Some(top) = self.hist.undo.last() else {
            return false;
        };
        let result = self.attempt(|env| ops::undo(env, &top.rec));
        let result = result.map(|(mut outcome, clock)| {
            outcome.count(notice(Notice::PutBack));
            (outcome, clock)
        });
        if let Err(e) = &result
            && e.code() == Code::ExpectMismatch
        {
            self.say_changed();
            return false;
        }
        if self.settle(result, false).is_none() {
            return false;
        }
        if let Some(step) = self.hist.undo.last_mut() {
            step.said = vec![Heard {
                msg: notice(Notice::PutBack).into(),
                redo_only: false,
            }];
        }
        true
    }

    /// `repeat`: the last change again, on the task under the cursor.
    /// A count replaces the one it had, once the press writes.
    pub(crate) fn repeat(&mut self, typed: usize) -> Vec<Cmd> {
        let Some(again) = self.again.clone() else {
            return Vec::new();
        };
        let count = again.count(typed);
        match again {
            Again::Task { action, .. } => {
                let window = self.hist.stopped.take();
                let cmds = self.run(action, count);
                self.hist.stopped = self.hist.stopped.take().or(window);
                return cmds;
            }
            Again::Block { action, .. } => self.move_by(action, true, count),
            Again::Prompt { kind, text, .. } => {
                self.repeat_prompt(kind, count, text);
            }
        }
        Vec::new()
    }
}

/// The places of the lines a record wrote, in file order: not a line it
/// left with the bytes it held, which shows as it was.
fn touched_by(rec: &UndoRecord) -> Vec<Place> {
    rec.files
        .iter()
        .flat_map(|f| {
            let changed = f.changes.iter().filter(|c| !c.over);
            changed.filter_map(|c| c.nr_after).map(|nr| Place {
                source: f.source,
                nr,
            })
        })
        .collect()
}

/// The text of the line at `at`, from the side of the record `side`
/// picks; empty when there is none.
fn line_at<'a>(
    rec: &'a UndoRecord,
    at: Place,
    side: impl Fn(&'a FileRecord) -> &'a [Arc<[u8]>],
) -> &'a [u8] {
    let Some(file) = rec.files.iter().find(|f| f.source == at.source) else {
        return &[];
    };
    side(file).get(at.nr.index()).map_or(&[], |line| &**line)
}

/// The lines a write moved between the files, each as the list it read
/// and the list it left hold it: a copy written over with the same bytes
/// leaves its file unwritten.
pub(crate) fn pairs_of(
    touched: &[Touched],
    [read, after]: [&Snapshot; 2],
) -> Vec<Pair> {
    fn text(snap: &Snapshot, at: Place) -> &[u8] {
        let lines = &snap.file(at.source).lines;
        lines.get(at.nr.index()).map_or(&[][..], |l| l.raw())
    }
    touched
        .iter()
        .filter_map(|t| {
            let was = t.was.filter(|w| w.source != t.now.source)?;
            let (now, before) = (text(after, t.now), text(read, was));
            let (todo, done) = t.now.source.pick((now, before), (before, now));
            let (at, from) = (t.now.nr, was.nr);
            Some(Pair {
                todo: todo.into(),
                done: done.into(),
                lines: Some(t.now.source.pick((at, from), (from, at))),
            })
        })
        .collect()
}

/// The lines a record wrote, each done line with the todo place it came
/// from when it moved there.
fn moves_of(rec: &UndoRecord, pairs: &[Pair]) -> Vec<Touched> {
    let mut origins = (!pairs.is_empty()).then(|| Origins::new(rec, pairs));
    touched_by(rec)
        .into_iter()
        .map(|now| Touched {
            now,
            was: origins
                .as_mut()
                .filter(|_| now.source == Source::Done)
                .and_then(|o| o.of(line_at(rec, now, FileRecord::post))),
        })
        .collect()
}

/// Lines of text.
type Texts<'a> = Vec<&'a [u8]>;

/// Where the todo lines that moved to the done file stood.
struct Origins<'a> {
    /// The todo text paired with a done text, in order.
    todo_of: HashMap<&'a [u8], Texts<'a>>,
    /// The places of the todo lines the record emptied, by their text, in
    /// file order. A place is taken once.
    emptied: HashMap<&'a [u8], VecDeque<Place>>,
}

impl<'a> Origins<'a> {
    fn new(rec: &'a UndoRecord, pairs: &'a [Pair]) -> Self {
        let mut todo_of: HashMap<&[u8], Texts<'_>> = HashMap::new();
        for pair in pairs {
            todo_of.entry(&*pair.done).or_default().push(&*pair.todo);
        }
        let mut emptied: HashMap<&[u8], VecDeque<Place>> = HashMap::new();
        let mut empty = |nr: Option<Nr>, text| {
            let source = Source::Todo;
            let at = nr.map(|nr| Place { source, nr });
            emptied.entry(text).or_default().extend(at);
        };
        let todo = rec.files.iter().find(|f| f.source == Source::Todo);
        let gone = todo.into_iter().flat_map(|f| &f.changes);
        gone.filter(|c| c.after.is_empty())
            .for_each(|c| empty(c.nr_before, &*c.before));
        Self { todo_of, emptied }
    }

    /// The place of the first todo line the record emptied that was
    /// paired with the done line `text`, if no line took it before.
    fn of(&mut self, text: &[u8]) -> Option<Place> {
        let todos = self.todo_of.get(text)?;
        todos
            .iter()
            .find_map(|todo| self.emptied.get_mut(todo)?.pop_front())
    }
}

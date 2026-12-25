//! The history of the session: what each write did, so that `u` and
//! `<C-r>` can put it back, and `.` can do the last change again.

use std::{
    cell::{Cell, LazyCell},
    sync::Arc,
};

use jiff::Timestamp;
use lsty_cli::Places;
use lsty_core::{
    dates::Clock,
    errs::{self, Clause, Code, Hint, Msg, Notice, Nr, Source},
    keys::{Action, Outcome},
    list::Snapshot,
    ops::{self, FileRecord, UndoRecord},
    todotxt::trim,
};

use crate::{
    claimed,
    hints::dim,
    live::fetch_new,
    messages::notice,
    model::{MESSAGE_LIFE, Model},
    msg::Cmd,
    prompt::Kind as PromptKind,
    retell::{Missing, Origins, Retelling},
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
    /// What the step was before an undo or redo that stopped turned it into
    /// this one: it goes back once that write is given up and undone.
    was: Option<Box<Was>>,
    /// Whether its undo stopped and a new write came: it stands in one of its
    /// files only, `rec` as if it had stopped before the other, until a key
    /// that asks finds it whole again.
    half: bool,
    /// Whether `rec` lands on the reading of the serial `landed_on`, kept so
    /// that a hint drawn every frame checks the file once per reading.
    landed: Cell<Option<bool>>,
    landed_on: Cell<u32>,
    /// When it was put on its stack: later than each step beneath it.
    stamp: u32,
}

// A long history holds many.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Step>() == 128);

/// A step as it was before an undo or redo that stopped.
#[derive(Debug)]
struct Was {
    /// Its stamp on the stack it was taken off, where it still belongs once
    /// that write is given up.
    stamp: u32,
    /// Its record, where that of the step turned back says another thing.
    rec: Option<UndoRecord>,
    said: Vec<Heard>,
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
            was: None,
            half: false,
            landed: Cell::new(None),
            landed_on: Cell::new(0),
            stamp: 0,
        }
    }

    /// The todo lines it moved to the done file or back, each with its
    /// done line.
    #[cfg(any(test, feature = "fuzzing"))]
    pub(crate) fn pairs(&self) -> &[Pair] {
        &self.pairs
    }

    /// Whether the undo or redo that made it stopped and `snap` shows that
    /// given up and undone, with the step it was from ready to land.
    fn unmade(&self, snap: &Snapshot) -> bool {
        self.halted() && self.rec.unmade(snap)
    }

    /// Whether the undo or redo that made it stopped and no reading has
    /// shown it whole: one may still show it undone.
    const fn halted(&self) -> bool {
        self.was.is_some() && self.rec.unwritten.is_some()
    }

    /// The step as it was before an undo or redo that stopped, once
    /// [`Self::unmade`].
    fn turned_back(mut self) -> Option<Self> {
        let was = self.was.take()?;
        self.rec = was.rec.unwrap_or_else(|| self.rec.turned_back());
        self.said = was.said;
        self.stamp = was.stamp;
        Some(self)
    }

    /// This step of the redo stack as a new write leaves it, if the undo that
    /// made it stopped: the step that undo was to turn back, which stands
    /// only in the file the undo did not reach, as if it had stopped there.
    fn half_undone(mut self) -> Option<Self> {
        let stands = self.rec.unwritten?;
        self = self.turned_back()?;
        self.rec.unwritten = Some(stands.pick(Source::Done, Source::Todo));
        self.half = true;
        Some(self)
    }

    /// Whether putting this step back from `snap` would land: see
    /// [`ops::lands`].
    pub(crate) fn lands(&self, snap: &Snapshot) -> bool {
        match self.landed.get() {
            Some(lands) if self.landed_on.get() == snap.serial() => lands,
            _ => {
                let lands = ops::lands(&self.rec, snap);
                self.landed.set(Some(lands));
                self.landed_on.set(snap.serial());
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
    /// The steps this input kept half undone whose undo left lines in no
    /// file, each with the one file it stands in no more.
    pub(crate) left: Vec<(StepId, Source)>,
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
    /// Whether a step may be one that a reading puts back on the other stack
    /// ([`Step::halted`]): `u` and `<C-r>` ask it before each.
    pub(crate) halted: bool,
    /// Whether a step ceased to be one that may be unmade since
    /// [`Self::ended`] was asked.
    pub(crate) ended: bool,
    /// The last number that [`Self::new_step`] gave.
    next: u32,
}

impl History {
    /// The number of a new write: the id of a new step, or a stamp.
    pub(crate) const fn new_step(&mut self) -> StepId {
        self.next += 1;
        StepId(self.next)
    }

    /// Keeps what a paste, a new step, gave the lines it put in.
    pub(crate) fn gave(&mut self, given: Vec<Given>) {
        self.given.extend(given);
    }

    /// Follows the tasks of the window to the next reading.
    pub(crate) fn follow(&mut self, moved: &Remap) {
        let at = self.stopped.iter_mut().flat_map(|s| &mut s.at);
        at.for_each(|at| *at = moved.place(*at));
    }

    /// Keeps the step a new write made, if it has one to undo. Any write, one
    /// with nothing to undo too, ends what was to be redone, and no more: a
    /// step whose undo stopped is still to be undone, and one whose redo
    /// stopped is not to be redone. What an undone paste gave goes with it.
    pub(crate) fn record(&mut self, step: Option<Step>) {
        if !(self.redo.is_empty() || self.given.is_empty()) {
            let mut undone: Vec<_> = self.redo.iter().map(|s| s.id).collect();
            undone.sort_unstable();
            let stands = |g: &Given| undone.binary_search(&g.paste).is_err();
            self.given.retain(stands);
        }
        if self.halted {
            self.end_halted();
        }
        self.redo.clear();
        if let Some(mut step) = step {
            step.stamp = self.new_step().0;
            self.undo.push(step);
        }
    }

    /// Ends the retry of each undo and redo that stopped.
    fn end_halted(&mut self) {
        for step in &mut self.undo {
            step.was = None;
        }
        let ended = self.redo.drain(..).rev();
        for mut step in ended.filter_map(Step::half_undone) {
            self.next += 1;
            step.stamp = self.next;
            let file = step.rec.unwritten.filter(|f| lost_text(&step.rec, *f));
            self.left.extend(file.map(|file| (step.id, file)));
            self.undo.push(step);
        }
        self.halted = false;
        self.ended = true;
    }

    /// The record of the step `id`, while it is to be undone.
    pub(crate) fn to_undo(&self, id: StepId) -> Option<&UndoRecord> {
        let step = self.undo.iter().rfind(|s| s.id == id);
        step.map(|s| &s.rec)
    }

    /// Whether the files may show a step that `way` is to turn, or turns
    /// next, whole again.
    fn asks(&self, way: Way) -> bool {
        self.halted
            || way == Way::Undo && self.undo.last().is_some_and(|s| s.half)
    }

    /// Once after a step ceased to be one that may be unmade: the steps
    /// that still may, as a reading may show their undo or redo that stopped
    /// undone, or the list show them, kept half undone, whole. What is kept
    /// for any other step is kept for nothing.
    pub(crate) fn ended(&mut self) -> Option<Vec<StepId>> {
        let steps = self.undo.iter().chain(&self.redo);
        let still = steps.filter(|s| s.halted() || s.half).map(|s| s.id);
        std::mem::take(&mut self.ended).then(|| still.collect())
    }

    /// Makes each step kept half undone that `snap` shows whole a step like
    /// any other again. Gives each.
    fn whole_again(&mut self, snap: &Snapshot) -> Vec<StepId> {
        let mut whole = Vec::new();
        for step in self.undo.iter_mut().filter(|s| s.half) {
            if step.rec.stands_again(snap) {
                (step.half, step.rec.unwritten) = (false, None);
                whole.push(step.id);
            }
        }
        whole
    }

    /// Notes that the files were read as `snap`, for the steps whose write
    /// stopped ([`UndoRecord::seen`]). Gives the write the last yank is owed
    /// when that shows it whole.
    pub(crate) fn seen(&mut self, snap: &Snapshot) -> Option<Stepped> {
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        let steps = steps.filter(|s| !s.half);
        let mut whole = None;
        for step in steps.chain(&mut self.dropped) {
            if step.rec.seen(snap) {
                // whole, it is no more to be turned back
                self.ended |= step.was.take().is_some();
                whole = self.owed.take_if(|by| by.id() == step.id).or(whole);
            }
        }
        whole
    }

    /// Puts each step whose undo or redo stopped back where it was, once
    /// `snap` shows that write given up and undone, and it would land: the
    /// next `u` or `<C-r>` tries it again. Gives each that the last yank
    /// followed, which it did when the write reached the todo file.
    pub(crate) fn unmade(&mut self, snap: &Snapshot) -> Vec<StepId> {
        let mut turned = Vec::new();
        if !self.halted {
            return turned;
        }
        for way in [Way::Undo, Way::Redo] {
            let back = self.stack(way).extract_if(.., |s| s.unmade(snap));
            let back: Vec<_> = back.collect();
            let followed = |s: &&Step| s.rec.unwritten != Some(Source::Todo);
            turned.extend(back.iter().filter(followed).map(|s| s.id));
            let stack = self.stack(way.back());
            for step in back.into_iter().filter_map(Step::turned_back) {
                // a step put there since lies above it
                let at = stack.partition_point(|s| s.stamp < step.stamp);
                stack.insert(at, step);
            }
        }
        self.halted = self.undo.iter().chain(&self.redo).any(Step::halted);
        turned
    }

    /// Takes the step `id` off the stack `way` turns.
    fn take(&mut self, way: Way, id: StepId) -> Option<Step> {
        let stack = self.stack(way);
        let at = stack.iter().rposition(|step| step.id == id)?;
        let step = stack.remove(at);
        self.ended |= step.halted() || step.half;
        Some(step)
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

/// Whether the write `rec`, which stopped before it replaced `file`, left
/// text in neither file.
pub(crate) fn lost_text(rec: &UndoRecord, file: Source) -> bool {
    rec.lost(file).any(|(_, had)| !trim(had).is_empty())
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
        // A reading may put a step that stopped on top of the stack.
        let rows = match self.reread(way) {
            Ok(rows) => rows,
            Err(e) => {
                self.fail(&e);
                return e.code() == Code::LockTimeout;
            }
        };
        let stack = match way {
            Way::Undo => &self.hist.undo,
            Way::Redo => &self.hist.redo,
        };
        // A step whose lines changed is refused by the write, which drops it.
        let Some(top) = stack.last() else {
            self.refused(way.action(), 1);
            return false;
        };
        let id = top.id;
        let result = self.attempt(|env| match way {
            Way::Undo => ops::undo(env, &top.rec),
            Way::Redo => ops::redo(env, &top.rec),
        });
        match result {
            Ok(done) => {
                self.rewound(done, (way, id), rows);
                false
            }
            Err(e) => {
                let hint = e.hint_said().and_then(Msg::clause);
                let taken =
                    matches!(hint, Some(Clause::Hint(_, Hint::NowOn(..))));
                if !taken
                    && matches!(e.code(), Code::ExpectMismatch | Code::Cycle)
                {
                    self.let_go((way, id), e.code());
                }
                self.fail(&e);
                e.code() == Code::LockTimeout
            }
        }
    }

    /// Reads the files and shows them, as a reading of the watch would be,
    /// when that may put a step that stopped back or show one whole. Gives
    /// the rows the lines had before, when they changed.
    fn reread(&mut self, way: Way) -> errs::Result<Option<Places>> {
        if way == Way::Undo && self.hist.asks(way) {
            // one that the list shown has whole needs no reading
            self.find_whole();
        }
        if !self.hist.asks(way) {
            return Ok(None);
        }
        let clock = self.clock_now()?;
        let config = &self.deps.config;
        let read = fetch_new(&self.snap, config, &clock, &self.cancel)?;
        let rows = if let Some(read) = read {
            self.accept_read(&read, &clock)
        } else {
            self.read_as_shown();
            self.lines()
        };
        self.find_whole();
        Ok(Some(rows))
    }

    /// Finds the steps kept half undone that the list shown has whole, and
    /// turns back what their undo did to the last yank.
    pub(crate) fn find_whole(&mut self) {
        for step in self.hist.whole_again(&self.snap) {
            self.unmake_links(step);
        }
    }

    /// Drops the top step of the stack `way` turns, refused for `code`. One
    /// refused for a loop takes the links it cut or took with it: a paste
    /// that wrote them would close the same loop.
    fn let_go(&mut self, (way, id): (Way, StepId), code: Code) {
        let step = self.hist.take(way, id);
        let looped = step.as_ref().filter(|_| code == Code::Cycle);
        if let Some((step, yank)) = looped.zip(self.clip.as_mut()) {
            yank.forget(step.id);
        }
        self.hist.dropped.extend(step);
    }

    /// Shows the files an undo or redo wrote and keeps its record on
    /// the other stack. `rows` are the rows at the press, where a reading
    /// was shown since.
    fn rewound(
        &mut self,
        (mut outcome, clock): (ops::Outcome, Clock),
        (way, id): (Way, StepId),
        rows: Option<Places>,
    ) {
        let record = outcome.take_undo();
        // what it says only as its own write finds it
        let own = outcome.take_said();
        let stopped = record.as_ref().is_some_and(|r| r.unwritten.is_some());
        // What it read may show its own step whole, which is still held.
        let rows = if stopped {
            Places::default()
        } else {
            rows.unwrap_or_else(|| self.lines())
        };
        let was = self.accept_from(rows, outcome.read(), &clock);
        let step = self.hist.take(way, id);
        let (Some(record), Some(step)) = (record, step) else {
            return;
        };
        let touched = moves_of(&record, &step.pairs);
        let files = (outcome.read(), outcome.after());
        let retelling = Retelling::new(way, &step.rec, &record, files);
        let had = stopped.then(|| step.said.clone());
        let mut said = step.said;
        for heard in &mut said {
            retelling.turn(&mut heard.msg);
        }
        // Why it stopped is said in place of what it did.
        let notes = if stopped {
            Vec::new()
        } else {
            claimed::changed(&record, &step.pairs, files)
        };
        let mut missing = Missing::default();
        let again: &[Heard] = if stopped { &[] } else { &said };
        let told = retelling.told(again, &mut missing, notes.len());
        // The list to come needs its room.
        drop(retelling);
        let (snap, touched, stands) =
            self.stands(outcome, touched, Some(&record));
        let wrote = Wrote {
            record: &record,
            touched: &touched,
            step: Stepped::Rewound(step.id, way),
            stands,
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
        if !stopped {
            self.keep_sticky(&touched);
        }
        let stamp = step.stamp;
        let mut next = Step::new(step.id, record, said, step.pairs);
        next.was = had.map(|said| {
            let rec = next.rec.keep_back(step.rec);
            Box::new(Was { stamp, rec, said })
        });
        next.stamp = self.hist.new_step().0;
        self.hist.halted |= stopped;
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
    let mut origins = LazyCell::new(|| Origins::new(rec, pairs));
    let paired = |at: Place| at.source == Source::Done && !pairs.is_empty();
    touched_by(rec)
        .into_iter()
        .map(|now| Touched {
            now,
            was: paired(now)
                .then(|| origins.of(line_at(rec, now, FileRecord::post)))
                .flatten(),
        })
        .collect()
}

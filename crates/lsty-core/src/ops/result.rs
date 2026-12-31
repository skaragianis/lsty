//! What an operation reports.

use std::{collections::HashSet, sync::Arc};

use super::{
    env::Env,
    run::Sealed,
    staged::{LineRef, Row, SealedFile},
    tx::Tx,
    undo::UndoRecord,
};
use crate::{
    errs::{
        Fixed, Hint, Msg, Name, Nr, Pass, Place, Source, Staged, StagedRow,
    },
    list::{FoundId, Reach, Snapshot, Task, TaskId, expect_arg},
};

/// A task an operation left as it was: which of its primary lines, why, and
/// the place of what it said, none once `count` replaced the messages.
#[derive(Debug)]
pub(super) struct Passed {
    pub(super) at: usize,
    pub(super) why: Pass,
    pub(super) message_at: Option<usize>,
    /// Whether what it said ends with the step back from the closed task.
    pub(super) back: bool,
}

/// A call may pass over every task of the list.
const _: () = assert!(size_of::<Passed>() == 4 * size_of::<usize>());

/// What an operation did. The ids in it belong to the list the
/// operation read (`before`) or to the list it left (all the others), so
/// a caller can render the tasks from either list.
#[derive(Debug)]
pub struct Outcome {
    tasks: Vec<TaskId>,
    before: Vec<TaskId>,
    spawned: Vec<TaskId>,
    changed: Vec<TaskId>,
    renumbered: bool,
    note: Option<Msg>,
    messages: Vec<Msg>,
    notes: Vec<Msg>,
    reports: Vec<usize>,
    heads: Vec<usize>,
    passes: Vec<Passed>,
    no_op: bool,
    alone: bool,
    undo: Option<UndoRecord>,
    read: Arc<Snapshot>,
    after: Arc<Snapshot>,
}

impl Outcome {
    /// The lines the operation is about, as they are after it, in the
    /// order of the targets. They point into [`Outcome::after`].
    pub fn tasks(&self) -> &[TaskId] {
        &self.tasks
    }

    /// The primary lines as they were read, in the order of the
    /// targets; an added line has none. They point into
    /// [`Outcome::read`].
    pub fn before(&self) -> &[TaskId] {
        &self.before
    }

    /// Lines created as a by-product, in file order. They point into
    /// [`Outcome::after`].
    pub fn spawned(&self) -> &[TaskId] {
        &self.spawned
    }

    /// Lines changed as a side effect, in file order. They point into
    /// [`Outcome::after`].
    pub fn changed(&self) -> &[TaskId] {
        &self.changed
    }

    /// Whether a line the operation was not about has another number.
    pub const fn renumbered(&self) -> bool {
        self.renumbered
    }

    /// The note of a write that stopped and was settled first, then what
    /// the operation said and the warnings about touched tasks, each
    /// command after a bare `lsty`, for tests; the command line repeats
    /// the call's options.
    #[cfg(test)]
    pub(crate) fn messages(&self) -> Vec<Vec<u8>> {
        self.note
            .iter()
            .chain(&self.messages)
            .map(Msg::cli)
            .collect()
    }

    /// What is said first, before what the operation said: of a write
    /// that stopped, which it settled before it read the files.
    pub const fn note(&self) -> Option<&Msg> {
        self.note.as_ref()
    }

    /// Takes the note ([`Outcome::note`]) out of it.
    pub const fn take_note(&mut self) -> Option<Msg> {
        self.note.take()
    }

    /// The indices in [`Outcome::said`], in ascending order, of the
    /// lines that report a change the operation made.
    pub fn reports(&self) -> &[usize] {
        &self.reports
    }

    /// The indices in [`Outcome::said`] where what the operation said of
    /// each task it marked begins, in ascending order; the same index for
    /// tasks marked before any message. A task left as it was, or a count
    /// in place of the messages, leaves none or an empty stretch. An add, an
    /// archive or a paste gives none: its messages are one stretch.
    pub fn heads(&self) -> &[usize] {
        &self.heads
    }

    /// What the operation said as data: each message names the tasks it
    /// is about, by their line in the list the write left, or by their
    /// line as read for a task the write removed.
    pub fn said(&self) -> &[Msg] {
        &self.messages
    }

    /// Takes what the operation said ([`Outcome::said`]) out of it.
    pub fn take_said(&mut self) -> Vec<Msg> {
        std::mem::take(&mut self.messages)
    }

    /// Takes out the tasks the operation left as they were: their messages
    /// and their place in the tasks it read and the tasks it left. Gives
    /// why each was left, in the order the operation met them.
    pub fn take_passes(&mut self) -> Vec<Pass> {
        let passed = std::mem::take(&mut self.passes);
        self.leave_out(&passed);
        passed.iter().map(|p| p.why).collect()
    }

    /// Takes the tasks `passed` left out of those the operation read and
    /// left, and their messages; the passes kept follow what is left.
    fn leave_out(&mut self, passed: &[Passed]) {
        if passed.is_empty() {
            return;
        }
        // The passes were met in order, so each list is walked once.
        let leave = |ids: &mut Vec<TaskId>| {
            let mut gone = passed.iter().map(|p| p.at).peekable();
            let mut at = 0;
            ids.retain(|_| {
                at += 1;
                gone.next_if_eq(&(at - 1)).is_none()
            });
        };
        leave(&mut self.before);
        leave(&mut self.tasks);
        let said: Vec<usize> =
            passed.iter().filter_map(|p| p.message_at).collect();
        let kept = self.passes.iter_mut().filter_map(|p| {
            p.at -= passed.partition_point(|gone| gone.at < p.at);
            p.message_at.as_mut()
        });
        let places = self.reports.iter_mut().chain(&mut self.heads);
        for at in places.chain(kept) {
            *at -= said.partition_point(|m| m < at);
        }
        let mut said = said.into_iter().peekable();
        let mut at = 0;
        self.messages.retain(|_| {
            at += 1;
            said.next_if_eq(&(at - 1)).is_none()
        });
    }

    /// Says `said` in place of what the operation said of each task it
    /// changed. The notes stay after it, and `said` reports the change
    /// the messages it replaces did.
    pub fn count(&mut self, said: impl Into<Msg>) {
        self.messages = std::mem::take(&mut self.notes);
        self.messages.insert(0, said.into());
        self.reports.truncate(1);
        self.reports.fill(0);
        self.heads.clear();
        for pass in &mut self.passes {
            pass.message_at = None;
        }
    }

    /// Whether nothing was changed.
    pub const fn no_op(&self) -> bool {
        self.no_op
    }

    /// Whether the write stopped between the files, and what stands is what
    /// it was to leave of the one and what it read of the other.
    pub const fn alone(&self) -> bool {
        self.alone
    }

    /// What an undo needs. `None` for a no-op, and for an operation
    /// that ran without [`Env::record_undo`](super::Env::record_undo).
    #[cfg(test)]
    pub(super) const fn undo(&self) -> Option<&UndoRecord> {
        self.undo.as_ref()
    }

    /// Takes the undo record out of the outcome.
    pub const fn take_undo(&mut self) -> Option<UndoRecord> {
        self.undo.take()
    }

    /// The outcome of a write that stopped before it replaced the file
    /// `unwritten`, if it left one, and whether it is `alone`.
    pub(super) fn stopped(
        mut self,
        unwritten: Option<Source>,
        alone: bool,
    ) -> Self {
        self.alone = alone;
        if let Some(rec) = &mut self.undo {
            rec.unwritten = unwritten;
        }
        self
    }

    /// The lists as the operation left them, moved out of the outcome.
    pub fn into_after(self) -> Snapshot {
        // The same list when nothing was staged: it is moved then too.
        drop(self.read);
        Arc::unwrap_or_clone(self.after)
    }

    /// The lists as the operation read them, which `before` points
    /// into.
    pub fn read(&self) -> &Snapshot {
        &self.read
    }

    /// The lists as the operation left them, which `tasks`, `spawned`
    /// and `changed` point into.
    pub fn after(&self) -> &Snapshot {
        &self.after
    }

    /// The tasks of `before`.
    pub fn tasks_before(&self) -> impl Iterator<Item = &Task> {
        self.before.iter().filter_map(|id| self.read.task(*id))
    }

    /// The tasks of `tasks`.
    pub fn tasks_after(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter().filter_map(|id| self.after.task(*id))
    }
}

impl Sealed {
    /// Builds the result of the operation, which wrote `written`.
    pub(super) fn report(
        self,
        env: &Env<'_>,
        action: &str,
        written: &[Source],
    ) -> Outcome {
        let Self { mut tx, todo, done } = self;
        let after = tx.snapshot_after(env);
        let no_op = !todo.changed && !done.changed;
        let tasks = tx.tasks_after(&after, tx.primaries().map(|p| p.line));
        let spawned =
            sorted(tx.tasks_after(&after, tx.spawned.iter().copied()));
        let changed = sorted(tx.tasks_after(&after, tx.side.iter().copied()));
        let touched = [&tasks, &spawned, &changed]
            .into_iter()
            .flatten()
            .filter_map(|id| after.task(*id));
        // A write that settled one that stopped says so.
        let silent = tx.messages.is_empty() && tx.finished.is_none();
        // An undo (the one to say its own lines) says them of each line it
        // put back, as an edit does of the line it touched.
        let task = tx.task_after(&after);
        let undo = tx.own.is_some().then(|| tx.edited_rows());
        let back = undo.into_iter().flatten().filter_map(|(at, _)| task(at));
        let said: Vec<Msg> = after.warnings_for(touched.chain(back)).collect();
        drop(task);
        for warning in said {
            tx.note(warning);
        }
        let mut messages = std::mem::take(&mut tx.messages);
        let mut notes = std::mem::take(&mut tx.notes);
        // the result outlives the write: no spare room goes with it
        messages.shrink_to_fit();
        if no_op && silent {
            messages.push(Fixed::NothingChanged.into());
        }
        tx.place_names(&mut messages, &after);
        tx.steps_back(&mut messages, &tasks, &after);
        tx.place_names(&mut notes, &after);
        let untrue = tx.untrue_passes();
        // A write that only took blank lines away has nothing to undo.
        let undo = (tx.records && !no_op)
            .then(|| tx.undo(action, written, (&todo, &done), &after))
            .filter(|rec| rec.files.iter().any(|f| !f.changes.is_empty()));
        let mut outcome = Outcome {
            before: tx.tasks_before(),
            renumbered: tx.renumbered()
                || tx.finished.as_ref().is_some_and(|f| !f.sources.is_empty()),
            note: tx.finished.map(|f| f.said),
            tasks,
            spawned,
            changed,
            messages,
            notes,
            reports: tx.reports,
            heads: tx.heads,
            passes: tx.passes,
            no_op,
            alone: false,
            undo,
            read: tx.snap,
            after,
        };
        outcome.leave_out(&untrue);
        outcome
    }
}

/// The rows of `refs` in file `s`, in order.
fn rows_in(refs: &[LineRef], s: Source) -> Vec<usize> {
    let rows = refs.iter().filter(|r| r.source == s);
    let mut rows: Vec<usize> = rows.map(|r| r.index).collect();
    rows.sort_unstable();
    rows
}

impl Tx {
    /// The tasks the lines of `refs` are in `after`.
    pub(super) fn tasks_after(
        &self,
        after: &Snapshot,
        refs: impl IntoIterator<Item = LineRef>,
    ) -> Vec<TaskId> {
        let task = self.task_after(after);
        refs.into_iter()
            .filter_map(|r| task(r).map(Task::task_id))
            .collect()
    }

    /// The task each line is in `after`, from one lookup of the positions
    /// of each file.
    pub(super) fn task_after<'a>(
        &self,
        after: &'a Snapshot,
    ) -> impl Fn(LineRef) -> Option<&'a Task> {
        let (todo, done) = (self.todo.positions(), self.done.positions());
        move |r| {
            let at = r.source.pick(&todo, &done).get(r.index)?;
            after.at(r.source, Nr::from_index(at)?)
        }
    }

    /// Gives the names in `messages` the line their row has in the list
    /// the write leaves, from one lookup of the positions of each file; a
    /// row the write removed or blanked keeps the line it was read at. A
    /// name has the id its row is written with only where it finds the row
    /// there, or, for a row the write removed, where it found it in the
    /// list read (another line of the write may carry it too); a name of
    /// a task the write moved has the id it was read with. A name typed as
    /// an id that does not find it is typed by its line.
    fn place_names(&self, messages: &mut [Msg], after: &Snapshot) {
        let (todo, done) = (self.todo.positions(), self.done.positions());
        let mut place = |name: &mut Name| {
            let Some(at @ LineRef { source, index }) = name.row() else {
                return;
            };
            name.row = StagedRow::None;
            let staged = std::mem::take(&mut name.staged);
            let row = self.row_at(at);
            let at = source.pick(&todo, &done).get(index);
            let at = at.and_then(Nr::from_index);
            let at = at.filter(|_| row.is_some_and(|r| !r.is_gone()));
            name.place = at.map(Place::Written).or_else(|| name.place.take());
            match at {
                Some(nr) if staged != Staged::Read => {
                    find_id(name, staged == Staged::Written, nr, after);
                }
                // a move keeps the id its task was read with, which no
                // other line of the write can carry
                _ if staged != Staged::No => {
                    let read = row.and_then(Row::was);
                    let read = read.and_then(|t| self.snap.task(t));
                    name.id = read.and_then(|t| self.snap.found_id(t));
                }
                _ => {}
            }
        };
        for msg in messages {
            msg.each_name(&mut place);
        }
    }

    /// Whether a line that was read, and is not primary, has another
    /// number.
    fn renumbered(&self) -> bool {
        #[cfg(test)]
        for source in [Source::Todo, Source::Done] {
            for (index, row) in self.file(source).rows().iter().enumerate() {
                let at = LineRef { source, index };
                let listed = self.listed(at);
                assert_eq!(row.is_primary(), listed, "primary flag of {at:?}");
            }
        }
        [Source::Todo, Source::Done]
            .into_iter()
            .any(|source| self.file(source).shifted())
    }

    /// The lines of the changes the operation made itself: its primary
    /// lines and every line of the tasks they are, in either file, so an
    /// task sent to the other file is one.
    fn own_lines(&self) -> Vec<LineRef> {
        if let Some(own) = &self.own {
            return own.clone();
        }
        let tasks: HashSet<_> = self.tasks_before().into_iter().collect();
        let of_tasks =
            [Source::Todo, Source::Done].into_iter().flat_map(|source| {
                let rows = self.file(source).rows().iter().enumerate();
                rows.filter(|(_, row)| {
                    row.was().is_some_and(|id| tasks.contains(&id))
                })
                .map(move |(index, _)| LineRef { source, index })
            });
        self.primaries().map(|p| p.line).chain(of_tasks).collect()
    }

    fn undo(
        &self,
        action: &str,
        written: &[Source],
        (todo, done): (&SealedFile, &SealedFile),
        after: &Snapshot,
    ) -> UndoRecord {
        let own = self.own_lines();
        // a file written over is recorded though its bytes stay, so that
        // the line written over must stand for an undo or redo
        let over = [Source::Todo, Source::Done].into_iter().filter(|s| {
            !s.pick(todo, done).writes
                && self.over.iter().any(|r| r.source == *s)
        });
        let sources = written.iter().copied().chain(over);
        // a loop, not a collect: the fold of a chain would make the record
        // twice over
        let mut files = Vec::with_capacity(sources.clone().count());
        for s in sources {
            let (own, over) = (rows_in(&own, s), rows_in(&self.over, s));
            let file = self.file(s);
            files.push(file.record([&self.snap, after], [&own, &over]));
        }
        // the lines of a file both records hold are in its own
        let both = files.len() == 2;
        for f in files.iter_mut().filter(|_| both) {
            f.elsewhere = Vec::new();
        }
        // An operation that made no change itself (it is all side
        // effects) is about every change it made.
        if !files.iter().flat_map(|f| &f.changes).any(|c| c.own) {
            for change in files.iter_mut().flat_map(|f| &mut f.changes) {
                change.own = true;
            }
        }
        UndoRecord {
            action: action.to_owned(),
            files,
            unwritten: None,
        }
    }
}

/// `ids` in file order, the todo file first.
fn sorted(mut ids: Vec<TaskId>) -> Vec<TaskId> {
    ids.sort();
    ids
}

impl Outcome {
    /// For an agent, who names tasks by id, the outcome with a hint for
    /// each id of its tasks that does not find its task in the list the
    /// write leaves.
    pub(super) fn with_new_id_hints(mut self, env: &Env<'_>) -> Self {
        if !env.actor.is_human() {
            for hint in new_id_hints(&self.after, &self.tasks) {
                self.notes.push(hint.clone().into());
                self.messages.push(hint.into());
            }
        }
        self
    }
}

/// Each id of `tasks` that does not find its task in `after`: the `lsty
/// id` that gives the first of them, in file order, a new one.
fn new_id_hints(after: &Snapshot, tasks: &[TaskId]) -> Vec<Hint> {
    let mut seen = HashSet::new();
    let mut hints = Vec::new();
    let reach = Reach::default();
    for task in sorted(tasks.to_vec()).iter().filter_map(|t| after.task(*t)) {
        let Some(id) = after.id_text(task) else {
            continue;
        };
        if after.found_text(task).is_some() || !seen.insert(id) {
            continue;
        }
        let name = |t: &Task| {
            Name::new(t.handle(), t.source(), Some(Place::Written(t.nr())))
        };
        hints.extend(renewal(after, task, name, &reach));
    }
    hints
}

/// The `lsty id` that gives [`Snapshot::to_renew`] of `task`, which no id
/// finds, a new one, named by its number as `name` has it: the id is on
/// another line too, or lsty may not write it.
fn renewal(
    snap: &Snapshot,
    task: &Task,
    name: impl FnOnce(&Task) -> Name,
    reach: &Reach,
) -> Option<Hint> {
    let task = snap.to_renew(task, reach)?;
    let (name, expect) = (name(task), expect_arg(snap, task));
    Some(if task.found() {
        Hint::RenewId(name, expect)
    } else {
        Hint::NewId(name, expect)
    })
}

/// [`renewal`] of `task` in the list read.
pub(super) fn renew(
    snap: &Snapshot,
    task: &Task,
    reach: &Reach,
) -> Option<Hint> {
    renewal(snap, task, |t| snap.name(t, t.handle()), reach)
}

/// Gives `name`, line `nr` of `source`, the id it has, else the one its
/// row is `written` with, where that finds the line in the list the write
/// leaves, else none; a name typed as an id that does not is then typed by
/// its line.
fn find_id(name: &mut Name, written: bool, nr: Nr, after: &Snapshot) {
    let had = name.id.as_ref().map(FoundId::bytes);
    if had.is_none() && !written {
        return;
    }
    let task = after.at(name.source, nr);
    let found = task.and_then(|t| after.found_text(t));
    if found.is_some() && had.is_none_or(|had| found == Some(had)) {
        if had.is_none() {
            name.id = task.and_then(|t| after.found_id(t));
        }
        return;
    }
    let typed = name.typed.strip_prefix("id:").map(str::as_bytes);
    let had = |typed| match had {
        Some(had) => typed == had,
        None => task.and_then(|t| after.id_text(t)) == Some(typed),
    };
    if typed.is_some_and(had) {
        name.typed = name.source.numbered(nr);
    }
    name.id = None;
}

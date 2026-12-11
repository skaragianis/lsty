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
    errs::{Id, Msg, Name, NoteKind, Nr, Part, Place, Source},
    list::{Snapshot, Task, TaskId},
};

/// The message of an operation that changed nothing and said nothing.
const NOTHING_CHANGED: &str = "nothing changed";

/// Why an operation left a task as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pass {
    /// `do`, `wontdo` or `due` on a task that is done.
    AlreadyDone,
    /// `do`, `wontdo` or `due` on a task that is won't do.
    AlreadyWontdo,
    /// `start` on a task that is underway.
    Underway,
    /// `stop` on a task that is not underway.
    NotUnderway,
    /// `due` on a task that has the date.
    AlreadyDue,
}

impl Pass {
    /// What a count of the tasks passed over says of them, as a key's
    /// short message does.
    pub const fn short(self) -> &'static str {
        match self {
            Self::AlreadyDone => "already done",
            Self::AlreadyWontdo => "already won't do",
            Self::Underway => "already underway",
            Self::NotUnderway => "not underway",
            Self::AlreadyDue => "already due",
        }
    }
}

/// A task an operation left as it was: which of its primary lines, why, and
/// the place of what it said, none once `count` replaced the messages.
#[derive(Debug)]
pub(super) struct Passed {
    pub(super) at: usize,
    pub(super) why: Pass,
    pub(super) message_at: Option<usize>,
}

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
    messages: Vec<Msg>,
    notes: Vec<Msg>,
    reports: Vec<usize>,
    heads: Vec<usize>,
    passes: Vec<Passed>,
    no_op: bool,
    undo: Option<UndoRecord>,
    read: Snapshot,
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

    /// What the operation said, then the warnings about touched tasks,
    /// as the command line prints it.
    pub fn messages(&self) -> Vec<Vec<u8>> {
        self.messages.iter().map(Msg::cli).collect()
    }

    /// The indices in [`Outcome::messages`], in ascending order, of the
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

    /// Takes out the tasks the operation left as they were: their messages
    /// and their place in the tasks it read and the tasks it left. Gives
    /// why each was left, in the order the operation met them.
    pub fn take_passes(&mut self) -> Vec<Pass> {
        let passed = std::mem::take(&mut self.passes);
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
        let at = self.reports.iter_mut().chain(&mut self.heads);
        unsay(&mut self.messages, &said, at);
        passed.iter().map(|p| p.why).collect()
    }

    /// Says `said` in place of what the operation said of each task it
    /// changed. The notes stay after it, and `said` reports the change
    /// the messages it replaces did.
    pub fn count(&mut self, said: String) {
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

    /// The lists as the operation left them, moved out of the outcome.
    pub fn into_after(self) -> Snapshot {
        Arc::unwrap_or_clone(self.after)
    }

    /// The lists as the operation read them, which `before` points
    /// into.
    pub const fn read(&self) -> &Snapshot {
        &self.read
    }

    /// The lists as the operation left them, which `tasks`, `spawned`
    /// and `changed` point into.
    pub fn after(&self) -> &Snapshot {
        &self.after
    }

    /// The tasks of `before`.
    #[cfg(test)]
    pub(super) fn tasks_before(&self) -> impl Iterator<Item = &Task> {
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
        let tasks = tx.tasks_after(&after, tx.primary.iter().map(|p| p.line));
        let spawned =
            sorted(tx.tasks_after(&after, tx.spawned.iter().copied()));
        let changed = sorted(tx.tasks_after(&after, tx.side.iter().copied()));
        let touched = [&tasks, &spawned, &changed]
            .into_iter()
            .flatten()
            .filter_map(|id| after.task(*id));
        let silent = tx.messages.is_empty();
        for warning in after.warnings_for(touched) {
            tx.note(warning);
        }
        let (mut messages, mut notes) =
            (tx.messages.clone(), tx.notes.clone());
        if no_op && silent {
            messages.push(NOTHING_CHANGED.into());
        }
        tx.place_names(&mut messages, &after);
        tx.place_names(&mut notes, &after);
        if !env.actor.is_human() {
            let lost: Vec<usize> = (0..messages.len())
                .filter(|&at| by_line(&messages[at]))
                .collect();
            notes.retain(|note| !by_line(note));
            let passes =
                tx.passes.iter_mut().filter_map(|p| p.message_at.as_mut());
            let at = tx.reports.iter_mut().chain(&mut tx.heads).chain(passes);
            unsay(&mut messages, &lost, at);
        }
        // A write that only took blank lines away has nothing to undo.
        let undo = (env.record_undo && !no_op)
            .then(|| tx.undo(action, written, (&todo, &done), &after))
            .filter(|rec| rec.files.iter().any(|f| !f.changes.is_empty()));
        Outcome {
            before: tx.tasks_before(),
            renumbered: tx.renumbered(),
            tasks,
            spawned,
            changed,
            messages,
            notes,
            reports: tx.reports,
            heads: tx.heads,
            passes: tx.passes,
            no_op,
            undo,
            read: tx.snap,
            after,
        }
    }
}

impl Tx {
    /// The tasks the lines of `refs` are in `after`.
    pub(super) fn tasks_after(
        &self,
        after: &Snapshot,
        refs: impl IntoIterator<Item = LineRef>,
    ) -> Vec<TaskId> {
        let todo = self.todo.positions();
        let done = self.done.positions();
        refs.into_iter()
            .filter_map(|r| {
                let at = r.source.pick(&todo, &done);
                let at = at.get(r.index).copied().flatten()?;
                after.at(r.source, Nr::from_index(at)?).map(Task::task_id)
            })
            .collect()
    }

    /// Gives the names in `messages` the line their row has in the list
    /// the write leaves, from one lookup of the positions of each file; a
    /// row the write removed or blanked keeps the line it was read at. A
    /// name loses an id that does not find its row there (another line of
    /// the write carries it too), and is typed by its line if it was by it.
    fn place_names(&self, messages: &mut [Msg], after: &Snapshot) {
        let (todo, done) = (self.todo.positions(), self.done.positions());
        for name in messages.iter_mut().flat_map(Msg::names_mut) {
            let Some((source, index)) = name.row.take() else {
                continue;
            };
            let row = self.file(source).rows().get(index);
            // A name read at a row a move reused is of the task it was, no
            // longer the id the row has: it keeps its read line alone.
            let reused = row.is_some_and(Row::replaced)
                && matches!(name.place, Some(Place::Read(_)));
            if reused {
                name.id = None;
            }
            let gone = row.is_none_or(|r| r.is_gone() || reused);
            let at = source.pick(&todo, &done).get(index).copied().flatten();
            if let (false, Some(nr)) = (gone, at.and_then(Nr::from_index)) {
                name.place = Some(Place::Written(nr));
                drop_lost_id(name, (source, nr), after);
            }
        }
    }

    /// Whether a line that was read, and is not primary, has another
    /// number.
    fn renumbered(&self) -> bool {
        [Source::Todo, Source::Done].into_iter().any(|source| {
            let skip: HashSet<usize> = self
                .primary
                .iter()
                .filter(|p| p.line.source == source)
                .map(|p| p.line.index)
                .collect();
            self.file(source).shifted(&skip)
        })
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
        self.primary
            .iter()
            .map(|p| p.line)
            .chain(of_tasks)
            .collect()
    }

    fn undo(
        &self,
        action: &str,
        written: &[Source],
        (todo, done): (&SealedFile, &SealedFile),
        after: &Snapshot,
    ) -> UndoRecord {
        let own = self.own_lines();
        let mut files: Vec<_> = written
            .iter()
            .map(|&s| {
                let (before, now) = (self.snap.file(s), after.file(s));
                let rows = own.iter().filter(|r| r.source == s);
                self.file(s).record(
                    before,
                    now,
                    s.pick(&todo.bytes, &done.bytes),
                    &rows.map(|r| r.index).collect(),
                )
            })
            .collect();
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
        }
    }
}

/// Takes the messages at `said`, in ascending order, out of `messages`,
/// and moves each index of `at` back past those it pointed after.
fn unsay<'a>(
    messages: &mut Vec<Msg>,
    said: &[usize],
    at: impl IntoIterator<Item = &'a mut usize>,
) {
    for at in at {
        *at -= said.partition_point(|m| m < at);
    }
    let mut said = said.iter().peekable();
    let mut at = 0;
    messages.retain(|_| {
        at += 1;
        said.next_if_eq(&&(at - 1)).is_none()
    });
}

/// Whether `msg` gives the steps out of a still done line by its line, as
/// it does once the write left its id on another line too: an agent, who
/// names a task by id, cannot run them, and `lsty id` keeps that id.
fn by_line(msg: &Msg) -> bool {
    let lost = |part: &Part| matches!(part, Part::Name(n) if n.id.is_none());
    msg.kind() == Some(NoteKind::StillDone) && msg.parts().iter().any(lost)
}

/// `ids` in file order, the todo file first.
fn sorted(mut ids: Vec<TaskId>) -> Vec<TaskId> {
    ids.sort();
    ids
}

/// Takes from `name`, line `nr` of `source`, an id that does not find
/// that line in the list the write leaves; a name typed as that id is then
/// typed by its line.
fn drop_lost_id(
    name: &mut Name,
    (source, nr): (Source, Nr),
    after: &Snapshot,
) {
    let finds = |id: &Id| after.id_finds(id.as_str().as_bytes(), source, nr);
    let lost = name.id.take_if(|id| !finds(id));
    if lost.is_some_and(|id| name.typed == format!("id:{id}")) {
        name.typed = name.source.numbered(nr);
    }
}

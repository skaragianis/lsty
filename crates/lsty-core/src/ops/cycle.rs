//! The cycle check of the rule layer: a `dep:` that puts its task on a
//! loop of tasks, open or done, is refused; a loop a write brings in all
//! the same (typing kept, a reopen, an undo, an id moved) is said.

use std::{
    borrow::Borrow,
    cell::OnceCell,
    collections::HashSet,
    hash::{Hash, Hasher},
};

use super::{
    env::Env,
    lifecycle::for_actor,
    staged::{LineRef, Row},
    tx::Tx,
};
use crate::{
    errs::{Clause, Code, Error, Field, Name, Ref, Result},
    list::{Loops, Snapshot, Task, TaskId},
    todotxt::{FEW, Line, compared, scan},
};

/// Tasks that are asked about again and again: scanned when few, held in
/// a set built at the first ask when many.
pub(super) struct Among<'a, T> {
    ids: &'a [T],
    set: OnceCell<HashSet<T>>,
}

impl<'a, T: Copy + Eq + Hash> Among<'a, T> {
    pub(super) fn new(ids: &'a [T]) -> Self {
        compared(1);
        Self {
            ids,
            set: OnceCell::new(),
        }
    }

    pub(super) fn has<Q>(&self, id: &Q) -> bool
    where
        T: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        if self.ids.len() <= FEW {
            compared(self.ids.len());
            return self.ids.iter().any(|have| have.borrow() == id);
        }
        let set = self.set.get_or_init(|| self.ids.iter().copied().collect());
        set.contains(id)
    }
}

/// A task of the list a write leaves as the write read it: whether it
/// was open, and the tasks it waited for, asked about link by link.
struct Read<'a> {
    open: bool,
    waited: Among<'a, TaskId>,
}

impl Tx {
    /// Refuses every new `dep:` that closes a loop.
    pub(super) fn check_cycles(&mut self, env: &Env<'_>) -> Result<()> {
        let after = self.snapshot_after(env);
        match self.dep_loop(&after) {
            Some(path) => {
                Err(self.cycle_error(&after, &path, env.actor.is_human()))
            }
            None => Ok(()),
        }
    }

    /// Says each loop the write brings in, once per new link: from each
    /// task to one it now is blocked by and was not (a `dep:` typed, a
    /// reopen, an undo), around open tasks; else, to one it now waits for
    /// and did not (a `dep:` on a done task, an id that moved to its twin),
    /// around tasks open or done. Each is the shortest such loop; a loop
    /// already said is not said again.
    pub(super) fn say_cycles_back(&mut self, env: &Env<'_>) {
        let after = self.snapshot_after(env);
        // Only a task that waits can lead a new link.
        let tasks = after.tasks().iter();
        let tasks = tasks.filter(|t| !after.waits(t).is_empty());
        let kinds = [
            after.loops(Snapshot::blockers),
            after.loops(Snapshot::waits),
        ];
        let mut loops = Vec::new();
        for t in tasks {
            let read = self.read_as(t);
            let read = Read {
                open: read.is_some_and(Task::is_open),
                waited: Among::new(
                    read.map_or(&[][..], |r| self.snap.waits(r)),
                ),
            };
            let back = |&p: &TaskId| self.new_loop(&kinds, (t, &read), p);
            loops.extend(after.waits(t).iter().filter_map(back));
        }
        // The task the write changed leads its loop.
        let row = |t: TaskId| after.task(t).and_then(|t| self.row_of(t));
        loops.sort_by_key(|path| !row(path[0]).is_some_and(Row::changed));
        // The first loop is held apart: the one loop most writes say needs
        // no table.
        let (mut first, mut said) = (None, HashSet::new());
        for path in &loops {
            let ring = Ring::of(path);
            let new = match &first {
                None => {
                    first = Some(ring);
                    true
                }
                Some(once) => *once != ring && said.insert(ring),
            };
            if !new {
                continue;
            }
            let tasks = path.iter().filter_map(|&t| after.task(t));
            let human = env.actor.is_human();
            let name =
                |t| for_actor(&after, t, self.name_written(&after, t), human);
            let around = tasks.map(name);
            self.say(Clause::Looped(around.collect()));
        }
    }

    /// The loop back to `task` through its link to `pre`, when the link is
    /// new: one of open tasks when `pre` is a new blocker, else one through
    /// tasks open or done when it is a new wait. A link blocks when both
    /// its tasks are open; `read` is the task as the write read it.
    fn new_loop(
        &self,
        [open, all]: &[Loops<'_>; 2],
        (task, read): (&Task, &Read<'_>),
        pre: TaskId,
    ) -> Option<Vec<TaskId>> {
        let after = open.snap;
        let is_open =
            |snap: &Snapshot, t| snap.task(t).is_some_and(Task::is_open);
        // `pre` as the write read it, when the task waited for it then
        let had = self.was_of(after, pre).filter(|p| read.waited.has(p));
        let was_blocker =
            had.is_some_and(|p| read.open && is_open(&self.snap, p));
        let walk =
            |kind: &Loops<'_>| kind.through(task.task_id(), [pre].into_iter());
        let blocker = task.is_open() && is_open(after, pre) && !was_blocker;
        let found = blocker.then(|| walk(open)).flatten();
        found.or_else(|| had.is_none().then(|| walk(all))?)
    }

    /// The task `pre` of the list the write leaves, as the write read it.
    fn was_of(&self, after: &Snapshot, pre: TaskId) -> Option<TaskId> {
        after.task(pre).and_then(|p| self.row_of(p)?.was())
    }

    /// The task `task` of the list the write leaves, as the write read it.
    fn read_as(&self, task: &Task) -> Option<&Task> {
        self.snap.task(self.row_of(task)?.was()?)
    }

    /// The row of the task `task` of the list the write leaves.
    fn row_of(&self, task: &Task) -> Option<&Row> {
        let file = self.file(task.source());
        let index = file.order().get(task.nr().index());
        index.and_then(|&i| file.rows().get(i))
    }

    /// The ids of the `dep:` tokens `now`, the line of the row, gained
    /// over the task it was read as, in place or moved here; one may be
    /// named twice.
    pub(super) fn new_deps<'l>(
        &self,
        row: &Row,
        now: &'l Line,
    ) -> Vec<&'l [u8]> {
        let mut deps = now.deps().peekable();
        if !row.edited() || deps.peek().is_none() {
            return Vec::new();
        }
        let was = row.was().and_then(|t| self.line(t));
        let mut had: Vec<&[u8]> = was.map_or_default(|l| l.deps().collect());
        // many: sorted in place, so that nothing is held beside them
        let many = had.len() > FEW;
        if many {
            had.sort_unstable();
        }
        let has = |id| {
            if many {
                had.binary_search(&id).is_ok()
            } else {
                scan(had.iter().copied(), id)
            }
        };
        deps.filter(|&id| !has(id)).collect()
    }

    /// The first loop a new link closes: the row's task, then the tasks
    /// around back to it, open or done. A link is new when the task did
    /// not have it when read, and made by a `dep:` the row gained or, for a
    /// task that now waits for itself, by any edit (an `id:` its own
    /// `dep:` names). A `dep:` that follows its task to a new id is the
    /// same link.
    fn dep_loop(&self, after: &Snapshot) -> Option<Vec<TaskId>> {
        let loops = after.loops(Snapshot::waits);
        // A line emptied links nothing, and is not parsed to see so.
        let mut linking = self.edited_rows().filter(|(_, row)| !row.is_gone());
        linking.find_map(|(at, row)| {
            let now = row.line();
            let added = self.new_deps(row, &now);
            if added.is_empty() && !names_itself(&now) {
                return None;
            }
            let id = *self.tasks_after(after, [at]).first()?;
            let task = after.task(id)?;
            if added.len() <= FEW {
                loops.through(id, self.few_new(after, task, &added))
            } else {
                loops.through(
                    id,
                    self.many_new(after, task, &added).into_iter(),
                )
            }
        })
    }

    /// The links of `task` that are new, and named by the few `added` or
    /// to itself, compared one by one as `through` asks.
    fn few_new<'s>(
        &'s self,
        after: &'s Snapshot,
        task: &'s Task,
        added: &'s [&'s [u8]],
    ) -> impl Iterator<Item = TaskId> + 's {
        let (id, read) = (task.task_id(), self.read_as(task));
        let named =
            move |p| id_named(after, p, |n| scan(added.iter().copied(), n));
        let waited = move |q| {
            let waits = read.map_or(&[][..], |t| self.snap.waits(t));
            scan(waits.iter().copied(), q)
        };
        let new = move |&p: &TaskId| {
            let was = self.was_of(after, p);
            (p == id || named(p)) && !was.is_some_and(waited)
        };
        after.waits(task).iter().copied().filter(new)
    }

    /// The same with many `added`: sets, dropped on return.
    fn many_new(
        &self,
        after: &Snapshot,
        task: &Task,
        added: &[&[u8]],
    ) -> Vec<TaskId> {
        let id = task.task_id();
        let set: HashSet<&[u8]> = added.iter().copied().collect();
        let waits = self.read_as(task).map(|t| self.snap.waits(t));
        let waited = waits.map(Among::new);
        let new = |&p: &TaskId| {
            let was = self.was_of(after, p);
            let had = |q| waited.as_ref().is_some_and(|w| w.has(&q));
            (p == id || id_named(after, p, |n| set.contains(n)))
                && !was.is_some_and(had)
        };
        after.waits(task).iter().copied().filter(new).collect()
    }

    /// The refusal: each task named, for the `human` or the agent, by its
    /// line as read and the id it was read with, or, one the write would
    /// add, by the line it would have.
    pub(super) fn cycle_error(
        &self,
        after: &Snapshot,
        path: &[TaskId],
        human: bool,
    ) -> Error {
        let tasks = path.iter().filter_map(|id| after.task(*id));
        let (names, refs): (Vec<_>, Vec<_>) =
            tasks.map(|task| self.name_read(after, task, human)).unzip();
        let mut err = Error::new(Code::Cycle, Clause::Cycle(names));
        if let Some(first) = refs.first() {
            err = err.with_task(first.clone());
        }
        err.with_field("path", Field::Refs(refs))
    }

    /// The task `task` of the list the write leaves as a refusal names it
    /// and refers to it. A refused write leaves both files as read, so a
    /// task the write read, in place or moved, is named by its line and id
    /// as read, for an agent by that id when it finds the task; one the
    /// write added is in neither file, and is named by the line it would
    /// have, as an added line is.
    pub(super) fn name_read(
        &self,
        after: &Snapshot,
        task: &Task,
        human: bool,
    ) -> (Name, Ref) {
        let name = match self.read_as(task) {
            Some(read) => {
                let name = self.snap.name(read, read.handle());
                for_actor(&self.snap, read, name, human)
            }
            None => self.name_written(after, task),
        };
        (name, self.ref_read(after, task))
    }

    /// The task as `name_read` refers to it: one the write added has no id,
    /// as the refused write leaves it in no file.
    pub(super) fn ref_read(&self, after: &Snapshot, task: &Task) -> Ref {
        let read = self.read_as(task).map(|read| self.snap.ref_of(read));
        read.unwrap_or_else(|| Ref {
            id: None,
            ..after.ref_of(task)
        })
    }

    /// The task as a message names it: by its row when the write read it,
    /// else by its number and `id:`.
    pub(super) fn name_written(&self, after: &Snapshot, task: &Task) -> Name {
        let (source, typed) = (task.source(), task.nr().to_string());
        let row = self.file(source).order().get(task.nr().index());
        if let Some(&index) = row {
            return self.row_name(LineRef { source, index });
        }
        Name::new(typed, source, None).by_found(after.found_id(task))
    }
}

/// A loop without its first task again at its end, read from its least
/// task: equal, and hashed alike, for each of its rotations. A shortest
/// loop passes each task once, so two loops over the same links are equal.
struct Ring<'a>(&'a [TaskId], &'a [TaskId]);

impl<'a> Ring<'a> {
    fn of(path: &'a [TaskId]) -> Self {
        let ring = path.split_last().map_or(path, |(_, ring)| ring);
        let least = ring.iter().enumerate().min_by_key(|&(_, t)| t);
        let (back, front) = ring.split_at(least.map_or(0, |(at, _)| at));
        Ring(front, back)
    }

    fn tasks(&self) -> impl Iterator<Item = &TaskId> {
        self.0.iter().chain(self.1)
    }
}

impl PartialEq for Ring<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.tasks().eq(other.tasks())
    }
}

impl Eq for Ring<'_> {}

impl Hash for Ring<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.tasks().for_each(|t| t.hash(state));
    }
}

/// Whether the id of the task `p` of `after` is one `named` accepts.
fn id_named(
    after: &Snapshot,
    p: TaskId,
    named: impl Fn(&[u8]) -> bool,
) -> bool {
    let id = after.task(p).and_then(|p| after.id_text(p));
    id.is_some_and(named)
}

/// Whether `line` has a `dep:` on its own id.
fn names_itself(line: &Line) -> bool {
    let id = line.tokens().find(|t| t.is_tag(b"id"));
    id.is_some_and(|id| line.deps().any(|dep| dep == id.value))
}

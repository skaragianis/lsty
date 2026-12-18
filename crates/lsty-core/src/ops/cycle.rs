//! The cycle check of the rule layer: a `dep:` that puts its task on a
//! loop of tasks, open or done, is refused; a loop a write brings in all
//! the same (typing kept, a reopen, an undo, an id moved) is said.

use super::{
    env::Env,
    staged::{LineRef, Row},
    tx::Tx,
};
use crate::{
    errs::{Code, Error, Field, Id, Msg, Name, Ref, Result},
    list::{Links, Loops, Snapshot, Task, TaskId},
    todotxt::Line,
};

impl Tx {
    /// Refuses every new `dep:` that closes a loop.
    pub(super) fn check_cycles(&mut self, env: &Env<'_>) -> Result<()> {
        let after = self.snapshot_after(env);
        match self.dep_loop(&after) {
            Some(path) => Err(self.cycle_error(&after, &path)),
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
        let tasks = after.tasks().iter().filter(|t| !t.waits().is_empty());
        let kinds = [after.loops(Task::blockers), after.loops(Task::waits)];
        let mut loops: Vec<_> = tasks
            .flat_map(|t| {
                let read = self.read_as(t);
                let back = |&p: &TaskId| self.new_loop(&kinds, (t, read), p);
                t.waits().iter().filter_map(back).collect::<Vec<_>>()
            })
            .collect();
        // The task the write changed leads its loop.
        let row = |t: TaskId| after.task(t).and_then(|t| self.row_of(t));
        loops.sort_by_key(|path| !row(path[0]).is_some_and(Row::changed));
        let mut said: Vec<&[TaskId]> = Vec::new();
        for path in &loops {
            let same = |p: &&[TaskId]| {
                path.windows(2).all(|l| p.windows(2).any(|w| w == l))
            };
            if said.iter().any(same) {
                continue;
            }
            let tasks = path.iter().filter_map(|&t| after.task(t));
            let around = arrows(tasks.map(|t| self.name_written(&after, t)));
            self.say(Msg::looped(around.then(" is now a dependency cycle")));
            said.push(path);
        }
    }

    /// The loop back to `task` through its link to `pre`, when the link is
    /// new: one of open tasks when `pre` is a new blocker, else one through
    /// tasks open or done when it is a new wait. `read` is the task as the
    /// write read it.
    fn new_loop(
        &self,
        [open, all]: &[Loops<'_>; 2],
        (task, read): (&Task, Option<&Task>),
        pre: TaskId,
    ) -> Option<Vec<TaskId>> {
        let after = open.snap;
        let new = |links: Links| !self.was_link(after, (read, pre), links);
        let walk =
            |kind: &Loops<'_>| kind.through(task.task_id(), [pre].into_iter());
        let blocker = task.blockers().contains(&pre) && new(Task::blockers);
        let found = blocker.then(|| walk(open)).flatten();
        found.or_else(|| new(Task::waits).then(|| walk(all))?)
    }

    /// Whether `read`, the task as the write read it, had of its `links`
    /// the one read as the task `pre` of the list the write leaves.
    fn was_link(
        &self,
        after: &Snapshot,
        (read, pre): (Option<&Task>, TaskId),
        links: Links,
    ) -> bool {
        let pre = after.task(pre).and_then(|p| self.row_of(p)?.was());
        read.zip(pre).is_some_and(|(t, p)| links(t).contains(&p))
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

    /// The ids of the `dep:` tokens the row gained over the task it was
    /// read as, in place or moved here.
    pub(super) fn new_deps(&self, row: &Row) -> Vec<Vec<u8>> {
        if !row.edited() {
            return Vec::new();
        }
        let was = row.was().and_then(|t| self.line(t));
        let have = was.map_or_default(|l| l.tags().deps);
        let now = Line::parse_shared(&row.raw);
        now.tags()
            .deps
            .into_iter()
            .filter(|id| !have.contains(id))
            .map(<[u8]>::to_vec)
            .collect()
    }

    /// The first loop a new `dep:` closes: the row's task, then the tasks
    /// around back to it, open or done.
    fn dep_loop(&self, after: &Snapshot) -> Option<Vec<TaskId>> {
        let loops = after.loops(Task::waits);
        self.edited_rows().find_map(|(at, row)| {
            let added = self.new_deps(row);
            if added.is_empty() {
                return None;
            }
            let id = *self.tasks_after(after, [at]).first()?;
            let task = after.task(id)?;
            let named = |&p: &TaskId| {
                let p = after.task(p).and_then(|p| after.id_of(p));
                p.is_some_and(|n| added.iter().any(|a| a == n))
            };
            let pres = task.waits().iter().copied().filter(named);
            loops.through(id, pres)
        })
    }

    /// The refusal, with the numbers the lines will have; each task is
    /// named by its row, which is in the list read unless the write added
    /// it, and by the id it was read with.
    pub(super) fn cycle_error(
        &self,
        after: &Snapshot,
        path: &[TaskId],
    ) -> Error {
        let tasks = path.iter().filter_map(|id| after.task(*id));
        let (names, refs): (Vec<_>, Vec<_>) =
            tasks.map(|task| self.name_read(after, task)).unzip();
        let said = arrows(names.into_iter());
        let mut err = Error::named(
            Code::Cycle,
            said.then(" would be a dependency cycle"),
        );
        if let Some(first) = refs.first() {
            err = err.with_task(first.clone());
        }
        err.with_field("path", Field::Refs(refs))
    }

    /// The task as a message names it: by its number and `id:` in the list
    /// the write leaves.
    pub(super) fn name_after(&self, after: &Snapshot, task: &Task) -> Name {
        self.name_written(after, task).typed(task.handle())
    }

    /// The task as a refusal names it and refers to it: by its number in
    /// the list the write leaves, and by the id it was read with.
    pub(super) fn name_read(
        &self,
        after: &Snapshot,
        task: &Task,
    ) -> (Name, Ref) {
        let mut name = self.name_after(after, task);
        self.as_read(&mut name);
        let r = Ref {
            id: name.id.as_ref().map(Id::to_string),
            ..after.ref_of(task)
        };
        (name, r)
    }

    /// The task as a message names it: by its row when the write read it,
    /// else by its number and `id:`.
    pub(super) fn name_written(&self, after: &Snapshot, task: &Task) -> Name {
        let (source, typed) = (task.source(), task.nr().to_string());
        let row = self.file(source).order().get(task.nr().index());
        if let Some(&index) = row {
            return self.row_name(LineRef { source, index });
        }
        Name::new(typed, after.id_of(task), source, None)
    }
}

/// The tasks of a path, in its order: `1 → 2 → 1`.
fn arrows(names: impl Iterator<Item = Name>) -> Msg {
    names.enumerate().fold(Msg::default(), |said, (i, name)| {
        if i == 0 { said } else { said.then(" → ") }.and(name)
    })
}

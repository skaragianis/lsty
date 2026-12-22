//! The loop check of the rule layer: a write that would leave a task it
//! wrote on a loop, or name one on a loop by its id, is refused.

use std::{cell::LazyCell, sync::Arc};

use super::{
    env::Env,
    lifecycle::for_actor,
    run::Rules,
    staged::{LineRef, Path, Row},
    tx::Tx,
};
use crate::{
    errs::{Clause, Code, Error, Field, Hint, Name, Ref, Result, Source},
    list::{Loops, Snapshot, Task, TaskId},
    todotxt::{FEW, Line, scan},
};

impl Tx {
    /// Refuses a write that leaves a task it wrote on a loop, or that makes
    /// an id name a task on one.
    pub(super) fn check_loops(
        &mut self,
        env: &Env<'_>,
        rules: Rules,
    ) -> Result<()> {
        let after = self.snapshot_after(env);
        let Some(path) = self.left_on(&after) else {
            return Ok(());
        };
        let human = env.actor.is_human();
        let err = self.cycle_error(&after, &path, human);
        Err(match self.link_to_cut(&after, &path, rules) {
            Some(link) => err.with_hint(self.way_out(link, human)),
            None => err,
        })
    }

    /// The loop the write is refused for: the first a row it wrote is on
    /// ([`Look::own`]), or the first twin that an id it took off a row, or
    /// moved with one, names now and did not before. A list without links
    /// costs next to nothing.
    fn left_on(&self, after: &Snapshot) -> Option<Vec<TaskId>> {
        if !after.has_links() {
            return None;
        }
        let loops = after.loops(Snapshot::waits);
        let look = Look {
            tx: self,
            after,
            loops,
        };
        // the positions are filled once a row asks for one
        let task_at = LazyCell::new(|| self.task_after(after));
        // a row taken out matters only for the twin its id names now
        let twins = self.snap.has_twins();
        let mut rows = self.rows_where(|row| touched(row, twins));
        rows.find_map(|(at, row)| {
            let gone = row.is_gone();
            if gone && !twins {
                return None;
            }
            look.row(row, if gone { None } else { task_at(at) })
        })
    }

    /// Whether `task`, as read, was on a loop, through tasks open or done.
    fn was_on_loop(&self, task: &Task) -> bool {
        let waits = self.snap.waits(task).iter().copied();
        let loops = self.snap.loops(Snapshot::waits);
        loops.through(task.task_id(), waits).is_some()
    }

    /// The task `task` of the list the write leaves as the write read it, in
    /// place or before a move, when its id named it then.
    fn led(&self, task: &Task) -> Option<&Task> {
        let row = self.row_of(task)?;
        [row.task, row.origin].into_iter().flatten().find_map(|t| {
            let read = self.snap.task(t)?;
            let first = self.snap.first_with(self.snap.id_text(read)?)?;
            (first.task_id() == t).then_some(read)
        })
    }

    /// The task `task` of the list the write leaves, as the write read it: in
    /// place, also when a move was finished onto it, else before its move.
    fn read_as(&self, task: &Task) -> Option<&Task> {
        let row = self.row_of(task)?;
        self.snap.task(row.task.or(row.origin)?)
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
        let had = among(was.map_or_default(|l| l.deps().collect()));
        deps.filter(|&id| !had(id)).collect()
    }

    /// The refusal: each task named, for the `human` or the agent, by its
    /// line as read and the id it was read with, or, one the write would
    /// add, by the line it would have. The loop is there, or the write would
    /// close it.
    pub(super) fn cycle_error(
        &self,
        after: &Snapshot,
        path: &[TaskId],
        human: bool,
    ) -> Error {
        let tasks = path.iter().filter_map(|id| after.task(*id));
        let there = path.windows(2).all(|l| self.held(after, l).is_some())
            && tasks.clone().all(|task| self.led(task).is_some());
        let (names, refs): (Vec<_>, Vec<_>) =
            tasks.map(|task| self.name_read(after, task, human)).unzip();
        let mut err = Error::new(Code::Cycle, Clause::Cycle(names, there));
        if let Some(first) = refs.first() {
            err = err.with_task(first.clone());
        }
        err.with_field("path", Field::Refs(refs))
    }

    /// The link `link` of the list the write leaves as the write read it: its
    /// first task, and the one it waited for then by the id of the second,
    /// which may be a twin that the second takes over from.
    fn held(
        &self,
        after: &Snapshot,
        link: &[TaskId],
    ) -> Option<(&Task, &Task)> {
        let from = self.read_as(after.task(*link.first()?)?)?;
        let id = after.id_text(after.task(*link.get(1)?)?)?;
        let to = self.snap.first_with(id)?;
        let waits = self.snap.waits(from).contains(&to.task_id());
        waits.then_some((from, to))
    }

    /// The first link of the loop `path` that the todo file holds and a step
    /// can cut.
    fn link_to_cut(
        &self,
        after: &Snapshot,
        path: &[TaskId],
        rules: Rules,
    ) -> Option<(&Task, &Task)> {
        let links = path.windows(2).map(|l| self.held(after, l));
        let in_todo = |l: &(&Task, &Task)| l.0.source() == Source::Todo;
        match rules {
            // a loop the write's own `dep:` closes has no step but to leave
            // it out
            Rules::Apply => links.map_while(|l| l).find(in_todo),
            Rules::Paste => links.flatten().find(in_todo),
            // the step it refuses is dropped
            Rules::Skip => None,
        }
    }

    /// The step that opens a loop: its link cut, with each other that leads
    /// its task back to itself.
    fn way_out(&self, (from, to): (&Task, &Task), human: bool) -> Hint {
        let mut on: Vec<TaskId> =
            self.snap.blockers_back(from.task_id()).collect();
        if !on.contains(&to.task_id()) {
            on.push(to.task_id());
        }
        let name = |t: &Task| {
            let name = self.snap.name(t, t.handle());
            for_actor(&self.snap, t, name, human)
        };
        let on = on.into_iter().filter_map(|t| self.snap.task(t));
        Hint::Undep(name(from), on.map(name).collect())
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
        let source = task.source();
        let row = self.file(source).order().get(task.nr().index());
        if let Some(&index) = row {
            return self.row_name(LineRef { source, index });
        }
        Name::new(task.nr().to_string(), source, None)
            .by_found(after.found_id(task))
    }
}

/// Whether an id is one of `ids`: many are sorted in place, so that nothing
/// is held beside them.
fn among(mut ids: Vec<&[u8]>) -> impl Fn(&[u8]) -> bool + '_ {
    let many = ids.len() > FEW;
    if many {
        ids.sort_unstable();
    }
    move |id| {
        if many {
            ids.binary_search(&id).is_ok()
        } else {
            scan(ids.iter().copied(), id)
        }
    }
}

/// Whether the write touched `row`, which one taken out of a list without
/// `twins` need not say. The order of the tests is measured.
fn touched(row: &Row, twins: bool) -> bool {
    let placed = row.moved || row.origin.is_some();
    if Arc::ptr_eq(&row.raw, &row.orig) && !row.removed {
        return placed;
    }
    (twins || !row.raw.is_empty()) && (placed || row.changed())
}

/// The loops of the list `after` a write leaves, asked about row by row.
struct Look<'a> {
    tx: &'a Tx,
    after: &'a Snapshot,
    loops: Loops<'a>,
}

impl Look<'_> {
    /// The loop the write is refused for by `row`, which is the task `now`.
    fn row(&self, row: &Row, now: Option<&Task>) -> Option<Vec<TaskId>> {
        let (tx, after) = (self.tx, self.after);
        let read = row.was().and_then(|t| tx.snap.task(t));
        let had = read.and_then(|t| tx.snap.id_text(t));
        let named = now.and_then(|t| after.id_text(t)) != had;
        let own = now.and_then(|t| self.own((row, read), t, named));
        own.or_else(|| {
            read.filter(|t| (named || row.moved) && t.shares_id())?;
            // the twin its id names now
            let twin = after.first_with(had?)?;
            tx.led(twin).is_none().then(|| self.any(twin))?
        })
    }

    /// The shortest loop `task` is on, through tasks open or done.
    fn any(&self, task: &Task) -> Option<Vec<TaskId>> {
        let waits = self.after.waits(task);
        if waits.is_empty() {
            return None;
        }
        self.loops.through(task.task_id(), waits.iter().copied())
    }

    /// The loop the write leaves `task` on, which is `row` now and was
    /// `read`, when the write is of it: any loop for an id (`named`) or a
    /// `dep:` the action itself gave it, else one of open tasks, which the
    /// list shows. One a rule wrote counts when it was on none before.
    fn own(
        &self,
        (row, read): (&Row, Option<&Task>),
        task: &Task,
        named: bool,
    ) -> Option<Vec<TaskId>> {
        let (tx, after) = (self.tx, self.after);
        if after.waits(task).is_empty() {
            return None;
        }
        if row.path < Path::Action {
            let found = self.any(task);
            let was = |_: &_| tx.led(task).is_some_and(|t| tx.was_on_loop(t));
            return found.filter(|path| !was(path));
        }
        // a text put back as it was read is no write
        if row.as_read()
            || read.is_some_and(|t| *tx.snap.line(t).raw() == *row.raw)
        {
            return None;
        }
        if named || task.cycle() {
            return self.any(task);
        }
        let added = tx.new_deps(row, after.line(task));
        if added.is_empty() {
            return None;
        }
        let added = among(added);
        let gained = |&p: &TaskId| {
            let id = after.task(p).and_then(|p| after.id_text(p));
            id.is_some_and(&added)
        };
        let new = after.waits(task).iter().copied().filter(gained);
        self.loops.through(task.task_id(), new)
    }
}

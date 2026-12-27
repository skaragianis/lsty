//! The loop check of the rule layer: a write that would leave a task it
//! wrote on a loop, or name one on a loop by its id, is refused.

use std::cell::{LazyCell, RefCell};

use super::{
    env::Env,
    ids::seeded,
    lifecycle::{cut_step, for_actor},
    run::Rules,
    staged::{LineRef, Path, Row},
    tx::Tx,
};
use crate::{
    errs::{Clause, Code, Error, Field, Name, Ref, Result, Source},
    list::{Loops, Snapshot, Task, TaskId, TaskSet},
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
        let Some(path) = self.left_on(&after, rules) else {
            return Ok(());
        };
        let human = env.actor.is_human();
        let err = self.cycle_error(&after, &path, human);
        Err(match self.link_to_cut(&after, &path, rules) {
            Some((from, to)) => {
                let named = (from, self.snap.name(from, from.handle()));
                err.with_hint(cut_step(&self.snap, named, to, human))
            }
            None => err,
        })
    }

    /// The loop the write is refused for: the first a row it wrote is on
    /// ([`Look::own`]), or the first twin that an id it took off a row, or
    /// moved with one, names now and did not before; else the one a rule
    /// closed on a task that was on one already ([`Look::closed`]). A list
    /// without links costs next to nothing.
    fn left_on(&self, after: &Snapshot, rules: Rules) -> Option<Vec<TaskId>> {
        if !after.has_links() {
            return None;
        }
        let loops = after.loops(Snapshot::waits);
        let look = Look {
            tx: self,
            after,
            loops,
            gives_back: rules != Rules::Apply,
            ruled: RefCell::default(),
        };
        // the positions are filled once a row asks for one
        let task_at = LazyCell::new(|| self.task_after(after));
        let mut rows = self.rows_where(|row| row.moved || row.changed());
        rows.find_map(|(at, row)| look.row(row, task_at(at)))
            .or_else(|| look.closed())
    }

    /// Whether `task`, as read, was on a loop, through tasks open or done.
    fn was_on_loop(&self, task: &Task) -> bool {
        task.cycle() || self.snap.leads_to(task, task.task_id())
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

    /// Whether `from` waited for a task as the write read them, whatever
    /// ids they had: both are tasks of the list it leaves.
    fn stood<'t>(
        &'t self,
        after: &'t Snapshot,
        from: TaskId,
    ) -> impl Fn(TaskId) -> bool + 't {
        let from = after.task(from).and_then(|t| self.read_as(t));
        let waits = from.map_or_default(|t| self.snap.waits(t));
        let many = LazyCell::new(move || self.snap.set_of(waits));
        let was = move |t| match waits.len() {
            ..=FEW => waits.contains(&t),
            _ => many.contains(t),
        };
        move |to| {
            let row = after.task(to).and_then(|t| self.row_of(t));
            let read = row.map(|row| [row.task, row.origin]);
            read.into_iter().flatten().flatten().any(&was)
        }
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
        // most writes leave them as they were: nothing is collected
        if was.is_some_and(|l| l.deps().eq(now.deps())) {
            return Vec::new();
        }
        let had = among(was.map_or_default(|l| l.deps().collect()));
        deps.filter(|&id| !had(id)).collect()
    }

    /// The refusal: each task named, for the `human` or the agent, by its
    /// line as read and the id it was read with, or, one the write would
    /// add, by the line it would have. The loop is there when each of its
    /// links stood, whatever ids they had, else the write would close it.
    pub(super) fn cycle_error(
        &self,
        after: &Snapshot,
        path: &[TaskId],
        human: bool,
    ) -> Error {
        let tasks = path.iter().filter_map(|id| after.task(*id));
        let mut links = path.iter().zip(path.iter().skip(1));
        let there = links.all(|(&a, &b)| self.stood(after, a)(b));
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

/// The loops of the list `after` a write leaves, asked about row by row.
struct Look<'a> {
    tx: &'a Tx,
    after: &'a Snapshot,
    loops: Loops<'a>,
    /// Whether the write puts texts back, with links they had: an undo, a
    /// redo or a paste.
    gives_back: bool,
    /// The tasks a rule wrote that are on a loop and were on one.
    ruled: RefCell<Vec<&'a Task>>,
}

impl<'a> Look<'a> {
    /// The loop the write is refused for by `row`, which is the task `now`.
    fn row(&self, row: &Row, now: Option<&'a Task>) -> Option<Vec<TaskId>> {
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
    /// list shows.
    fn own(
        &self,
        (row, read): (&Row, Option<&Task>),
        task: &'a Task,
        named: bool,
    ) -> Option<Vec<TaskId>> {
        let (tx, after) = (self.tx, self.after);
        if after.waits(task).is_empty() {
            return None;
        }
        if row.path < Path::Action {
            return self.by_rule(task);
        }
        // a text put back as it was read is no write, where it was read: one
        // archived without its mark comes back as it is, and is open there
        let same = |t| *tx.snap.line(t).raw() == *row.raw;
        if !row.added && read.is_some_and(same) {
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

    /// The loop the write leaves `task`, which a rule wrote, on: it counts
    /// when the task was on none before, else the task is kept in `ruled`.
    fn by_rule(&self, task: &'a Task) -> Option<Vec<TaskId>> {
        let tx = self.tx;
        if !self.loops.any(task) {
            return None;
        }
        if !tx.led(task).is_some_and(|t| tx.was_on_loop(t)) {
            return self.any(task);
        }
        self.ruled.borrow_mut().push(task);
        None
    }

    /// The loop a rule closed on a task that was on one: the shortest over a
    /// link the rules made, of the first `ruled` that is an end of one. Each
    /// link they made has a task a rule wrote at one end, and one that was on
    /// no loop is refused before, so with none in `ruled` they closed none:
    /// most writes end there, and most others where they made none.
    ///
    /// The classes of all but the first task asked about are searched, or
    /// would have been for the path of each. The first was answered by a walk
    /// that ends early, so it gets one that only marks, past what the classes
    /// hold: no task is gone over twice.
    fn closed(&self) -> Option<Vec<TaskId>> {
        let on = self.ruled.take();
        let first = *on.first()?;
        let news = self.renewed(&on);
        // a rule links only by an id the list named in vain ([`Look::made`])
        let snap = &self.tx.snap;
        let none = || !snap.names_in_vain() || self.made_none(&on, &news);
        if !self.gives_back && none() {
            return None;
        }
        let ids: Vec<TaskId> = on.iter().map(|t| t.task_id()).collect();
        let walked = self.loops.first() == Some(first.task_id());
        let rest = ids.iter().copied().skip(usize::from(walked));
        self.loops.search(rest);
        let reached = self.loops.reached();
        let end = if !reached.contains(first.task_id())
            && self.closes(first, reached.clone(), &news)
        {
            first.task_id()
        } else {
            self.first_end(&ids, &news, &reached)?
        };
        self.loops.over(end, |from| self.tx.stood(self.after, from))
    }

    /// Whether the rules are known to have made no link, of the tasks `on`,
    /// those of them with a new id being `news`. The list is gone over for
    /// it only where that is likely to save the walk: for one task the walk
    /// costs little more, and an id typed is one a line may well name.
    fn made_none(&self, on: &[&Task], news: &TaskSet) -> bool {
        if on.len() > 1 && self.drawn(news) {
            !self.in_vain(news)
        } else {
            news.is_empty()
        }
    }

    /// Whether the first of `news` has the id drawn from the one it had.
    fn drawn(&self, news: &TaskSet) -> bool {
        let (tx, after) = (self.tx, self.after);
        after.tasks_in(news).next().is_some_and(|new| {
            let was = tx.read_as(new).and_then(|t| tx.snap.id_text(t));
            let is = after.id_text(new).unwrap_or_default();
            was.is_some_and(|was| seeded(was)(is.len()).as_bytes() == is)
        })
    }

    /// Whether a line that named an id in vain when read waits for one of
    /// `news`: with none, no id a rule gave made a link ([`Look::made`]).
    fn in_vain(&self, news: &TaskSet) -> bool {
        let (tx, after) = (self.tx, self.after);
        let waits =
            |t: &&Task| after.waits(t).iter().any(|&to| news.contains(to));
        let vain = |t| tx.read_as(t).is_some_and(Task::has_dangling);
        after.tasks().iter().filter(waits).any(vain)
    }

    /// Whether a link the rules made from or to `task`, which no class
    /// searched holds, closes a loop. One to it does when the task leads to
    /// the one it is of, so the walk meets each that does.
    fn closes(&self, task: &Task, mut seen: TaskSet, news: &TaskSet) -> bool {
        let (after, at) = (self.after, task.task_id());
        let to = self.made(task, news, |_| true);
        let to_it = |from: &Task, to| {
            to == at && !self.made(from, news, |t| t == at).is_empty()
        };
        after.meets(&mut seen, &to, |_, t| t == at)
            || news.contains(at) && after.meets(&mut seen, &[at], to_it)
    }

    /// The first of `on` that is an end of a link the rules made that closes
    /// a loop, by the classes searched, which hold the `reached`: the link is
    /// of one of `on` or leads to one with a new id.
    fn first_end(
        &self,
        on: &[TaskId],
        news: &TaskSet,
        reached: &TaskSet,
    ) -> Option<TaskId> {
        let (after, together) = (self.after, self.loops.together());
        let ruled = after.set_of(on);
        let mut ends = Vec::new();
        let may = |from: &&Task| {
            after.waits(from).iter().any(|&to| news.contains(to))
                || self.gives_back && ruled.contains(from.task_id())
        };
        for from in after.tasks_in(reached).filter(may) {
            let at = from.task_id();
            let mut made = self.made(from, news, |to| {
                (news.contains(to) || ruled.contains(at)) && together(at, to)
            });
            if !made.is_empty() {
                ends.push(at);
                ends.append(&mut made);
            }
        }
        let ends = self.after.set_of(&ends);
        on.iter().copied().find(|&t| ends.contains(t))
    }

    /// Where the links of `from` the rules made lead to, of those that are
    /// `within`. A rule cuts a `dep:` or has one follow its task, so it makes
    /// a link in one way: the id it gives a task is one a line named in vain
    /// when read. A write that gives texts back links them to whatever holds
    /// their ids now.
    fn made(
        &self,
        from: &Task,
        news: &TaskSet,
        within: impl Fn(TaskId) -> bool,
    ) -> Vec<TaskId> {
        let links = self.after.waits(from).iter().copied();
        let may = |&to: &TaskId| {
            (self.gives_back || news.contains(to)) && within(to)
        };
        let mut to: Vec<TaskId> = links.filter(may).collect();
        if to.is_empty() {
            return to;
        }
        let vain = || self.tx.read_as(from).is_some_and(Task::has_dangling);
        if !(self.gives_back || vain()) {
            return Vec::new();
        }
        let stood = self.tx.stood(self.after, from.task_id());
        to.retain(|&to| !stood(to));
        to
    }

    /// Those of the tasks `on` whose id is a new one.
    fn renewed(&self, on: &[&Task]) -> TaskSet {
        let (tx, after) = (self.tx, self.after);
        let new = |t: &&&Task| {
            let read = tx.read_as(t).and_then(|t| tx.snap.id_text(t));
            after.id_text(t) != read
        };
        let news: Vec<TaskId> =
            on.iter().filter(new).map(|t| t.task_id()).collect();
        after.set_of(&news)
    }
}

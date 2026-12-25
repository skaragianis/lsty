//! Dependency cycles among open tasks.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, VecDeque, hash_map::Entry},
    hash::{BuildHasherDefault, Hasher},
};

use super::snapshot::{Snapshot, Task, TaskId};

/// Which links of a task a walk follows: `Snapshot::waits` or
/// `Snapshot::blockers`.
pub(crate) type Links = for<'a> fn(&'a Snapshot, &Task) -> &'a [TaskId];

/// The places of the tasks that are part of a cycle: a path of one or more
/// blocker edges leads from each back to itself. Linear in tasks and edges.
pub(super) fn members(snap: &Snapshot) -> Vec<usize> {
    let mut search = Tarjan::new(snap, Snapshot::blockers);
    search.cyclic = Some(Vec::new());
    // A task without blockers is a component of its own and on no cycle:
    // it needs no search of its own, and one that reaches it finishes it.
    for (root, task) in snap.tasks.iter().enumerate() {
        if task.links.blockers > 0 {
            search.search(root);
        }
    }
    search.cyclic.unwrap_or_default()
}

/// Where a task is in a search, as its number and its low-link. Number
/// `UNSEEN` is a task not reached; below `DONE`, the number it was entered
/// by while on the stack; from `DONE` up, `DONE` and the number of the
/// component it was popped in, which lowers no low-link. Zeroed is a task
/// not reached, so a list's nodes cost no more than an allocation of
/// zeroes.
type Node = [u32; 2];

const NUMBER: usize = 0;
const LOW: usize = 1;
const UNSEEN: u32 = 0;
const DONE: u32 = u32::MAX / 2;

/// Tarjan's search of the strongly connected components along `links`,
/// from the tasks asked for: each component it pops is complete, with
/// every task its roots reach. Generic over its links, so that `members`
/// calls `Snapshot::blockers` directly for every task of the list.
struct Tarjan<'a, L> {
    snap: &'a Snapshot,
    links: L,
    nodes: Vec<Node>,
    stack: Vec<usize>,
    work: Vec<(usize, usize)>,
    next: u32,
    components: u32,
    /// The tasks of components that are cycles along blockers, when asked.
    cyclic: Option<Vec<usize>>,
}

impl<'a, L: Fn(&'a Snapshot, &'a Task) -> &'a [TaskId]> Tarjan<'a, L> {
    fn new(snap: &'a Snapshot, links: L) -> Self {
        Tarjan {
            snap,
            links,
            nodes: vec![[UNSEEN; 2]; snap.tasks.len()],
            stack: Vec::new(),
            work: Vec::new(),
            next: 1,
            components: 0,
            cyclic: None,
        }
    }

    /// Whether both tasks are in one component, `a` having been searched;
    /// a task a search did not reach is in none.
    fn together(&self, a: usize, b: usize) -> bool {
        let class = |t: usize| self.nodes.get(t)?[NUMBER].checked_sub(DONE);
        class(a) == class(b)
    }

    /// An iterative depth-first search from `root`, unless it was reached
    /// before: a frame is a node and the position of the link to look at
    /// next.
    fn search(&mut self, root: usize) {
        if self.nodes.get(root).map(|n| n[NUMBER]) != Some(UNSEEN) {
            return;
        }
        // A search holds at most every task, once: room for them all is
        // one allocation, not one per doubling.
        self.stack.reserve(self.nodes.len());
        self.enter(root);
        let mut work = std::mem::take(&mut self.work);
        work.reserve(self.nodes.len());
        work.push((root, 0));
        while let Some((node, pos)) = work.pop() {
            let Some(target) = self.link(node, pos) else {
                self.leave(node, work.last().map(|&(p, _)| p));
                continue;
            };
            work.push((node, pos + 1));
            match self.nodes.get(target).map(|n| n[NUMBER]) {
                Some(UNSEEN) => {
                    self.enter(target);
                    work.push((target, 0));
                }
                Some(number) => self.lower(node, number),
                None => {}
            }
        }
        self.work = work;
    }

    fn link(&self, node: usize, pos: usize) -> Option<usize> {
        let task = self.snap.tasks.get(node)?;
        (self.links)(self.snap, task).get(pos).map(|b| b.index())
    }

    fn enter(&mut self, node: usize) {
        if let Some(n) = self.nodes.get_mut(node) {
            *n = [self.next; 2];
        }
        self.next += 1;
        self.stack.push(node);
    }

    fn lower(&mut self, node: usize, to: u32) {
        if let Some(n) = self.nodes.get_mut(node) {
            n[LOW] = n[LOW].min(to);
        }
    }

    /// Finishes `node`: it passes its low-link to its parent, and when it
    /// is the root of a component, that component is popped.
    fn leave(&mut self, node: usize, parent: Option<usize>) {
        let Some(&[number, low]) = self.nodes.get(node) else {
            return;
        };
        if low == number {
            self.pop_component(node);
        }
        if let Some(parent) = parent {
            self.lower(parent, low);
        }
    }

    /// Pops the component rooted at `root`.
    fn pop_component(&mut self, root: usize) {
        let start = self.stack.iter().rposition(|&m| m == root);
        let start = start.unwrap_or(self.stack.len());
        let members = &self.stack[start..];
        if let Some(cyclic) = &mut self.cyclic
            && a_cycle(self.snap, members)
        {
            cyclic.extend_from_slice(members);
        }
        for m in self.stack.drain(start..) {
            if let Some(n) = self.nodes.get_mut(m) {
                n[NUMBER] = DONE + self.components;
            }
        }
        self.components += 1;
    }
}

/// Whether the members of a component are a cycle along blockers: several,
/// or one that is its own blocker.
fn a_cycle(snap: &Snapshot, members: &[usize]) -> bool {
    let &[one] = members else {
        return true;
    };
    let blockers = snap.tasks.get(one).map_or(&[][..], |t| snap.blockers(t));
    blockers.iter().any(|b| b.index() == one)
}

impl Snapshot {
    /// The members of `task`'s shortest dependency cycle in edge order,
    /// starting with `task`, or `None` when it is not part of one.
    pub fn cycle_path(&self, task: TaskId) -> Option<Vec<TaskId>> {
        let on_cycle = self.task(task).filter(|t| t.cycle())?;
        let blockers = self.blockers(on_cycle).iter().copied();
        let mut walk = Walk::new(blockers, Self::blockers);
        let mut path = walk.loop_to(self, task, |_| true)?;
        path.pop();
        Some(path)
    }

    /// The blockers of `task` that lead back to it, in `dep:` order; none,
    /// without a walk, for a task on no cycle.
    pub(crate) fn blockers_back(
        &self,
        task: TaskId,
    ) -> impl Iterator<Item = TaskId> + '_ {
        let on_cycle = self.task(task).filter(|t| t.cycle());
        let blockers = on_cycle.map_or(&[][..], |t| self.blockers(t));
        let back = move |&b: &TaskId| self.path_to(b, task, Self::blockers);
        blockers.iter().copied().filter(move |b| back(b).is_some())
    }

    /// Whether each task is `to` or waits for it, at any depth, by task
    /// index. One walk over the reverse blocker edges.
    pub fn waiting_on(&self, to: TaskId) -> Vec<bool> {
        let mut waiters = vec![Vec::new(); self.tasks.len()];
        let edges = self.tasks.iter().flat_map(|i| {
            self.blockers(i)
                .iter()
                .map(move |b| (b.index(), i.task_id()))
        });
        for (b, waiter) in edges {
            waiters.get_mut(b).into_iter().for_each(|w| w.push(waiter));
        }
        let mut found = vec![false; self.tasks.len()];
        let mut stack = vec![to];
        while let Some(at) = stack.pop() {
            if let Some(seen) = found.get_mut(at.index())
                && !std::mem::replace(seen, true)
            {
                stack.extend(waiters.get(at.index()).into_iter().flatten());
            }
        }
        found
    }

    /// The loops that links of `links` close in this list: one walk, or
    /// several each kept within its class.
    pub(crate) fn loops(&self, links: Links) -> Loops<'_> {
        Loops {
            snap: self,
            links,
            walked: Cell::new(false),
            search: OnceCell::new(),
        }
    }

    /// The shortest path from one task to another along the links `links`
    /// gives, both included, or `None` when there is none.
    pub(crate) fn path_to(
        &self,
        from: TaskId,
        to: TaskId,
        links: Links,
    ) -> Option<Vec<TaskId>> {
        Walk::new([from].into_iter(), links).to(self, to, |_| true)
    }
}

/// A breadth-first walk along one kind of link from its starts, that goes
/// as far as a question needs and on from there for the next: it visits a
/// task once, in time that grows with the tasks it visits, not with the
/// list.
pub(crate) struct Walk {
    links: Links,
    came: Came,
    queue: VecDeque<u32>,
    /// Whether `came` keeps the start each task was first reached from,
    /// not the task before it: a rooted walk answers `reaches` and
    /// `reached_first_from`, and has no path for `loop_to`.
    rooted: bool,
}

impl Walk {
    pub(crate) fn new(
        starts: impl Iterator<Item = TaskId>,
        links: Links,
    ) -> Self {
        let mut walk = Self {
            links,
            came: Came::default(),
            queue: VecDeque::new(),
            rooted: false,
        };
        for start in starts {
            walk.reach(slot(start), NONE);
        }
        walk
    }

    /// Starts again from `starts`, keeping what the walk has allocated.
    pub(crate) fn restart(&mut self, starts: impl Iterator<Item = TaskId>) {
        self.rooted = false;
        self.came.clear();
        self.queue.clear();
        for start in starts {
            self.reach(slot(start), NONE);
        }
    }

    /// Starts again from `starts` as a rooted walk.
    pub(crate) fn restart_rooted(
        &mut self,
        starts: impl Iterator<Item = TaskId>,
    ) {
        self.restart(starts);
        self.rooted = true;
    }

    /// Whether the start a rooted walk first reached `task` from is one of
    /// `starts`.
    pub(crate) fn reached_first_from(
        &self,
        task: TaskId,
        starts: &[TaskId],
    ) -> bool {
        let root = self.root(slot(task));
        starts.iter().any(|&s| slot(s) == root)
    }

    /// The start a rooted walk first reached `at` from.
    fn root(&self, at: u32) -> u32 {
        self.came
            .get(&at)
            .copied()
            .filter(|&r| r != NONE)
            .unwrap_or(at)
    }

    /// The loop a link from `task` to one of the starts closes through
    /// tasks `within` only: `task`, then the tasks around back to it, as
    /// `to` picks; none when no start leads to `task`.
    pub(crate) fn loop_to(
        &mut self,
        snap: &Snapshot,
        task: TaskId,
        within: impl Fn(TaskId) -> bool,
    ) -> Option<Vec<TaskId>> {
        let mut path = self.to(snap, task, within)?;
        path.insert(0, task);
        Some(path)
    }

    /// The shortest path from a start to `to`, both included, through
    /// tasks `within` only; of paths as short, the one from the first
    /// start, then along the first links of each task.
    fn to(
        &mut self,
        snap: &Snapshot,
        to: TaskId,
        within: impl Fn(TaskId) -> bool,
    ) -> Option<Vec<TaskId>> {
        self.reaches(snap, to, within)
            .then(|| path_back(snap, &self.came, slot(to)))
    }

    /// Whether a start leads to `to` through tasks `within` only, walking
    /// on until it does or there is nowhere left to go.
    pub(crate) fn reaches(
        &mut self,
        snap: &Snapshot,
        to: TaskId,
        within: impl Fn(TaskId) -> bool,
    ) -> bool {
        let goal = slot(to);
        let mut found = self.came.contains_key(&goal);
        while !found {
            let Some(at) = self.queue.pop_front() else {
                return false;
            };
            let next = snap
                .tasks
                .get(at as usize)
                .map_or(&[][..], |t| (self.links)(snap, t));
            // one growth for a task with many links, not one per doubling
            self.queue.reserve(next.len());
            let from = if self.rooted { self.root(at) } else { at };
            for &next in next.iter().filter(|&&n| within(n)) {
                let n = slot(next);
                self.reach(n, from);
                found |= n == goal;
            }
        }
        true
    }

    /// Reaches `at` from `from`, unless the walk reached it already.
    fn reach(&mut self, at: u32, from: u32) {
        if let Entry::Vacant(slot) = self.came.entry(at) {
            #[cfg(test)]
            REACHED.with(|n| n.set(n.get() + 1));
            slot.insert(from);
            self.queue.push_back(at);
        }
    }
}

/// Where a start came from.
const NONE: u32 = u32::MAX;

/// A task's place in the snapshot, as the walk keys it.
fn slot(t: TaskId) -> u32 {
    u32::try_from(t.index()).unwrap_or(NONE - 1)
}

/// How a walk reached each task it reached, by place: from which task,
/// `NONE` for a start.
type Came = HashMap<u32, u32, BuildHasherDefault<Spread>>;

/// Hashes a place by one multiplication: places are not chosen by an
/// attacker, and a walk hashes each task it reaches.
#[derive(Default)]
struct Spread(u64);

impl Hasher for Spread {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u32(u32::from(b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0 ^ u64::from(n)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// The loops a link closes in one list along one kind of link. A write
/// that asks once walks the list as it is. A write that asks again searches
/// the classes of the tasks its links reach, once, in `search`, and each
/// walk stays within the class of its task: a loop is in one class, so a
/// link between two classes closes none.
pub(crate) struct Loops<'a> {
    pub(crate) snap: &'a Snapshot,
    links: Links,
    walked: Cell<bool>,
    search: OnceCell<RefCell<Tarjan<'a, Links>>>,
}

impl Loops<'_> {
    /// The shortest loop a link from `task` to one of `pres` closes along
    /// the links of the kind: `task`, then the tasks around back to it. A
    /// task that waits for itself closes one. Of loops as short, the one
    /// through the first of `pres`, then the first links of each task.
    pub(crate) fn through(
        &self,
        task: TaskId,
        pres: impl Iterator<Item = TaskId>,
    ) -> Option<Vec<TaskId>> {
        if !self.walked.replace(true) {
            let mut walk = Walk::new(pres, self.links);
            return walk.loop_to(self.snap, task, |_| true);
        }
        let search = self
            .search
            .get_or_init(|| RefCell::new(Tarjan::new(self.snap, self.links)));
        // A `pre` of another class, or one that does not reach `task`,
        // closes none; the rest is walked within the class of `task`.
        let pres = pres.filter(|&p| {
            let mut search = search.borrow_mut();
            enter(&mut search, p);
            search.together(p.index(), task.index())
        });
        let within =
            |t: TaskId| search.borrow().together(t.index(), task.index());
        Walk::new(pres, self.links).loop_to(self.snap, task, within)
    }
}

/// Searches from `task` unless a search reached it. Its stacks are empty
/// after, and let go, so that a write's searches of both kinds of link do
/// not hold them at once.
fn enter(search: &mut Tarjan<'_, Links>, task: TaskId) {
    #[cfg(test)]
    let before = search.next;
    search.search(task.index());
    (search.stack, search.work) = (Vec::new(), Vec::new());
    #[cfg(test)]
    ENTERED.with(|n| n.set(n.get() + (search.next - before) as usize));
}

/// The path the walk took to `to`, from its start.
fn path_back(snap: &Snapshot, came: &Came, to: u32) -> Vec<TaskId> {
    let back = |t: &u32| came.get(t).copied();
    let mut path: Vec<_> = std::iter::successors(Some(to), back)
        .filter_map(|i| snap.tasks.get(i as usize).map(Task::task_id))
        .collect();
    path.reverse();
    path
}

#[cfg(test)]
thread_local! {
    /// How many tasks the class searches of `Loops` entered, so that a
    /// test can hold a write to the tasks its links reach.
    pub(crate) static ENTERED: Cell<usize> = const { Cell::new(0) };

    /// How many tasks the walks reached, so that a test can hold a write
    /// to a cost that grows with its links, not with its list.
    pub(crate) static REACHED: Cell<usize> = const { Cell::new(0) };
}

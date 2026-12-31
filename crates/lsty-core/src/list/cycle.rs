//! Dependency cycles among open tasks.

#[cfg(test)]
use std::cell::Cell;
use std::{
    cell::{OnceCell, RefCell},
    collections::{HashMap, VecDeque, hash_map::Entry},
    hash::{BuildHasherDefault, Hasher},
};

use super::snapshot::{Snapshot, Task, TaskId, TaskSet};

mod on_loop;

pub(crate) use on_loop::OnLoop;

/// Which links of a task a walk follows: `Snapshot::waits` or
/// `Snapshot::blockers`.
pub(crate) type Links = for<'a> fn(&'a Snapshot, &Task) -> &'a [TaskId];

/// The place of a task on a cycle, and its class: tasks of one class each
/// lead to each other.
pub(super) type Looped = (usize, u32);

/// Marks the tasks that are part of a cycle: a path of one or more blocker
/// edges leads from each back to itself. Linear in tasks and edges but for
/// the sort of those found.
pub(super) fn mark(snap: &mut Snapshot) {
    snap.looped = members(snap);
    for &(at, _) in &snap.looped {
        if let Some(task) = snap.tasks.get_mut(at) {
            task.cycle = true;
        }
    }
}

/// The tasks that are part of a cycle, by place.
pub(super) fn members(snap: &Snapshot) -> Box<[Looped]> {
    let mut search = Tarjan::new(snap, Snapshot::blockers);
    search.cyclic = Some(Vec::new());
    // A task without blockers is a component of its own and on no cycle:
    // it needs no search of its own, and one that reaches it finishes it.
    for (root, task) in snap.tasks.iter().enumerate() {
        if task.links.blockers > 0 {
            // The searches hold at most every task, once: room for them all
            // is one allocation, not one per doubling.
            search.stack.reserve(snap.tasks.len());
            search.work.reserve(snap.tasks.len());
            search.search(root);
        }
    }
    classes(&search.nodes, search.cyclic.unwrap_or_default())
}

/// Each task of `cyclic` with its class, in the order of the list.
#[cold]
fn classes(nodes: &[Node], cyclic: Vec<usize>) -> Box<[Looped]> {
    let class = |m: usize| nodes.get(m).map_or(UNSEEN, |n| n[NUMBER]);
    let mut looped: Box<[Looped]> =
        cyclic.into_iter().map(|m| (m, class(m))).collect();
    looped.sort_unstable();
    looped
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
        self.enter(root);
        let mut work = std::mem::take(&mut self.work);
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
        let class = |t: TaskId| {
            let at = self.looped.binary_search_by_key(&t.index(), |l| l.0);
            Some(self.looped.get(at.ok()?)?.1)
        };
        let own = class(task);
        let on_cycle = own.and_then(|_| self.task(task));
        let blockers = on_cycle.map_or(&[][..], |t| self.blockers(t));
        blockers.iter().copied().filter(move |&b| class(b) == own)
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

    /// What opening closed tasks of this list would close.
    pub(crate) const fn opening(&self) -> Opening<'_> {
        Opening {
            snap: self,
            marks: Vec::new(),
            later: Vec::new(),
        }
    }

    /// The loops that links of `links` close in this list: one walk, or
    /// several each kept within its class.
    pub(crate) fn loops(&self, links: Links) -> Loops<'_> {
        Loops {
            snap: self,
            links,
            first: OnceCell::new(),
            search: OnceCell::new(),
            closed: OnceCell::new(),
        }
    }
}

/// The links at both ends of a closed task on the loop of open tasks it
/// would be on once open.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Back {
    /// The prerequisite the task leaves by.
    pub(crate) first: TaskId,
    /// The task of the loop that waits for the task.
    pub(crate) last: TaskId,
}

/// What a closed task would be once it alone is open.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Alone {
    /// On no loop of open tasks.
    Free,
    /// On a loop of open tasks.
    Loop(Back),
    /// Not known: an open task an earlier walk reached waits for it.
    Unproven,
}

/// An open task a walk reached.
const SEEN: u8 = 1;
/// A closed task asked about: alone, or with the others of its call.
const ASKED: u8 = 2;
/// A closed task an open one that a walk reached waits for.
const MET: u8 = 4;

/// What opening closed tasks of a list would close. The walks of one value
/// share their marks: they visit a task once, however many tasks are asked
/// about. Nothing is allocated before the first walk.
pub(crate) struct Opening<'a> {
    pub(crate) snap: &'a Snapshot,
    /// The marks of each task by its index, empty until one is made.
    marks: Vec<u8>,
    /// The places of the open tasks to walk from yet.
    later: Vec<u32>,
}

impl Opening<'_> {
    fn mark(&self, task: TaskId) -> u8 {
        self.marks.get(task.index()).copied().unwrap_or(0)
    }

    fn mark_mut(&mut self, task: TaskId) -> Option<&mut u8> {
        if self.marks.is_empty() {
            self.marks = vec![0; self.snap.tasks.len()];
        }
        self.marks.get_mut(task.index())
    }

    /// Whether `task` is open and no walk reached it.
    fn unseen(&self, task: TaskId) -> bool {
        self.mark(task) & SEEN == 0
            && self.snap.task(task).is_some_and(Task::is_open)
    }

    /// What the closed `task` would be once it alone is open.
    pub(crate) fn alone(&mut self, task: &Task) -> Alone {
        let (me, waits) = (task.task_id(), self.snap.waits(task));
        if waits.is_empty() {
            return Alone::Free;
        }
        if waits.contains(&me) {
            return Alone::Loop(Back {
                first: me,
                last: me,
            });
        }
        if waits.iter().any(|&w| self.unseen(w)) {
            if let Some(mark) = self.mark_mut(me) {
                *mark |= ASKED;
            }
            let back = self.walk(waits);
            if let Some(mark) = self.mark_mut(me) {
                *mark &= !ASKED;
            }
            if let Some(back) = back {
                return Alone::Loop(back);
            }
        }
        if self.mark(me) & MET == 0 {
            Alone::Free
        } else {
            Alone::Unproven
        }
    }

    /// Whether the closed tasks `closed` are proven to be on no loop once
    /// all of them are open: no open task they reach waits for one of them,
    /// and the links between them all point the same way in the list, which
    /// those of no loop do.
    pub(crate) fn together<'t>(
        &mut self,
        closed: impl Iterator<Item = &'t Task> + Clone,
    ) -> bool {
        let snap = self.snap;
        if !snap.has_links() {
            return true;
        }
        let mut waiting = closed.filter(|task| !snap.waits(task).is_empty());
        if !waiting.clone().all(|task| self.ask(task.task_id())) {
            return false;
        }
        let mut ways = Ways::default();
        waiting.all(|task| {
            let waits = snap.waits(task);
            ways.unseen = false;
            for &to in waits {
                self.look(task.task_id(), to, &mut ways);
            }
            let Ways { up, down, unseen } = ways;
            !(up && down || unseen && self.walk(waits).is_some())
        })
    }

    /// Asks about the closed `task` with others: whether no open task a walk
    /// reached waits for it.
    fn ask(&mut self, task: TaskId) -> bool {
        self.mark_mut(task).is_some_and(|mark| {
            *mark |= ASKED;
            *mark & MET == 0
        })
    }

    /// Adds the link of the closed task `from` to `to` to `ways`.
    fn look(&self, from: TaskId, to: TaskId, ways: &mut Ways) {
        if self.mark(to) & ASKED == 0 {
            ways.unseen |= self.unseen(to);
        } else {
            ways.up |= to.index() <= from.index();
            ways.down |= to.index() >= from.index();
        }
    }

    /// The first of `starts` that leads to an open task waiting for a task
    /// asked about, and that open task.
    fn walk(&mut self, starts: &[TaskId]) -> Option<Back> {
        starts.iter().find_map(|&first| {
            let last = self.waiter(first)?;
            Some(Back { first, last })
        })
    }

    /// Walks the open tasks from `first` on that no walk reached, all of
    /// them, as another task asked about may rely on the marks: the first
    /// that waits for a task asked about.
    fn waiter(&mut self, first: TaskId) -> Option<TaskId> {
        if !self.unseen(first) {
            return None;
        }
        *self.mark_mut(first)? |= SEEN;
        let (snap, marks) = (self.snap, self.marks.as_mut_slice());
        let (mut found, mut next) = (None, snap.task(first));
        while let Some(at) = next {
            let closed = at.links.waits != at.links.blockers;
            if closed && meets(snap, marks, at) {
                found.get_or_insert_with(|| at.task_id());
            }
            next = only(snap, marks, at)
                .or_else(|| branch(snap, marks, at, &mut self.later));
        }
        found
    }
}

/// Marks the closed tasks that the open task `at` waits for as met, and
/// whether one of them is asked about.
#[inline(never)]
fn meets(snap: &Snapshot, marks: &mut [u8], at: &Task) -> bool {
    let mut asked = false;
    for to in snap.waits(at).iter().skip(snap.blockers(at).len()) {
        if let Some(mark) = marks.get_mut(to.index()) {
            asked |= *mark & ASKED != 0;
            *mark |= MET;
        }
    }
    asked
}

/// The open task to walk to from `at`, when it is the only one `at` waits
/// for and no walk reached it: the lane of a chain, which a long walk is.
#[inline]
fn only<'a>(
    snap: &'a Snapshot,
    marks: &mut [u8],
    at: &Task,
) -> Option<&'a Task> {
    if at.links.blockers != 1 {
        return None;
    }
    let to = snap.first_wait(at)?;
    let mark = marks.get_mut(to.index()).filter(|m| **m & SEEN == 0)?;
    *mark |= SEEN;
    snap.task(to)
}

/// The open task to walk to from `at`: the first of those it waits for that
/// no walk reached, the others left for `later`, else one left.
#[inline]
fn branch<'a>(
    snap: &'a Snapshot,
    marks: &mut [u8],
    at: &Task,
    later: &mut Vec<u32>,
) -> Option<&'a Task> {
    let mut next = None;
    for &to in snap.blockers(at) {
        let mark = marks.get_mut(to.index())?;
        if *mark & SEEN != 0 {
            continue;
        }
        *mark |= SEEN;
        if next.is_none() {
            next = Some(slot(to));
        } else {
            later.push(slot(to));
        }
    }
    snap.tasks.get(next.or_else(|| later.pop())? as usize)
}

/// Which way the links between the tasks of a call point in the list, and
/// whether one of them waits for an open task no walk reached.
#[derive(Clone, Copy, Default)]
struct Ways {
    up: bool,
    down: bool,
    unseen: bool,
}

/// A breadth-first walk along one kind of link from its starts, that goes
/// as far as a question needs and on from there for the next: it visits a
/// task once, in time that grows with the tasks it visits, not with the
/// list.
pub(crate) struct Walk {
    links: Links,
    came: Came,
    queue: VecDeque<u32>,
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
        };
        for start in starts {
            walk.reach(slot(start), NONE);
        }
        walk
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
        let goal = slot(to);
        let mut found = self.came.contains_key(&goal);
        while !found {
            let at = self.queue.pop_front()?;
            let next = snap
                .tasks
                .get(at as usize)
                .map_or(&[][..], |t| (self.links)(snap, t));
            // one growth for a task with many links, not one per doubling
            self.queue.reserve(next.len());
            for &next in next.iter().filter(|&&n| within(n)) {
                let n = slot(next);
                self.reach(n, at);
                found |= n == goal;
            }
        }
        Some(path_back(snap, &self.came, goal, 1))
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
    snap: &'a Snapshot,
    links: Links,
    /// The first task it was asked about, answered by a walk.
    first: OnceCell<TaskId>,
    search: OnceCell<RefCell<Tarjan<'a, Links>>>,
    /// Whether a closed task waits for others.
    closed: OnceCell<bool>,
}

impl<'a> Loops<'a> {
    /// The shortest loop a link from `task` to one of `pres` closes along
    /// the links of the kind: `task`, then the tasks around back to it. A
    /// task that waits for itself closes one. Of loops as short, the one
    /// through the first of `pres`, then the first links of each task.
    pub(crate) fn through(
        &self,
        task: TaskId,
        pres: impl Iterator<Item = TaskId>,
    ) -> Option<Vec<TaskId>> {
        if self.is_first(task) {
            let mut walk = Walk::new(pres, self.links);
            return walk.loop_to(self.snap, task, |_| true);
        }
        // A `pre` of another class, or one that does not reach `task`,
        // closes none; the rest is walked within the class of `task`.
        let within = |t: TaskId| self.together()(t, task);
        let pres = pres.filter(|&p| self.leads(p)).filter(|&p| {
            self.search(std::iter::once(p));
            within(p)
        });
        Walk::new(pres, self.links).loop_to(self.snap, task, within)
    }

    /// Whether `task` waits for others. One that waits for none leads
    /// nowhere: a search for it would hold room for the whole list.
    fn leads(&self, task: TaskId) -> bool {
        self.snap.task(task).is_some_and(|t| t.links.waits > 0)
    }

    /// Whether `task` is the first one asked about, while no class is
    /// searched.
    fn is_first(&self, task: TaskId) -> bool {
        self.search.get().is_none() && *self.first.get_or_init(|| task) == task
    }

    /// The first task it was asked about.
    pub(crate) fn first(&self) -> Option<TaskId> {
        self.first.get().copied()
    }

    /// Whether `task` is on a loop, for less than its path: the list knows
    /// the open tasks on a loop of open tasks, so it is searched only where a
    /// closed task waits for others.
    pub(crate) fn any(&self, task: &Task) -> bool {
        let at = task.task_id();
        let first = self.is_first(at);
        let waits = |t: &Task| t.links.waits > 0 && !t.is_open();
        let closed = || self.snap.tasks.iter().any(waits);
        if task.cycle() || !*self.closed.get_or_init(closed) {
            return task.cycle();
        }
        if first {
            return self.snap.leads_to(task, at);
        }
        let waits = (self.links)(self.snap, task).iter().copied();
        let waits = waits.filter(|&p| self.leads(p));
        self.search(waits.clone());
        let (mut waits, together) = (waits, self.together());
        waits.any(|to| together(to, at))
    }

    /// Searches the classes of all that `these` lead to, unless a search
    /// reached them. Its stacks are empty after, and let go, so that a
    /// write's searches of both kinds of link do not hold them at once.
    pub(crate) fn search(&self, these: impl Iterator<Item = TaskId>) {
        let mut these = these.peekable();
        // the classes hold room for every task
        if these.peek().is_none() {
            return;
        }
        let mut search = self.classes().borrow_mut();
        #[cfg(test)]
        let before = search.next;
        these.for_each(|task| search.search(task.index()));
        (search.stack, search.work) = (Vec::new(), Vec::new());
        #[cfg(test)]
        ENTERED.with(|n| n.set(n.get() + (search.next - before) as usize));
    }

    /// The tasks a class search reached: with each, all it leads to.
    pub(crate) fn reached(&self) -> TaskSet {
        let search = self.search.get().map(RefCell::borrow);
        search.map_or_default(|s| {
            TaskSet::which(&s.nodes, |node| node[NUMBER] != UNSEEN)
        })
    }

    /// Whether some loop holds both of two tasks, by the classes searched.
    pub(crate) fn together(&self) -> impl Fn(TaskId, TaskId) -> bool + '_ {
        let search = self.search.get().map(RefCell::borrow);
        move |a, b| {
            let search = search.as_ref();
            search.is_some_and(|s| s.together(a.index(), b.index()))
        }
    }

    /// The shortest way round from `task` back to it over a link that
    /// `stood`, asked for the task it starts from, does not take: `task` was
    /// an end of one that closes a loop. Where the way meets itself first it
    /// is a loop: all of it, or a part, which then holds the link, as the way
    /// without the part would be shorter.
    pub(crate) fn over<F: Fn(TaskId) -> bool>(
        &self,
        task: TaskId,
        stood: impl Fn(TaskId) -> F,
    ) -> Option<Vec<TaskId>> {
        self.search(std::iter::once(task));
        let together = self.together();
        // each task twice: before such a link, and, one up, after it
        let key = |t: TaskId| slot(t) * 2;
        let (start, goal) = (key(task), key(task) + 1);
        let mut walk = Walk::new([].into_iter(), self.links);
        walk.reach(start, NONE);
        while !walk.came.contains_key(&goal) {
            let at = walk.queue.pop_front()?;
            let from = self.snap.tasks.get(at as usize / 2)?;
            let stood = stood(from.task_id());
            let within = |t: &&TaskId| together(**t, task);
            for &to in (self.links)(self.snap, from).iter().filter(within) {
                let after = at % 2 == 1 || !stood(to);
                walk.reach(key(to) + u32::from(after), at);
            }
        }
        let way = path_back(self.snap, &walk.came, goal, 2);
        let mut met = HashMap::new();
        let twice = |(at, &t): (usize, &TaskId)| {
            met.insert(t, at).map(|first| first..=at)
        };
        let round = way.iter().enumerate().find_map(twice)?;
        way.get(round).map(<[_]>::to_vec)
    }

    fn classes(&self) -> &RefCell<Tarjan<'a, Links>> {
        self.search
            .get_or_init(|| RefCell::new(Tarjan::new(self.snap, self.links)))
    }
}

/// The path the walk took to `to`, from its start, where the walk has
/// `per` places for each task.
fn path_back(snap: &Snapshot, came: &Came, to: u32, per: u32) -> Vec<TaskId> {
    let back = |t: &u32| came.get(t).copied();
    let mut path: Vec<_> = std::iter::successors(Some(to), back)
        .filter_map(|i| snap.tasks.get((i / per) as usize))
        .map(Task::task_id)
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

    /// How many links the walks of an `OnLoop` went over.
    pub(crate) static CROSSED: Cell<usize> = const { Cell::new(0) };
}

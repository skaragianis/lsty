//! Dependency cycles among open tasks.

use std::collections::VecDeque;

use super::snapshot::{Snapshot, Task, TaskId};

const UNSEEN: usize = usize::MAX;

/// Which links of a task a walk follows: `Task::waits` or `Task::blockers`.
pub(crate) type Links = fn(&Task) -> &[TaskId];

/// Whether each task is part of a cycle: a path of one or more blocker
/// edges leads from it back to itself. Linear in tasks and edges.
pub(super) fn members(tasks: &[Task]) -> Vec<bool> {
    let n = tasks.len();
    let mut walk = Tarjan {
        tasks,
        number: vec![UNSEEN; n],
        low: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        next: 0,
        cyclic: vec![false; n],
    };
    for root in 0..n {
        if walk.number.get(root) == Some(&UNSEEN) {
            walk.search(root);
        }
    }
    walk.cyclic
}

struct Tarjan<'a> {
    tasks: &'a [Task],
    number: Vec<usize>,
    low: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    next: usize,
    cyclic: Vec<bool>,
}

impl Tarjan<'_> {
    /// An iterative depth-first search from `root`: a frame is a node and
    /// the position of the blocker to look at next.
    fn search(&mut self, root: usize) {
        self.enter(root);
        let mut work = vec![(root, 0)];
        while let Some((node, pos)) = work.pop() {
            let Some(target) = self.blocker(node, pos) else {
                self.leave(node, work.last().map(|&(parent, _)| parent));
                continue;
            };
            work.push((node, pos + 1));
            if self.number.get(target) == Some(&UNSEEN) {
                self.enter(target);
                work.push((target, 0));
            } else if self.on_stack.get(target) == Some(&true) {
                self.lower(node, self.number.get(target).copied());
            }
        }
    }

    fn blocker(&self, node: usize, pos: usize) -> Option<usize> {
        let task = self.tasks.get(node)?;
        task.blockers.get(pos).map(|b| b.index())
    }

    fn enter(&mut self, node: usize) {
        if let Some(n) = self.number.get_mut(node) {
            *n = self.next;
        }
        if let Some(l) = self.low.get_mut(node) {
            *l = self.next;
        }
        if let Some(s) = self.on_stack.get_mut(node) {
            *s = true;
        }
        self.next += 1;
        self.stack.push(node);
    }

    fn lower(&mut self, node: usize, to: Option<usize>) {
        if let (Some(low), Some(to)) = (self.low.get_mut(node), to) {
            *low = (*low).min(to);
        }
    }

    /// Finishes `node`: it passes its low-link to its parent, and when it
    /// is the root of a component, that component is popped.
    fn leave(&mut self, node: usize, parent: Option<usize>) {
        let low = self.low.get(node).copied();
        if low == self.number.get(node).copied() {
            self.pop_component(node);
        }
        if let Some(parent) = parent {
            self.lower(parent, low);
        }
    }

    /// Pops the component rooted at `root`; it is a cycle when it has
    /// several members or its root depends on itself.
    fn pop_component(&mut self, root: usize) {
        let start = self.stack.iter().rposition(|&m| m == root);
        let start = start.unwrap_or(self.stack.len());
        let cyclic =
            self.stack.len() - start > 1 || self.depends_on_itself(root);
        for m in self.stack.drain(start..) {
            if let Some(s) = self.on_stack.get_mut(m) {
                *s = false;
            }
            if let (true, Some(c)) = (cyclic, self.cyclic.get_mut(m)) {
                *c = true;
            }
        }
    }

    fn depends_on_itself(&self, node: usize) -> bool {
        self.tasks
            .get(node)
            .is_some_and(|i| i.blockers.iter().any(|b| b.index() == node))
    }
}

impl Snapshot {
    /// The members of `task`'s shortest dependency cycle in edge order,
    /// starting with `task`, or `None` when it is not part of one.
    pub fn cycle_path(&self, task: TaskId) -> Option<Vec<TaskId>> {
        let on_cycle = self.task(task).filter(|t| t.cycle())?;
        let blockers = on_cycle.blockers().iter().copied();
        let mut path = self.loop_through(task, blockers, Task::blockers)?;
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
        let blockers = on_cycle.map_or(&[][..], Task::blockers);
        let back = move |&b: &TaskId| self.path_to(b, task, Task::blockers);
        blockers.iter().copied().filter(move |b| back(b).is_some())
    }

    /// Whether each task is `to` or waits for it, at any depth, by task
    /// index. One walk over the reverse blocker edges.
    pub fn waiting_on(&self, to: TaskId) -> Vec<bool> {
        let mut waiters = vec![Vec::new(); self.tasks.len()];
        let edges = self.tasks.iter().flat_map(|i| {
            i.blockers().iter().map(move |b| (b.index(), i.task_id()))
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

    /// The shortest loop a link from `task` to one of `pres` closes along
    /// `links`: `task`, then the tasks around back to it. A task that
    /// waits for itself closes one. Of loops as short, the one through the
    /// first of `pres`, then the first links of each task.
    pub(crate) fn loop_through(
        &self,
        task: TaskId,
        pres: impl Iterator<Item = TaskId>,
        links: Links,
    ) -> Option<Vec<TaskId>> {
        let mut path = self.shortest(pres, task, links)?;
        path.insert(0, task);
        Some(path)
    }

    /// The shortest path from one task to another along the links `links`
    /// gives, both included, or `None` when there is none.
    pub(crate) fn path_to(
        &self,
        from: TaskId,
        to: TaskId,
        links: Links,
    ) -> Option<Vec<TaskId>> {
        self.shortest([from].into_iter(), to, links)
    }

    /// The shortest path from any of `starts` to `to` along `links`, both
    /// ends included: a breadth-first walk that visits a task once.
    fn shortest(
        &self,
        starts: impl Iterator<Item = TaskId>,
        to: TaskId,
        links: Links,
    ) -> Option<Vec<TaskId>> {
        let mut came = vec![None; self.tasks.len()];
        let mut queue = VecDeque::new();
        for start in starts {
            reach((&mut came, &mut queue), start, None);
        }
        while let Some(at) = queue.pop_front() {
            if at == to {
                return Some(path_back(&came, to));
            }
            for &next in self.task(at).map_or(&[][..], links) {
                reach((&mut came, &mut queue), next, Some(at));
            }
        }
        None
    }
}

/// How the walk reached each task, by index: from which task, none for a
/// start; `None` while unreached.
type Came = Vec<Option<Option<TaskId>>>;

/// Reaches `at` from `from`, unless the walk reached it already.
fn reach(
    (came, queue): (&mut Came, &mut VecDeque<TaskId>),
    at: TaskId,
    from: Option<TaskId>,
) {
    if let Some(slot @ None) = came.get_mut(at.index()) {
        *slot = Some(from);
        queue.push_back(at);
    }
}

/// The path the walk took to `to`, from its start.
fn path_back(came: &Came, to: TaskId) -> Vec<TaskId> {
    let back = |t: &TaskId| came.get(t.index()).copied().flatten().flatten();
    let mut path: Vec<_> = std::iter::successors(Some(to), back).collect();
    path.reverse();
    path
}

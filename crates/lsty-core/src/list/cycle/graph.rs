//! Places with links, and the loops the links are on.

use std::collections::VecDeque;

use super::{Came, NONE, Tarjan};
use crate::list::{Snapshot, Task, TaskId};

/// Places, each with the places its links lead to.
pub(crate) trait Graph {
    /// Where the link of `node` at `pos` leads; `None` past its last.
    fn link(&self, node: usize, pos: usize) -> Option<usize>;
}

/// The tasks of a list, by index, with their links of one kind.
pub(super) struct Along<'a, L> {
    pub(super) snap: &'a Snapshot,
    pub(super) links: L,
}

impl<'a, L: Fn(&'a Snapshot, &'a Task) -> &'a [TaskId]> Graph
    for Along<'a, L>
{
    fn link(&self, node: usize, pos: usize) -> Option<usize> {
        let task = self.snap.tasks.get(node)?;
        (self.links)(self.snap, task).get(pos).map(|b| b.index())
    }
}

/// Whether the members of a component are a cycle: several, or one with a
/// link to itself.
pub(super) fn a_cycle(graph: &impl Graph, members: &[usize]) -> bool {
    let &[one] = members else {
        return true;
    };
    let mut links = (0..).map_while(|pos| graph.link(one, pos));
    links.any(|to| to == one)
}

/// The loops of a graph, as far as the places asked for reach.
pub(crate) struct Rounds<G> {
    search: Tarjan<G>,
    /// The walk from the place the last loop asked for starts at.
    came: (usize, Came),
    queue: VecDeque<usize>,
    /// The last loop asked for.
    path: Vec<usize>,
}

impl<G: Graph> Rounds<G> {
    /// Of `graph`, which has `len` places, from each of `roots`.
    pub(crate) fn new(
        graph: G,
        len: usize,
        roots: impl IntoIterator<Item = usize>,
    ) -> Self {
        let mut search = Tarjan::new(graph, len);
        roots.into_iter().for_each(|root| search.search(root));
        Self {
            search,
            came: (usize::MAX, Came::default()),
            queue: VecDeque::new(),
            path: Vec::new(),
        }
    }

    /// Whether the link between two places is on a loop that was reached.
    pub(crate) fn has(&self, (from, to): (usize, usize)) -> bool {
        self.search.reached(from, to)
    }

    /// The shortest loop that the link `from` one place `to` another, which
    /// is on one, is on: from the first round to it again. One walk finds
    /// those of all links to one place, asked for one after the other.
    pub(crate) fn round(&mut self, (from, to): (usize, usize)) -> &[usize] {
        if self.came.0 != to {
            self.walk(to);
        }
        let back = |at: &usize| {
            let from = self.came.1.get(&u32::try_from(*at).ok()?);
            from.filter(|&&f| f != NONE).map(|&f| f as usize)
        };
        self.path.clear();
        self.path.extend(std::iter::successors(Some(from), back));
        self.path.push(from);
        self.path.reverse();
        &self.path
    }

    /// Notes how a walk from `start` through its component first came to
    /// each place.
    fn walk(&mut self, start: usize) {
        let key = |at: usize| u32::try_from(at).unwrap_or(NONE - 1);
        let mut came = std::mem::take(&mut self.came.1);
        came.clear();
        came.insert(key(start), NONE);
        let (search, queue) = (&self.search, &mut self.queue);
        let mut is_new = |next, at| {
            let (n, at) = (came.len(), key(at));
            came.entry(key(next)).or_insert(at);
            came.len() > n
        };
        queue.push_back(start);
        while let Some(at) = queue.pop_front() {
            let next = (0..).map_while(|pos| search.graph.link(at, pos));
            let next = next.filter(|&n| search.reached(n, start));
            queue.extend(next.filter(|&n| is_new(n, at)));
        }
        self.came = (start, came);
    }
}

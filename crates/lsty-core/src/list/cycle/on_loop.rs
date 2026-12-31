//! Which tasks of a list are on a loop, for a write that asks about many.

use std::cell::{Cell, RefCell};

use super::Loops;
#[cfg(test)]
use super::{CROSSED, REACHED};
use crate::list::{Snapshot, Task, TaskId, TaskSet};

/// Which tasks of one list are on a loop, through tasks open or done, asked
/// for one task after another.
pub(crate) struct OnLoop<'a> {
    loops: Loops<'a>,
    met: RefCell<Met>,
    /// What the walks cost, in tasks reached: a link to a task met before
    /// costs a third of one.
    walked: Cell<usize>,
    /// What they may cost before the classes are searched.
    dear: usize,
}

impl<'a> OnLoop<'a> {
    /// A search of the classes costs under a hundredth of a write whose
    /// walks cost 160 tasks reached for each task and 64 for each link.
    pub(crate) fn new(snap: &'a Snapshot) -> Self {
        Self::within(snap, snap.tasks.len() * 160 + snap.links.len() * 64)
    }

    /// As [`OnLoop::new`], with walks that may cost `dear`.
    pub(crate) fn within(snap: &'a Snapshot, dear: usize) -> Self {
        let loops = snap.loops(Snapshot::waits);
        let (met, walked) = (RefCell::default(), Cell::new(0));
        Self {
            loops,
            met,
            walked,
            dear,
        }
    }

    /// Whether `task` is on a loop.
    #[inline]
    pub(crate) fn has(&self, task: &Task) -> bool {
        task.cycle() || self.asked(task)
    }

    /// Whether `task`, which the list does not know to be on a loop, is on
    /// one.
    fn asked(&self, task: &Task) -> bool {
        let snap = self.loops.snap;
        let at = task.task_id();
        let mut met = self.met.borrow_mut();
        let Met { on, class, leads } = &mut *met;
        if on.contains(at) {
            return true;
        }
        let waits = snap.waits(task);
        if leads.contains(at) && waits.iter().any(|&to| class.contains(to)) {
            on.mark(at);
            class.mark(at);
            return true;
        }
        if self.walked.get() >= self.dear {
            return self.loops.any(task);
        }
        let mut seen = TaskSet::default();
        let (reached, again, last) = closer(snap, &mut seen, at);
        let cost = reached.len() + again / 3;
        self.walked.set(self.walked.get() + cost);
        #[cfg(test)]
        {
            REACHED.with(|n| n.set(n.get() + reached.len() - 1));
            CROSSED.with(|n| n.set(n.get() + reached.len() - 1 + again));
        }
        let Some(last) = last else {
            return false;
        };
        // the tasks the walk came by, from the one that closed the loop
        // back to `task`, are on that loop
        let came = || {
            let from = |&at: &u32| {
                reached.get(at as usize).map(|r| r.1).filter(|_| at > 0)
            };
            std::iter::successors(Some(last), from)
                .filter_map(|at| reached.get(at as usize).map(|r| r.0))
        };
        // up to the first that an earlier walk found there, they are new:
        // they join its class when it is of the one kept, and are the one
        // kept with it when not
        let known = came().find(|&t| on.contains(t));
        if !known.is_some_and(|t| class.contains(t)) {
            class.clear();
        }
        on.fit(snap.tasks.len());
        class.fit(snap.tasks.len());
        let new = came().take_while(|&t| on.mark(t));
        for t in new.chain(known).chain([at]) {
            class.mark(t);
        }
        on.mark(at);
        *leads = seen;
        true
    }
}

/// What the walks of an [`OnLoop`] found.
#[derive(Default)]
struct Met {
    /// Tasks on a loop.
    on: TaskSet,
    /// Some of them that all lead to each other.
    class: TaskSet,
    /// Tasks those lead to: one that waits for one of them is on a loop
    /// with them.
    leads: TaskSet,
}

/// The tasks a walk reached, each with the place among them of the task it
/// was reached from.
type Reached = Vec<(TaskId, u32)>;

/// The tasks a walk from `back` reached, which are in `seen`, how many links
/// it went over to one it had met, and the place among them of the first that
/// waits for `back`, if any.
#[inline(never)]
fn closer(
    snap: &Snapshot,
    seen: &mut TaskSet,
    back: TaskId,
) -> (Reached, usize, Option<u32>) {
    seen.fit(snap.tasks.len());
    seen.mark(back);
    let mut queue = vec![(back, 0)];
    let (mut at, mut again) = (0, 0);
    while let Some(from) =
        queue.get(at as usize).and_then(|&(t, _)| snap.task(t))
    {
        let mut found = false;
        for &to in snap.waits(from) {
            // `back` is marked: only a task met again can be it
            if seen.mark(to) {
                queue.push((to, at));
            } else {
                found |= to.index() == back.index();
                again += 1;
            }
        }
        if found {
            return (queue, again, Some(at));
        }
        at += 1;
    }
    (queue, again, None)
}

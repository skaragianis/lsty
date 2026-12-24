//! The rank of a ready task: its own, or a better one lent by an open
//! task of the todo file that waits on it.

use std::ops::Range;

use super::snapshot::{Snapshot, Task, TaskId};
use crate::{
    errs::Source,
    todotxt::{Line, Priority},
};

/// Where a task stands in the priority order, as one number: its letter,
/// none after every letter, then its place in the todo file.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rank(u64);

impl Rank {
    /// After every task.
    const LAST: Self = Self(u64::MAX);

    fn new(letter: Option<Priority>, at: usize) -> Self {
        let letter = letter.map_or(u8::MAX, Priority::letter);
        Self(u64::from(letter) << 32 | at as u64)
    }
}

/// Which of the tasks it reaches a waiting task may hand over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lender {
    /// The filter matches it: what it waits on is part of the wanted
    /// work, so only the negated terms of the filter are asked of that.
    Wanted,
    /// The filter does not match it: it lends its rank only to a task
    /// the filter matches.
    Other,
}

/// Whether a task that is not blocked may be handed over by a lender.
type Ready<'a> = &'a dyn Fn(&Task, Lender) -> bool;

/// The tasks of the todo file that the filter matches and that wait on a
/// blocker, noted while the list is gone over.
#[derive(Debug)]
pub(crate) struct Wanted {
    /// Whether the filter has a term that is not negated. Without one
    /// it asks the same of every task, so every lender hands over the
    /// same tasks and none is noted.
    narrows: bool,
    bits: Vec<u64>,
}

impl Wanted {
    /// None yet, for a filter that `narrows` or does not.
    pub(crate) const fn new(narrows: bool) -> Self {
        Self {
            narrows,
            bits: Vec::new(),
        }
    }

    /// Notes `task`, of the todo file of `snap`, when it is blocked.
    pub(crate) fn note(&mut self, snap: &Snapshot, task: &Task) {
        if !self.narrows || !task.blocked() {
            return;
        }
        if self.bits.is_empty() {
            let tasks = snap.in_source(Source::Todo).len();
            self.bits.resize(tasks / 64 + 1, 0);
        }
        let at = task.key.index();
        if let Some(word) = self.bits.get_mut(at / 64) {
            *word |= 1 << (at % 64);
        }
    }

    fn has(&self, task: &Task) -> bool {
        let at = task.key.index();
        self.bits
            .get(at / 64)
            .is_some_and(|w| w & (1 << (at % 64)) != 0)
    }

    /// The places in the todo file of the tasks noted, in file order.
    fn places(&self) -> impl Iterator<Item = usize> + '_ {
        self.bits.iter().enumerate().flat_map(|(at, &word)| {
            std::iter::successors(Some(word), |w| Some(w & w.wrapping_sub(1)))
                .take_while(|&w| w != 0)
                .map(move |w| at * 64 + w.trailing_zeros() as usize)
        })
    }

    fn lender(&self, task: &Task) -> Lender {
        if self.has(task) {
            Lender::Wanted
        } else {
            Lender::Other
        }
    }
}

/// A ready task that ranks by an open task waiting on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lent {
    /// The ready task.
    pub task: TaskId,
    /// The task that waits on it and gives it its rank.
    pub lender: TaskId,
}

/// The lenders of one choice and what each may be handed.
struct Lenders<'a> {
    snap: &'a Snapshot,
    /// The tasks of the todo file.
    tasks: &'a [Task],
    wanted: &'a Wanted,
    ready: Ready<'a>,
}

impl Snapshot {
    fn letter(&self, task: &Task) -> Option<Priority> {
        self.todo.line(task.nr).and_then(Line::priority)
    }

    /// The ready task that ranks before `best` by what waits on it, when
    /// one does. `best` is the first of the ready tasks the filter
    /// matches by their own priority; `wanted` are the waiting tasks the
    /// filter matches; `ready` says whether a task that is not blocked
    /// may be handed to a lender. A ready task ranks by the best of its
    /// own rank and those of the open tasks of the todo file that reach
    /// it through their blockers; ties go to file order.
    ///
    /// The lenders are walked in rank order, and a task one walk has seen
    /// is never walked again for a lender of that kind: every walk before
    /// the one that finds a task found none, so nothing it saw is ready.
    pub(crate) fn lent(
        &self,
        best: Option<&Task>,
        wanted: &Wanted,
        ready: Ready<'_>,
    ) -> Option<Lent> {
        if self.links.is_empty() {
            return None;
        }
        if best.is_none() && wanted.bits.is_empty() {
            return None;
        }
        let cut = best.map_or(Rank::LAST, |best| {
            Rank::new(self.letter(best), best.key.index())
        });
        Lenders {
            snap: self,
            tasks: self.in_source(Source::Todo),
            wanted,
            ready,
        }
        .lent(cut)
    }

    /// Whether a task of `wanted` waits on `task` through its blockers:
    /// `task`, though the filter may not match it, is part of the wanted
    /// work. No task waits on most: the links say so at once.
    pub(crate) fn wanted_by(&self, task: &Task, wanted: &Wanted) -> bool {
        if !self.links.contains(&task.key) {
            return false;
        }
        let tasks = self.in_source(Source::Todo);
        let lenders = Lenders {
            snap: self,
            tasks,
            wanted,
            ready: &|_, _| false,
        };
        // What the walks see is asked, not what they may hand over, so any
        // kind of lender does: this one's seen bits come first.
        let mut work = Vec::new();
        let at = task.key.index();
        wanted.places().filter_map(|at| tasks.get(at)).any(|src| {
            lenders.walk(src, Lender::Other, &mut work);
            work.get(at / 64).is_some_and(|w| w & (1 << (at % 64)) != 0)
        })
    }
}

impl<'a> Lenders<'a> {
    /// The rank `task` lends by when it ranks before `below`: it waits
    /// on a blocker.
    fn lends(&self, task: &Task, below: Rank) -> Option<Rank> {
        if task.links.blockers == 0 {
            return None;
        }
        let rank = Rank::new(self.snap.letter(task), task.key.index());
        (rank < below).then_some(rank)
    }

    fn lent(&self, cut: Rank) -> Option<Lent> {
        let mut work = Vec::new();
        // The best lender that is not an (A), the earliest of its letter.
        let mut low = (cut, None);
        for src in self.tasks {
            let Some(rank) = self.lends(src, low.0) else {
                continue;
            };
            if !rank.is_a() {
                low = (rank, Some(src));
                continue;
            }
            // (A)s come in file order and nothing ranks before them.
            if let Some(lent) = self.lent_by(src, &mut work) {
                return Some(lent);
            }
        }
        let other = low.1?;
        self.lent_by(other, &mut work)
            .or_else(|| self.rest(low.0, cut, &mut work))
    }

    /// The first ready task of the lenders that rank after `low`, which
    /// reached none, and before `cut`. Those with the letter of `low`
    /// come next, and file order is their rank order: they are walked as
    /// they are met. The ranks of the others go after the seen bits of
    /// `work`, and are sorted and walked only when none of the first
    /// reached a task.
    fn rest(&self, low: Rank, cut: Rank, work: &mut Vec<u64>) -> Option<Lent> {
        let from = work.len();
        for src in self.tasks {
            let Some(rank) = self.lends(src, cut) else {
                continue;
            };
            if rank <= low {
                continue;
            }
            if rank.letter() != low.letter() {
                work.push(rank.0);
            } else if let Some(lent) = self.lent_by(src, work) {
                return Some(lent);
            }
        }
        let ranked = from..work.len();
        if let Some(ranks) = work.get_mut(ranked.clone()) {
            ranks.sort_unstable();
        }
        self.lent_by_rank(ranked, work)
    }

    /// The first ready task the lenders whose ranks are at `ranked` in
    /// `work` reach, in that order. A lender seen before reaches nothing.
    fn lent_by_rank(
        &self,
        ranked: Range<usize>,
        work: &mut Vec<u64>,
    ) -> Option<Lent> {
        for i in ranked {
            let at = work.get(i).map(|&r| Rank(r).at());
            let src = at.and_then(|at| self.tasks.get(at))?;
            if let Some(lent) = self.lent_by(src, work) {
                return Some(lent);
            }
        }
        None
    }

    /// The first ready task `src` reaches, lent `src`'s rank.
    fn lent_by(&self, src: &Task, work: &mut Vec<u64>) -> Option<Lent> {
        let task = self.walk(src, self.wanted.lender(src), work)?;
        Some(Lent {
            task,
            lender: src.key,
        })
    }

    /// The first task in file order that `src` reaches through its
    /// blockers and may be handed, skipping those `work` has seen for a
    /// lender of its kind; what it sees stays seen. `work` holds the
    /// seen bits of the todo file's tasks, then the ranks being walked,
    /// then the walk's stack.
    fn walk(
        &self,
        src: &Task,
        by: Lender,
        work: &mut Vec<u64>,
    ) -> Option<TaskId> {
        let tasks = self.tasks;
        let words = tasks.len() / 64 + 1;
        if work.is_empty() {
            work.reserve_exact(2 * (tasks.len() + words));
            work.resize(2 * words, 0);
        }
        // A plane of seen bits for each kind of lender: what a walk for
        // one may not be handed, one for the other may.
        let plane = match by {
            Lender::Wanted => words,
            Lender::Other => 0,
        };
        let base = work.len();
        let mut hit: Option<&Task> = None;
        let mut next = Some(src);
        while let Some(task) = next
            .take()
            .or_else(|| pop(work, base).and_then(|at| tasks.get(at)))
        {
            if task.blocked() {
                next = self.follow(task, plane, work);
            } else if (self.ready)(task, by) {
                hit = hit.filter(|h| h.nr < task.nr).or(Some(task));
            }
        }
        hit.map(|t| t.key)
    }

    /// Marks the blockers of `task` seen, and gives the one to walk next
    /// when it has one blocker; with more they go on the stack.
    fn follow(
        &self,
        task: &Task,
        plane: usize,
        work: &mut Vec<u64>,
    ) -> Option<&'a Task> {
        if task.links.blockers == 1 {
            let at = self.snap.first_wait(task)?.index();
            let one = self.tasks.get(at)?;
            return mark(work, plane, at).then_some(one);
        }
        for blocker in self.snap.blockers(task) {
            let at = blocker.index();
            if mark(work, plane, at) {
                work.push(at as u64);
            }
        }
        None
    }
}

impl Rank {
    /// Whether the letter is (A).
    fn is_a(self) -> bool {
        self.letter() == u64::from(Priority::A.letter())
    }

    /// The letter, as a number; the one of no letter is the last.
    fn letter(self) -> u64 {
        self.0 >> 32
    }

    /// The place in the todo file.
    fn at(self) -> usize {
        usize::try_from(self.0 & u64::from(u32::MAX)).unwrap_or(usize::MAX)
    }
}

/// Marks the task at `at`, one of the todo file, seen in the plane that
/// starts at `plane` in `buf`, and says whether it was not seen before.
fn mark(buf: &mut [u64], plane: usize, at: usize) -> bool {
    let bit = 1 << (at % 64);
    let slot = buf.get_mut(plane + at / 64);
    let Some(word) = slot.filter(|w| **w & bit == 0) else {
        return false;
    };
    *word |= bit;
    true
}

/// The top of the stack that starts at `base` in `work`.
fn pop(work: &mut Vec<u64>, base: usize) -> Option<usize> {
    if work.len() <= base {
        return None;
    }
    work.pop().and_then(|at| usize::try_from(at).ok())
}

//! The priority a ready task is ranked by: its own letter, or a better
//! one lent by an open task of the todo file that waits on it.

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
    fn new(letter: Option<Priority>, at: usize) -> Self {
        let letter = letter.map_or(u8::MAX, Priority::letter);
        Self(u64::from(letter) << 32 | at as u64)
    }
}

/// A ready task that ranks by the letter of an open task waiting on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lent {
    /// The ready task.
    pub task: TaskId,
    /// The task that waits on it and gives it its rank.
    pub lender: TaskId,
}

impl Snapshot {
    fn letter(&self, task: &Task) -> Option<Priority> {
        self.todo.line(task.nr).and_then(Line::priority)
    }

    /// The rank `task` lends by when it ranks before `below`: it has a
    /// letter and waits on a blocker.
    fn lends(&self, task: &Task, below: Rank) -> Option<Rank> {
        if task.links.blockers == 0 {
            return None;
        }
        let letter = self.letter(task)?;
        let rank = Rank::new(Some(letter), task.key.index());
        (rank < below).then_some(rank)
    }

    /// The ready task that ranks before `best` by what waits on it, when
    /// one does. `best` is the first of the ready tasks by their own
    /// priority; `ready` says whether a task that is not blocked may be
    /// chosen. A ready task ranks by the best of its own rank and those
    /// of the open tasks of the todo file that reach it through their
    /// blockers; ties go to file order.
    ///
    /// The lenders are walked in rank order, and a task one walk has seen
    /// is never walked again: every walk before the one that finds a task
    /// found none, so nothing it saw is ready.
    pub(crate) fn lent(
        &self,
        best: &Task,
        ready: impl Fn(&Task) -> bool,
    ) -> Option<Lent> {
        if self.links.is_empty() {
            return None;
        }
        let tasks = self.in_source(Source::Todo);
        let cut = Rank::new(self.letter(best), best.key.index());
        let mut work = Vec::new();
        // The best lender that is not an (A), the earliest of its letter.
        let mut low = (cut, None);
        for src in tasks {
            let Some(rank) = self.lends(src, low.0) else {
                continue;
            };
            if !rank.is_a() {
                low = (rank, Some(src));
                continue;
            }
            // (A)s come in file order and nothing ranks before them.
            if let Some(lent) = self.lent_by(src, &ready, &mut work) {
                return Some(lent);
            }
        }
        let other = low.1?;
        self.lent_by(other, &ready, &mut work).or_else(|| {
            let ranked = self.rank(cut, &mut work);
            self.lent_by_rank(ranked, &ready, &mut work)
        })
    }

    /// Puts the ranks of the lenders that rank before `cut` after the
    /// seen bits of `work`, sorted, and says where they are.
    fn rank(&self, cut: Rank, work: &mut Vec<u64>) -> Range<usize> {
        let tasks = self.in_source(Source::Todo);
        let words = tasks.len() / 64 + 1;
        work.extend(tasks.iter().filter_map(|t| Some(self.lends(t, cut)?.0)));
        let ranked = words..work.len();
        if let Some(ranks) = work.get_mut(ranked.clone()) {
            ranks.sort_unstable();
        }
        ranked
    }

    /// The first ready task the lenders whose ranks are at `ranked` in
    /// `work` reach, in that order. A lender seen before reaches nothing.
    fn lent_by_rank(
        &self,
        ranked: Range<usize>,
        ready: &impl Fn(&Task) -> bool,
        work: &mut Vec<u64>,
    ) -> Option<Lent> {
        let tasks = self.in_source(Source::Todo);
        for i in ranked {
            let at = work.get(i).map(|&r| Rank(r).at());
            let src = at.and_then(|at| tasks.get(at))?;
            if let Some(lent) = self.lent_by(src, ready, work) {
                return Some(lent);
            }
        }
        None
    }

    /// The first ready task `src` reaches, lent `src`'s rank.
    fn lent_by(
        &self,
        src: &Task,
        ready: &impl Fn(&Task) -> bool,
        work: &mut Vec<u64>,
    ) -> Option<Lent> {
        let task = self.walk(src, ready, work)?;
        Some(Lent {
            task,
            lender: src.key,
        })
    }

    /// The first ready task in file order that `src` reaches through its
    /// blockers, skipping those `work` has seen; what it sees stays seen.
    /// `work` holds the seen bits of the todo file's tasks, then the
    /// ranks being walked, then the walk's stack.
    fn walk(
        &self,
        src: &Task,
        ready: &impl Fn(&Task) -> bool,
        work: &mut Vec<u64>,
    ) -> Option<TaskId> {
        let tasks = self.in_source(Source::Todo);
        let words = tasks.len() / 64 + 1;
        if work.is_empty() {
            work.reserve_exact(2 * tasks.len() + words);
            work.resize(words, 0);
        }
        let base = work.len();
        let mut hit: Option<&Task> = None;
        let mut next = Some(src.key.index());
        while let Some(at) = next.take().or_else(|| pop(work, base)) {
            let Some(task) = tasks.get(at) else {
                continue;
            };
            if !task.blocked() && ready(task) {
                hit = hit.filter(|h| h.nr < task.nr).or(Some(task));
            }
            next = self.follow(task, work, words);
        }
        hit.map(|t| t.key)
    }

    /// Marks the blockers of `task` seen, and gives the one to walk next
    /// when it has one blocker; with more they go on the stack.
    fn follow(
        &self,
        task: &Task,
        work: &mut Vec<u64>,
        words: usize,
    ) -> Option<usize> {
        match self.blockers(task) {
            [one] => mark(work, words, one.index()).then_some(one.index()),
            all => {
                for blocker in all {
                    see(work, words, blocker.index());
                }
                None
            }
        }
    }
}

impl Rank {
    /// Whether the letter is (A).
    fn is_a(self) -> bool {
        self.0 >> 32 == u64::from(Priority::A.letter())
    }

    /// The place in the todo file.
    fn at(self) -> usize {
        usize::try_from(self.0 & u64::from(u32::MAX)).unwrap_or(usize::MAX)
    }
}

/// Marks the task at `at` seen in the first `words` of `work`, and says
/// whether it was not seen before; a task past them is never marked.
fn mark(buf: &mut [u64], words: usize, at: usize) -> bool {
    let bit = 1 << (at % 64);
    let slot = buf.get_mut(..words).and_then(|seen| seen.get_mut(at / 64));
    let Some(word) = slot.filter(|w| **w & bit == 0) else {
        return false;
    };
    *word |= bit;
    true
}

/// Marks the task at `at` seen and pushes it on the stack, unless it was
/// seen.
fn see(work: &mut Vec<u64>, words: usize, at: usize) {
    if mark(work, words, at) {
        work.push(at as u64);
    }
}

/// The top of the stack that starts at `base` in `work`.
fn pop(work: &mut Vec<u64>, base: usize) -> Option<usize> {
    if work.len() <= base {
        return None;
    }
    work.pop().and_then(|at| usize::try_from(at).ok())
}

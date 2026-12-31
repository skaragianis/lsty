use std::{cell::Cell, slice::Iter};

use super::snapshot::TaskId;

/// How many tasks the hints of one command may walk to tell whether a new
/// id closes a loop: past it that is not known, and the hint is given.
pub(super) const REACH: usize = 64;
/// What drawing an id takes of [`REACH`].
pub(super) const DRAW: usize = 4;

/// What is left of [`REACH`] for one command.
#[derive(Debug)]
pub(crate) struct Reach(Cell<usize>);

impl Default for Reach {
    fn default() -> Self {
        Self(Cell::new(REACH))
    }
}

impl Reach {
    pub(super) const fn left(&self) -> bool {
        self.0.get() > 0
    }

    /// Takes `n` of it; false when less is left, which it takes.
    pub(super) fn take(&self, n: usize) -> bool {
        let left = self.0.get().checked_sub(n);
        self.0.set(left.unwrap_or(0));
        left.is_some()
    }
}

/// How many tasks a walk compares with each other before it keeps bits.
const FEW: usize = 16;
/// How many tasks a list has at most for its bits to need no allocation.
const SHORT: usize = 2048;

/// The tasks a walk has found, each once, the one it starts at first.
pub(super) struct Found {
    /// The indexes of the first `len`; the rest hold found ones again.
    queue: [u32; REACH + 1],
    len: usize,
    tasks: usize,
    /// Once `FEW` are found, a bit for each task of the list, set for those:
    /// in `long` when the list is.
    short: [u64; SHORT / 64],
    long: Vec<u64>,
}

impl Found {
    /// Of a walk from `own` in a list of `tasks`.
    pub(super) fn new(own: TaskId, tasks: usize) -> Self {
        Self {
            queue: [small(own); REACH + 1],
            len: 1,
            tasks,
            short: [0; SHORT / 64],
            long: Vec::new(),
        }
    }

    /// The index of the one found after `at` others.
    pub(super) fn get(&self, at: usize) -> Option<usize> {
        let to = *self.queue.get(at).filter(|_| at < self.len)?;
        usize::try_from(to).ok()
    }

    /// Adds those of `waits` not found yet, as far as there is room.
    pub(super) fn add(&mut self, waits: &[TaskId]) {
        let mut waits = waits.iter();
        if self.len < FEW && !self.start(&mut waits) {
            return;
        }
        let seen = if self.long.is_empty() {
            &mut self.short[..]
        } else {
            &mut self.long
        };
        while let Some(slot) = self.queue.get_mut(self.len)
            && let Some(to) = waits.find(|to| {
                let word = seen.get(to.index() / 64);
                word.is_some_and(|word| word >> (to.index() % 64) & 1 == 0)
            })
        {
            *slot = small(*to);
            set(seen, *slot);
            self.len += 1;
        }
    }

    /// Adds of `waits` up to `FEW`, then sets their bits; false when they
    /// end before.
    fn start(&mut self, waits: &mut Iter<'_, TaskId>) -> bool {
        while self.len < FEW {
            let Some(to) = waits.next() else { return false };
            let known = self.queue[..FEW].contains(&small(*to));
            self.queue[self.len] = small(*to);
            self.len += usize::from(!known);
        }
        let seen = if self.tasks > SHORT {
            self.long = vec![0; self.tasks / 64 + 1];
            &mut self.long[..]
        } else {
            &mut self.short
        };
        for at in &self.queue[..FEW] {
            set(seen, *at);
        }
        true
    }
}

/// Sets the bit of the task at `at`.
fn set(seen: &mut [u64], at: u32) {
    let word = usize::try_from(at / 64).ok();
    if let Some(word) = word.and_then(|word| seen.get_mut(word)) {
        *word |= 1 << (at % 64);
    }
}

fn small(to: TaskId) -> u32 {
    u32::try_from(to.index()).unwrap_or(u32::MAX)
}

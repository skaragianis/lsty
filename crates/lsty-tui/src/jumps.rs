//! The jump list: the task the cursor was on before each jump (`gg`,
//! `G`, a count with `G`, `H`, `M`, `L`, or a `:` line number), which
//! `<C-o>` goes back through, one at a time. A place no longer shown
//! is passed over but kept, reachable once it is shown again; each
//! step first drops every place already at the cursor, so `<C-o>`,
//! with or without a count, only ever goes back, never to a place it
//! has already visited.

use lsty_core::keys::Action;

use crate::{
    model::Model,
    track::{Moves, Place},
};

/// How many places the jump list holds; the oldest is dropped past this.
const CAP: usize = 100;

impl Model {
    /// Remembers `at` as a place to jump back to, unless it repeats the
    /// one remembered last; drops the oldest once there are more than
    /// [`CAP`].
    pub(crate) fn push_jump(&mut self, at: Option<Place>) {
        let Some(at) = at else { return };
        if self.jumps.last() == Some(&at) {
            return;
        }
        self.jumps.push(at);
        if self.jumps.len() > CAP {
            self.jumps.remove(0);
        }
    }

    /// The nearest place in the jump list, from the newest, that is
    /// not where the cursor already stands and is still shown, with
    /// its index; `None` when none left qualifies.
    fn next_jump(&self) -> Option<(usize, Place)> {
        let here = self.cursor_place();
        self.jumps
            .iter()
            .enumerate()
            .rev()
            .find(|&(_, &at)| Some(at) != here && self.row_at(at).is_some())
            .map(|(i, &at)| (i, at))
    }

    /// Whether `<C-o>` has a place left to go back to.
    pub(crate) fn has_jump_back(&self) -> bool {
        self.next_jump().is_some()
    }

    /// `<C-o>`: the cursor goes back `count.max(1)` jumps, one at a
    /// time, each to the nearest place qualifying; dim, with a reason,
    /// when the first already has none; else goes back as far as it
    /// can. Each step first drops every place at the cursor, so a
    /// step never goes forward, back to where the step before it
    /// landed.
    pub(crate) fn jump_back(&mut self, count: usize) {
        if self.refused(Action::JumpBack, 1) {
            return;
        }
        for _ in 0..count.max(1) {
            let here = self.cursor_place();
            self.jumps.retain(|&at| Some(at) != here);
            let Some((i, at)) = self.next_jump() else {
                break;
            };
            self.jumps.remove(i);
            self.settle_cursor(Some(at));
        }
    }

    /// Follows the jump list through a reading of the files; a place
    /// whose task is gone (deleted on disk) drops out.
    pub(crate) fn remap_jumps(&mut self, moves: &Moves<'_>) {
        self.jumps = self
            .jumps
            .iter()
            .filter_map(|&at| moves.follow(at))
            .collect();
    }
}

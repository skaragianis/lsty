//! How many lines read the same.

use std::num::NonZeroU32;

/// How many lines would read the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Level(NonZeroU32);

// A yank may have as many of it as the list has lines.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Option<Level>>() == 4);

impl Level {
    pub(super) const fn of(lines: u32) -> Self {
        Self(NonZeroU32::MIN.saturating_add(lines))
    }

    pub(super) const fn lines(self) -> u32 {
        self.0.get() - 1
    }
}

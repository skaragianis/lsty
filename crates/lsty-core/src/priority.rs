//! A task's priority, a letter from `A` to `Z`.

use std::fmt;

/// A priority: one letter from `A` to `Z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Priority(u8);

impl Priority {
    /// `A`, the highest priority.
    pub const A: Self = Self(b'A');
    /// `D`, the last letter of the built-in priority range.
    pub(crate) const D: Self = Self(b'D');

    /// The priority for `letter`, or `None` outside `A..=Z`.
    pub const fn new(letter: u8) -> Option<Self> {
        if letter.is_ascii_uppercase() {
            Some(Self(letter))
        } else {
            None
        }
    }

    /// The priority of a one-letter text, in either case.
    pub fn parse(text: &str) -> Option<Self> {
        match text.as_bytes() {
            &[b] => Self::new(b.to_ascii_uppercase()),
            _ => None,
        }
    }

    /// The letter, `A..=Z`, as a byte.
    pub const fn letter(self) -> u8 {
        self.0
    }
}

impl From<Priority> for char {
    fn from(p: Priority) -> Self {
        Self::from(p.0)
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Write::write_char(f, char::from(self.0))
    }
}

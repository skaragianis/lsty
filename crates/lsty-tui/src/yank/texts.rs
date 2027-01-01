//! Texts looked up by what they are: few by comparison, many by a hash.

use std::{collections::HashMap, hash::BuildHasherDefault};

use crate::retell::Quick;

/// Up to this many texts are compared one by one: most differ in length, and
/// a hash of each line then costs more.
pub(crate) const FEW: usize = 24;

/// Texts that differ, each with its place.
#[derive(Default)]
pub(super) struct Texts<'a> {
    pub(super) all: Vec<&'a [u8]>,
    /// The places by text, once they are more than [`FEW`].
    hashed: HashMap<&'a [u8], usize, BuildHasherDefault<Quick>>,
}

impl<'a> Texts<'a> {
    /// None yet, with room for `n`.
    pub(super) fn with_room(n: usize) -> Self {
        Self {
            all: Vec::with_capacity(n),
            ..Self::default()
        }
    }

    #[inline]
    pub(super) fn place(&self, raw: &[u8]) -> Option<usize> {
        if self.hashed.is_empty() {
            self.all.iter().position(|text| *text == raw)
        } else {
            self.hashed.get(raw).copied()
        }
    }

    /// The place of `raw`, which is put in unless it is there.
    pub(super) fn put(&mut self, raw: &'a [u8]) -> usize {
        let next = self.all.len();
        let at = if self.hashed.is_empty() {
            self.place(raw).unwrap_or(next)
        } else {
            *self.hashed.entry(raw).or_insert(next)
        };
        if at == next {
            self.all.push(raw);
            if next == FEW {
                self.hashed = self.all.iter().copied().zip(0..).collect();
            }
        }
        at
    }
}

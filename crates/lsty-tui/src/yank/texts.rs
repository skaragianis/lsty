//! Texts looked up by what they are: few by comparison, many by a hash.

use std::{
    collections::{HashMap, HashSet},
    hash::BuildHasherDefault,
};

use crate::retell::Quick;

/// Up to this many texts are compared one by one: most differ in length, and
/// a hash of each line then costs more.
pub(crate) const FEW: usize = 24;

/// A map from texts, or from numbers. A hash of each line of a long list
/// costs more by the standard hasher than all else a step asks of it.
pub(crate) type Map<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

/// A set of texts, or of numbers ([`Map`]).
pub(crate) type Set<K> = HashSet<K, BuildHasherDefault<Quick>>;

/// A map with room for `n`: one that grows hashes each again.
pub(crate) fn room<K, V>(n: usize) -> Map<K, V> {
    Map::with_capacity_and_hasher(n, BuildHasherDefault::default())
}

/// Texts that differ, each with its place.
#[derive(Default)]
pub(super) struct Texts<'a> {
    pub(super) all: Vec<&'a [u8]>,
    /// The places by text, once they are more than [`FEW`].
    hashed: Map<&'a [u8], usize>,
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

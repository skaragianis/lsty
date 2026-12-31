//! Generated ids: random, or drawn from a seed where a retry must draw the
//! same, and never one that a line of either file or a line staged in the
//! same transaction carries.

use std::{collections::HashSet, io};

pub(super) use crate::list::seeded;
use crate::{
    errs::{Code, Error, FoundId, Refusal, Result, Sys},
    list::Snapshot,
    todotxt::{ID_ALPHABET, Id},
};

/// Draws the characters of a generated id.
pub trait IdSource {
    /// An id of `length` characters of the id alphabet.
    ///
    /// # Errors
    ///
    /// `io` when the source of randomness fails.
    fn next(&self, length: usize) -> Result<String>;
}

/// The operating system's random numbers.
#[derive(Clone, Copy, Debug)]
pub struct OsIds;

impl IdSource for OsIds {
    fn next(&self, length: usize) -> Result<String> {
        let mut bytes = vec![0_u8; length];
        getrandom::fill(&mut bytes).map_err(|e| {
            let why = Sys::RandomBytes((&io::Error::from(e)).into());
            Error::new(Code::Io, why)
        })?;
        // The alphabet has 32 characters, so the remainder is uniform.
        let alphabet = ID_ALPHABET.len();
        Ok(bytes
            .iter()
            .map(|&b| char::from(ID_ALPHABET[usize::from(b) % alphabet]))
            .collect())
    }
}

/// The ids that may not be drawn: those of the lines of the snapshot (found
/// in its id index), the ids held up front by whoever builds it (those of
/// lines the transaction staged with an id the snapshot does not hold) and
/// the ids already drawn.
#[derive(Debug)]
pub(super) struct Taken {
    held: HashSet<Vec<u8>>,
}

impl Taken {
    /// `held` ids are never drawn.
    pub(super) fn new(held: impl IntoIterator<Item = Vec<u8>>) -> Self {
        Self {
            held: held.into_iter().collect(),
        }
    }

    /// Draws an id nobody carries and marks it taken.
    ///
    /// # Errors
    ///
    /// `io` when the source fails or gives an id lsty may not write.
    pub(super) fn draw(
        &mut self,
        snap: &Snapshot,
        src: &dyn IdSource,
    ) -> Result<Id> {
        self.draw_by(snap, |length| src.next(length))
    }

    /// As [`draw`](Self::draw), the ids [`seeded`] draws from `seed`: one
    /// write done again draws the same.
    pub(super) fn draw_seeded(
        &mut self,
        snap: &Snapshot,
        seed: &[u8],
    ) -> Result<Id> {
        let mut ids = seeded(seed);
        self.draw_by(snap, |length| Ok(ids(length)))
    }

    fn draw_by(
        &mut self,
        snap: &Snapshot,
        next: impl FnMut(usize) -> Result<String>,
    ) -> Result<Id> {
        let id = snap.free_id(next, |id| self.held.insert(id.to_vec()))?;
        Id::new(&id).ok_or_else(unusable)
    }
}

fn unusable() -> Error {
    Error::new(Code::Io, Refusal::BadId)
}

/// An id that no line of `snap` and none of the `held` ids carries.
///
/// # Errors
///
/// `io` when the source fails or gives an id lsty may not write.
pub fn fresh_id(
    snap: &Snapshot,
    held: &[FoundId],
    src: &dyn IdSource,
) -> Result<FoundId> {
    let taken = held.iter().map(|id| id.bytes().to_vec());
    Taken::new(taken).draw(snap, src).map(FoundId::new)
}

#[cfg(test)]
mod ids_tests;

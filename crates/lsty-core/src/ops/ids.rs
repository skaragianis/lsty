//! Generated ids: random, or drawn from a seed where a retry must draw the
//! same, and never one that a line of either file or a line staged in the
//! same transaction carries.

use std::{collections::HashSet, io};

use crate::{
    errs::{Code, Error, FoundId, Refusal, Result, Sys},
    list::Snapshot,
    todotxt::{ID_ALPHABET, Id},
};

/// The length of the first id drawn.
const FIRST_LENGTH: usize = 4;
/// How many clashes one length takes before the length grows.
const CLASHES_PER_LENGTH: usize = 16;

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

/// The ids drawn from `seed`, one after the other, of the length asked
/// for: the same in every build and whenever they are drawn again, so that
/// a retry draws what the write it repeats drew. The seed's FNV-1a hash
/// starts a splitmix64 stream, each step of which picks a character by its
/// top five bits.
pub(super) fn seeded(seed: &[u8]) -> impl FnMut(usize) -> String {
    let mut state = seed.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    move |length| {
        let mut pick = || {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            let top = (z ^ (z >> 31)).to_be_bytes()[0] >> 3;
            char::from(ID_ALPHABET[usize::from(top)])
        };
        (0..length).map(|_| pick()).collect()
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

    /// Draws an id nobody carries and marks it taken. After 16 clashes
    /// at one length the length grows by one.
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
        mut next: impl FnMut(usize) -> Result<String>,
    ) -> Result<Id> {
        let lengths = (FIRST_LENGTH..).flat_map(|length| {
            std::iter::repeat_n(length, CLASHES_PER_LENGTH)
        });
        for length in lengths {
            let id = next(length)?;
            let bytes = id.as_bytes();
            if !snap.id_in_use(bytes) && self.held.insert(bytes.to_vec()) {
                return Id::new(&id).ok_or_else(unusable);
            }
        }
        Err(Error::new(Code::Io, Refusal::NoFreeId))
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

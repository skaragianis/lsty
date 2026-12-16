//! Where the lines of the reading an action was aimed from stand now.

/// What an action says when a line it was aimed at is not there to write.
pub use crate::errs::LIST_CHANGED;
use crate::{
    errs::{Code, Error, Source},
    lineid::{self, Kept},
    list::Snapshot,
    todotxt::Line,
};

/// The refusal of an action aimed at a line that is not there to write.
pub(super) fn list_changed() -> Error {
    Error::new(Code::ExpectMismatch, crate::errs::Fixed::ListChanged)
}

/// The lines `old` as they stand in `new`, for an action aimed at them:
/// nothing when the two are the same lines, which costs a comparison.
pub(super) fn kept_in<A: AsRef<[u8]>>(
    old: &[A],
    new: &[Line],
) -> Option<Kept> {
    let same = old.iter().map(AsRef::as_ref).eq(new.iter().map(Line::raw));
    (!same).then(|| lineid::kept(old, new))
}

/// The lines of one reading as they stand in a later one, file by file.
/// An unchanged file costs a comparison, and maps nothing.
#[derive(Debug)]
pub struct Landing {
    todo: Option<Kept>,
    done: Option<Kept>,
}

impl Landing {
    /// Compares the reading `from` with the reading `now`.
    pub fn of(from: &Snapshot, now: &Snapshot) -> Self {
        let map = |source| {
            kept_in(&from.file(source).lines, &now.file(source).lines)
        };
        Self {
            todo: map(Source::Todo),
            done: map(Source::Done),
        }
    }

    /// The index the line at `index` of `source` has now; `None` when an
    /// action aimed at it writes nothing (see [`lineid::kept`]).
    pub fn line(&self, source: Source, index: usize) -> Option<usize> {
        source
            .pick(&self.todo, &self.done)
            .as_ref()
            .map_or(Some(index), |k| k.lines.get(index).copied().flatten())
    }

    /// What became of the todo line at `index` (`None`: one already
    /// gone): where it stands, gone when the change behind the action only
    /// took lines out (see [`Kept::took_only`]), else lost.
    pub fn stand(&self, index: Option<usize>) -> Stand {
        let took = |k: &Option<Kept>| k.as_ref().is_none_or(|k| k.took_only);
        match index.map(|i| self.line(Source::Todo, i)) {
            Some(Some(at)) => Stand::At(at),
            _ if took(&self.todo) && took(&self.done) => Stand::Gone,
            _ => Stand::Lost,
        }
    }
}

/// What became of a line after an edit behind an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// It stands on this 0-based line, as it was.
    At(usize),
    /// It was taken out.
    Gone,
    /// Changed, moved, twinned or put back: nothing about it is sure.
    Lost,
}

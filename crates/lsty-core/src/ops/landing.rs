//! Where the lines of the reading an action was aimed from stand now.

use super::undo::UndoRecord;
/// What an action says when a line it was aimed at is not there to write.
pub use crate::errs::LIST_CHANGED;
use crate::{
    errs::{Code, Error, Source},
    lineid::{self, Changed, Kept},
    list::Snapshot,
    todotxt::Line,
};

/// The refusal of an action aimed at a line that is not there to write.
pub(super) fn list_changed() -> Error {
    Error::new(Code::ExpectMismatch, crate::errs::Fixed::ListChanged)
}

/// The lines `old` as they stand in `new`, for an action aimed at them:
/// nothing when the two are the same lines, which costs a comparison.
pub(super) fn kept_in<A: AsRef<[u8]>, B: AsRef<[u8]>>(
    old: &[A],
    new: &[B],
) -> Option<Kept> {
    (!same(old, new)).then(|| lineid::kept(old, new))
}

/// Whether `old` and `new` are the same lines.
pub(super) fn same<A: AsRef<[u8]>, B: AsRef<[u8]>>(
    old: &[A],
    new: &[B],
) -> bool {
    old.iter()
        .map(AsRef::as_ref)
        .eq(new.iter().map(AsRef::as_ref))
}

/// The lines of one reading as they stand in a later one, file by file.
/// An unchanged file costs a comparison, and maps nothing.
#[derive(Debug)]
pub struct Landing {
    todo: Map,
    done: Map,
}

/// Where the lines of one file of the reading stand now.
#[derive(Debug)]
enum Map {
    /// Each where it was: the file did not change, or nothing was read.
    Same,
    /// Where the comparison put each.
    Kept(Kept),
    /// None: a number the person read in it names no line now, as a write
    /// that stopped renamed it since, and no reading tells which.
    Unread,
}

impl Map {
    fn of(kept: Option<Kept>) -> Self {
        kept.map_or(Self::Same, Self::Kept)
    }

    fn line(&self, index: usize) -> Option<usize> {
        match self {
            Self::Same => Some(index),
            Self::Kept(k) => k.lines.get(index).copied().flatten(),
            Self::Unread => None,
        }
    }

    /// Whether the change behind the action only took lines out.
    const fn took_only(&self) -> bool {
        matches!(
            self,
            Self::Same
                | Self::Kept(Kept {
                    took_only: true,
                    ..
                })
        )
    }
}

impl Landing {
    /// The landing of a reading that is the files now.
    pub(super) const fn same() -> Self {
        Self {
            todo: Map::Same,
            done: Map::Same,
        }
    }

    /// Whether every line stands where it stood, as in an ordinary write.
    #[inline]
    pub const fn is_same(&self) -> bool {
        matches!((&self.todo, &self.done), (Map::Same, Map::Same))
    }

    /// The landing of no reading: each file a write that stopped `renamed`
    /// since maps no line, and every other maps to itself.
    pub(super) fn unread(renamed: &[Source]) -> Self {
        let map = |source| {
            if renamed.contains(&source) {
                Map::Unread
            } else {
                Map::Same
            }
        };
        Self {
            todo: map(Source::Todo),
            done: map(Source::Done),
        }
    }

    /// Compares the reading `from` with the reading `now`.
    pub fn of(from: &Snapshot, now: &Snapshot) -> Self {
        let map = |source| {
            Map::of(kept_in(&from.file(source).lines, &now.file(source).lines))
        };
        Self {
            todo: map(Source::Todo),
            done: map(Source::Done),
        }
    }

    /// Compares the files as the operation of `rec` left them with the
    /// reading `now`; one it did not write counts as the same.
    pub fn since(rec: &UndoRecord, now: &Snapshot) -> Self {
        Self::left(rec, |source| Some(&now.file(source).lines[..]))
    }

    /// Compares the files as the operation of `rec` left them with what the
    /// one of `next` read; one that either did not write counts as the
    /// same.
    pub fn between(rec: &UndoRecord, next: &UndoRecord) -> Self {
        Self::left(rec, |source| Some(next.file(source)?.pre()))
    }

    fn left<'a, A: AsRef<[u8]> + 'a>(
        rec: &UndoRecord,
        now: impl Fn(Source) -> Option<&'a [A]>,
    ) -> Self {
        let map = |source| {
            let left = rec.file(source).zip(now(source));
            Map::of(left.and_then(|(f, lines)| kept_in(f.post(), lines)))
        };
        Self {
            todo: map(Source::Todo),
            done: map(Source::Done),
        }
    }

    /// Compares the reading `from` with the reading `now` as
    /// [`Self::of`] does, and keeps what the one diff of each changed file
    /// told besides (see [`lineid::read_both`]).
    pub fn read<'a>(from: &'a Snapshot, now: &'a Snapshot) -> Compared<'a> {
        let file = |source| {
            let (old, new) =
                (&from.file(source).lines, &now.file(source).lines);
            (!same(old, new)).then_some((&old[..], &new[..]))
        };
        let split = |read: Option<lineid::Read<'a>>| match read {
            Some(r) => (Some(r.plain), Some(r.kept), Some(r.changed)),
            None => (None, None, None),
        };
        let [todo, done] =
            lineid::read_both([file(Source::Todo), file(Source::Done)]);
        let (
            (todo_plain, todo, todo_changed),
            (done_plain, done, done_changed),
        ) = (split(todo), split(done));
        Compared {
            landing: Self {
                todo: Map::of(todo),
                done: Map::of(done),
            },
            plain: [todo_plain, done_plain],
            changed: [todo_changed, done_changed],
        }
    }

    /// The index the line at `index` of `source` has now; `None` when an
    /// action aimed at it writes nothing (see [`lineid::kept`]).
    pub fn line(&self, source: Source, index: usize) -> Option<usize> {
        source.pick(&self.todo, &self.done).line(index)
    }

    /// The lines of the todo file of the reading, `old`, that stand nowhere.
    pub fn gone<'a>(
        &self,
        old: &'a Snapshot,
    ) -> impl Iterator<Item = &'a Line> {
        let kept = match &self.todo {
            Map::Kept(kept) => &kept.lines[..],
            Map::Same | Map::Unread => &[],
        };
        let lines = old.todo().lines.iter().zip(kept);
        lines.filter(|(_, at)| at.is_none()).map(|(line, _)| line)
    }

    /// What became of the todo line at `index` (`None`: one already
    /// gone): where it stands, gone when the change behind the action only
    /// took lines out (see [`Kept::took_only`]), else lost, as one is that
    /// may as well be another ([`Kept::doubts`]).
    pub fn stand(&self, index: Option<usize>) -> Stand {
        let doubted = |i| match &self.todo {
            Map::Kept(k) => k.doubts(i),
            Map::Same | Map::Unread => false,
        };
        if index.is_some_and(doubted) {
            return Stand::Lost;
        }
        match index.map(|i| self.line(Source::Todo, i)) {
            Some(Some(at)) => Stand::At(at),
            _ if self.todo.took_only() && self.done.took_only() => Stand::Gone,
            _ => Stand::Lost,
        }
    }

    /// The index now of the todo line a block goes above when it is put
    /// at the 1-based place `pos` among the other lines of the reading:
    /// `block` holds the indices now of its lines, sorted, and the todo
    /// file has `now_len` lines. Past the end of the reading is the end
    /// now, whatever changed: `now_len` or more. Every other place is
    /// `None` when the reading cannot tell it: a line before it changed,
    /// which may have been one of the block, or the line it goes above is
    /// gone.
    pub(super) fn above(
        &self,
        pos: usize,
        block: &[usize],
        now_len: usize,
    ) -> Option<usize> {
        let in_block = |at: &usize| block.binary_search(at).is_ok();
        let place = pos.saturating_sub(1);
        match &self.todo {
            Map::Same => {
                // Each line of the block up to the place pushes it down one.
                let line = block.iter().fold(place, |line, &at| {
                    line.saturating_add(usize::from(at <= line))
                });
                Some(line)
            }
            Map::Kept(k) => {
                let mut counted = k
                    .lines
                    .iter()
                    .filter(|at| !at.as_ref().is_some_and(in_block));
                // A line before the place that changed may have been one
                // of the block; one taken out was not.
                let lost = |at: &&Option<usize>| at.is_none() && !k.took_only;
                let lost = counted.by_ref().take(place).filter(lost).count();
                match counted.next() {
                    Some(at) => at.filter(|_| lost == 0),
                    // The place is past every line that may be one of the
                    // others, each changed one counted: were some of those
                    // of the block, the others would be fewer still.
                    None => Some(now_len),
                }
            }
            Map::Unread => None,
        }
    }
}

/// One reading compared with a later one ([`Landing::read`]); each file
/// that did not change has `None`.
pub struct Compared<'a> {
    /// Where the lines stand for an action ([`Landing::of`]).
    pub landing: Landing,
    /// Where each line of a changed file went, as the diff and its
    /// unique texts tell ([`lineid::remap`]).
    pub plain: [Option<Vec<Option<usize>>>; 2],
    /// What the diff of a changed file left unpaired.
    pub changed: [Option<Changed<'a>>; 2],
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

impl Stand {
    /// The 0-based line it surely stands on.
    pub const fn line(self) -> Option<usize> {
        match self {
            Self::At(line) => Some(line),
            Self::Gone | Self::Lost => None,
        }
    }
}

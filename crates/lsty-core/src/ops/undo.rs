//! What an undo needs to know about an operation.

use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
};

use super::{
    landing::same,
    staged::{ChangeKind, StagedFile},
};
use crate::{
    errs::{Nr, Source},
    lineid,
    list::{Snapshot, Task},
    todotxt::{File, Line},
};

/// What an operation wrote: which files, and what changed in them.
#[derive(Clone, Debug)]
pub struct UndoRecord {
    /// The operation's name.
    pub action: String,
    /// The files the operation wrote, in the order it wrote them, then a
    /// file it wrote a line over in without changing its bytes.
    pub files: Vec<FileRecord>,
    /// The file the write stopped before it replaced, until a reading shows
    /// the write whole ([`UndoRecord::seen`]): it held none of the plan, and
    /// never will when the write is given up.
    pub unwritten: Option<Source>,
}

/// The operations [`UndoRecord::tags_only`] is true of.
const TAGS_ONLY: [&str; 17] = [
    "archive", "dep", "depri", "do", "down", "due", "id", "pri", "reopen",
    "reorder", "report", "restore", "start", "stop", "undep", "up", "wontdo",
];

impl UndoRecord {
    /// Notes that the files were read as `snap`, and tells whether that is
    /// the first reading to show the write whole after it stopped: they hold
    /// every line as it was to leave them.
    pub fn seen(&mut self, snap: &Snapshot) -> bool {
        let whole = self.unwritten.is_some()
            && (self.files.iter())
                .all(|f| same(&f.post, &snap.file(f.source).lines));
        if whole {
            self.unwritten = None;
        }
        whole
    }

    /// Whether the operation writes no text but tags, marks and dates of
    /// lsty's own, and keeps every line it takes: its name says so.
    #[must_use]
    pub fn tags_only(&self) -> bool {
        TAGS_ONLY.contains(&self.action.as_str())
    }

    /// The lines that the write, stopped before it replaced the file
    /// `unwritten`, left in neither file, each with the file it was in or
    /// was to go to: those it took out of a file it replaced, and those it
    /// did not get to put in the other.
    pub fn lost(
        &self,
        unwritten: Source,
    ) -> impl Iterator<Item = (Source, &[u8])> {
        let sides = self.own().map(move |(source, c)| {
            let (before, after) = (&c.before[..], &c.after[..]);
            if source == unwritten {
                (source, after, before)
            } else {
                (source, before, after)
            }
        });
        sides
            .filter(|(.., stands)| Line::is_blank_text(stands))
            .map(|(source, lost, _)| (source, lost))
    }

    /// [`Self::own`] by value: the file of each, its line before and after.
    pub fn into_own(self) -> impl Iterator<Item = (Source, Vec<u8>, Vec<u8>)> {
        self.files.into_iter().flat_map(|f| {
            let own = f.changes.into_iter().filter(|c| c.own);
            own.map(move |c| (f.source, c.before, c.after))
        })
    }

    /// The operation's own changes, each with its file: all that say what it
    /// put in, took out or lost. A side effect was made of a task they keep.
    pub fn own(&self) -> impl Iterator<Item = (Source, &Change)> {
        let changes = self
            .files
            .iter()
            .flat_map(|f| f.changes.iter().map(|c| (f.source, c)));
        changes.filter(|(_, c)| c.own)
    }

    /// The file its undo writes first: the one own lines go back to, whether
    /// or not they leave the other, so that a stop between the files leaves
    /// each of them in one; the todo file when they go to neither or both.
    pub(super) fn undone_first(&self) -> Source {
        if self.files.len() < 2 {
            return Source::Todo;
        }
        let blank = Line::is_blank_text;
        // it emptied a line of `to`, or filled one of the other file
        let back_to = |to| {
            self.own().any(|(source, c)| {
                let (was, is) = (blank(&c.before), blank(&c.after));
                was != is && is == (source == to)
            })
        };
        if back_to(Source::Done) && !back_to(Source::Todo) {
            Source::Done
        } else {
            Source::Todo
        }
    }
}

/// The id the undo of `c`, a change of the file `source`, gives back to
/// `read`, the task it was read as: its own, when another line shared it.
fn given_back<'a>(
    [before, after]: [&'a Snapshot; 2],
    read: &'a Task,
    (source, c): (Source, &Change),
) -> Option<&'a [u8]> {
    let id = read.shares_id().then(|| before.id_text(read)).flatten()?;
    let now = c.nr_after.and_then(|n| after.at(source, n));
    (now.and_then(|t| after.id_text(t)) != Some(id)).then_some(id)
}

/// One written file: all its lines before and after, the bytes written
/// and the lines the operation staged.
#[derive(Clone, Debug)]
pub struct FileRecord {
    /// Which file.
    pub source: Source,
    /// Every line before, without its ending. The lines share their
    /// bytes with the list they were read in.
    pre: Vec<Arc<[u8]>>,
    /// Every line after, without its ending. The lines share their
    /// bytes with the list the operation left.
    post: Vec<Arc<[u8]>>,
    /// The bytes the file holds after the step.
    pub data: Vec<u8>,
    /// The staged lines, side effects included, and no others.
    pub changes: Vec<Change>,
    /// Every line of the other file, when one of them held the own id a
    /// line of `changes` gets back from an undo; else empty, as when the
    /// operation wrote that file too, whose lines are in its own record.
    pub(crate) elsewhere: Vec<Arc<[u8]>>,
    /// Whether the file ended without a newline before the write.
    pub(crate) open_end: bool,
    /// Where each line of `pre` is in `post` as a line diff pairs them;
    /// worked out when first asked for.
    diff: OnceLock<Vec<Option<Nr>>>,
}

impl FileRecord {
    /// A record of one written file.
    #[must_use]
    pub const fn new(
        source: Source,
        pre: Vec<Arc<[u8]>>,
        post: Vec<Arc<[u8]>>,
        data: Vec<u8>,
        changes: Vec<Change>,
    ) -> Self {
        Self {
            source,
            pre,
            post,
            data,
            changes,
            elsewhere: Vec::new(),
            open_end: false,
            diff: OnceLock::new(),
        }
    }

    /// The changes of the lines read, in their order: those the step
    /// added stand last.
    fn read(&self) -> &[Change] {
        let read = self.changes.partition_point(|c| c.nr_before.is_some());
        &self.changes[..read]
    }

    /// The first and last line numbers the changes read.
    #[must_use]
    pub fn read_range(&self) -> Option<(Nr, Nr)> {
        let r = self.read();
        Some((r.first()?.nr_before?, r.last()?.nr_before?))
    }

    /// Every line before, without its ending.
    #[must_use]
    pub fn pre(&self) -> &[Arc<[u8]>] {
        &self.pre
    }

    /// Every line after, without its ending.
    #[must_use]
    pub fn post(&self) -> &[Arc<[u8]>] {
        &self.post
    }

    /// Where each line of `pre` is in `post`, as a line diff pairs
    /// them, leaving out the lines the operation staged: their place
    /// is known by number, so they only slow the diff and take
    /// partners from twins. The diff runs once per record.
    #[must_use]
    pub(super) fn diff_pre_to_post(&self) -> &[Option<Nr>] {
        self.diff.get_or_init(|| {
            let pre =
                unstaged(&self.pre, self.changes.iter().map(|c| c.nr_before));
            let post =
                unstaged(&self.post, self.changes.iter().map(|c| c.nr_after));
            let mut map = vec![None; self.pre.len()];
            let diff = lineid::remap(&pre.lines, &post.lines);
            for (&i, to) in pre.at.iter().zip(diff) {
                map[i] = to.and_then(|j| Nr::from_index(post.at[j]));
            }
            map
        })
    }
}

/// The index of each line the operation did not stage, and the line.
struct Unstaged<'a> {
    at: Vec<usize>,
    lines: Vec<&'a Arc<[u8]>>,
}

fn unstaged(
    lines: &[Arc<[u8]>],
    staged: impl Iterator<Item = Option<Nr>>,
) -> Unstaged<'_> {
    let skip: HashSet<usize> = staged.flatten().map(Nr::index).collect();
    let (at, lines) = (0..lines.len())
        .filter(|i| !skip.contains(i))
        .map(|i| (i, &lines[i]))
        .unzip();
    Unstaged { at, lines }
}

/// One staged line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// What was done to the line.
    pub kind: ChangeKind,
    /// The text as read; empty for a line that did not exist.
    pub before: Vec<u8>,
    /// The text written; empty for a line that is gone.
    pub after: Vec<u8>,
    /// The line number before; `None` when the line did not exist.
    pub nr_before: Option<Nr>,
    /// The line number after; `None` when the line is gone.
    pub nr_after: Option<Nr>,
    /// Whether the operation made the change itself, not as a side
    /// effect of changing another task.
    pub own: bool,
    /// Whether the operation wrote the line with the bytes it held: a
    /// `Changed` line whose text stays, which must still stand for an
    /// undo or redo.
    pub over: bool,
    /// For a line a move brought from the other file that names a `dep:`,
    /// the line it was there before the write: an undo or redo gives the
    /// line it puts back there the task this one is then.
    pub from: Option<Nr>,
}

fn shared_lines(file: &File) -> Vec<Arc<[u8]>> {
    file.lines.iter().map(Line::shared).collect()
}

impl StagedFile {
    /// The record of this file, which was read as `before` and now holds
    /// `data`, the bytes of its sealed file. `own` are the rows of the
    /// step's own changes and `over` the rows it wrote over, each in
    /// order.
    pub(super) fn record(
        &self,
        [before, after]: [&Snapshot; 2],
        data: &[u8],
        [own, over]: [&[usize]; 2],
    ) -> FileRecord {
        let at = self.positions();
        let (mut changes, mut elsewhere) = (Vec::new(), false);
        let other = self.source.pick(Source::Done, Source::Todo);
        for (i, row) in self.rows().iter().enumerate() {
            let nr_after = at.get(i).and_then(Nr::from_index);
            // a row written over is marked moved (`StagedFile::write_over`)
            let wrote = || row.moved && over.binary_search(&i).is_ok();
            // Blank lines taken away are never put back.
            let Some(kind) = row.kind(nr_after, wrote).filter(|&kind| {
                kind != ChangeKind::Removed || !Line::is_blank_text(&row.orig)
            }) else {
                continue;
            };
            let c = Change {
                kind,
                before: row.orig.to_vec(),
                after: row.after().to_vec(),
                nr_before: row.nr,
                nr_after,
                own: own.binary_search(&i).is_ok(),
                // only a line written over is changed with its bytes
                over: kind == ChangeKind::Changed && row.as_read(),
                // a move is from the other file; only a line that waits
                // can bring a loop back
                from: row
                    .origin
                    .and_then(|o| before.task(o))
                    .filter(|t| t.names_deps())
                    .map(Task::nr),
            };
            let read = row.task.and_then(|t| before.task(t));
            let back = read.and_then(|read| {
                given_back([before, after], read, (self.source, &c))
            });
            elsewhere |= back.is_some_and(|id| before.shared_in(id, other));
            changes.push(c);
        }
        debug_assert!(
            changes.is_sorted_by_key(|c| (c.nr_before.is_none(), c.nr_before))
        );
        let mut rec = FileRecord::new(
            self.source,
            shared_lines(before.file(self.source)),
            shared_lines(after.file(self.source)),
            data.to_vec(),
            changes,
        );
        if elsewhere {
            rec.elsewhere = shared_lines(before.file(other));
        }
        rec.open_end = self.last_has_no_eol;
        rec
    }
}

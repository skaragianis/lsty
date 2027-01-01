//! What an undo needs to know about an operation.

use std::{
    collections::HashMap,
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
    /// What it did to `source`, when it wrote that file.
    pub fn file(&self, source: Source) -> Option<&FileRecord> {
        self.files.iter().find(|f| f.source == source)
    }

    /// Notes that the files were read as `snap`, and tells whether that is
    /// the first reading to show the write whole after it stopped: they hold
    /// every line as it was to leave them.
    pub fn seen(&mut self, snap: &Snapshot) -> bool {
        let whole = self.unwritten.is_some() && self.whole(snap);
        if whole {
            self.unwritten = None;
        }
        whole
    }

    /// Whether every line of its files stands in `snap` as the write left it.
    pub(super) fn whole(&self, snap: &Snapshot) -> bool {
        let mut files = self.files.iter();
        files.all(|f| same(&f.post, &snap.file(f.source).lines))
    }

    /// Whether the write, stopped before it replaced a file, is undone, as
    /// the files were read as `snap`: a file it replaced has no more lines of
    /// a text it put there than before it, and each line it found to change
    /// stands in its file, so that the write it turned back lands again.
    #[must_use]
    pub fn unmade(&self, snap: &Snapshot) -> bool {
        self.files.iter().all(|f| {
            let wrote = Some(f.source) != self.unwritten;
            let put = f.changes.iter().filter(|_| wrote);
            let put = put.map(|c| &c.after[..]);
            let held = f.changes.iter().filter_map(|c| c.nr_before);
            shows(&f.pre, &snap.file(f.source).lines, put, held)
        })
    }

    /// Whether the write, of which only one file stood, is whole in `snap`:
    /// no file has a line back that it took out, and each it left stands.
    #[must_use]
    pub fn stands_again(&self, snap: &Snapshot) -> bool {
        self.files.iter().all(|f| {
            let took = f.changes.iter().map(|c| &c.before[..]);
            let held = f.changes.iter().filter_map(|c| c.nr_after);
            shows(&f.post, &snap.file(f.source).lines, took, held)
        })
    }

    /// What to hold of `was`, the record of the write that this one turned
    /// back, so that [`Self::turned_back`] can give it again.
    #[must_use]
    pub fn keep_back(&self, was: Self) -> Back {
        // where a last line end is missing, lines that this one found and
        // the step did not leave would move it
        let open = was.files.iter().any(|w| w.open_end);
        let same = |w: &FileRecord| {
            self.file(w.source)
                .is_some_and(|f| f.post == w.pre && (!open || f.pre == w.post))
        };
        if !was.files.iter().all(same) {
            return Back::Held(was);
        }
        Back::Told(was.files.iter().map(|f| (f.source, f.open_end)).collect())
    }

    /// The record of the write that this one turned back, from what
    /// [`Self::keep_back`] held of it. That write is one of both files,
    /// which moves no line within either.
    #[must_use]
    pub fn turned_back(mut self, back: Back) -> Self {
        let told = match back {
            Back::Held(was) => return was,
            Back::Told(files) => files,
        };
        let moved: Vec<_> =
            self.files.iter().map(|f| (f.source, f.moved())).collect();
        let turn = |(source, open_end)| {
            let at = self.files.iter().position(|f| f.source == source)?;
            let f = self.files.swap_remove(at);
            let other = moved.iter().find(|(s, _)| *s != source);
            let from = other.map_or(&[][..], |(_, from)| from);
            let changes = turned(f.changes, from);
            let mut rec = FileRecord::new(source, f.post, f.pre, changes);
            rec.open_end = open_end;
            Some(rec)
        };
        let files = told.into_iter().filter_map(turn).collect();
        self.files = files;
        self.unwritten = None;
        self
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

    /// All its changes, each with its file.
    pub fn changes(&self) -> impl Iterator<Item = (Source, &Change)> {
        let files = self.files.iter();
        files.flat_map(|f| f.changes.iter().map(|c| (f.source, c)))
    }

    /// The operation's own changes, each with its file: all that say what it
    /// put in, took out or lost. A side effect was made of a task they keep.
    pub fn own(&self) -> impl Iterator<Item = (Source, &Change)> {
        self.changes().filter(|(_, c)| c.own)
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

/// Whether the file read as `now` is again as when it held the lines `then`,
/// but for changes that touch neither the texts `gone` nor the lines `held`
/// of `then`: it has no more lines of one of `gone`, and each task of `held`
/// stands, told from its twins as [`lineid::kept`] tells it.
fn shows<'a>(
    then: &'a [Arc<[u8]>],
    now: &'a [Line],
    gone: impl Iterator<Item = &'a [u8]> + Clone,
    held: impl Iterator<Item = Nr> + Clone,
) -> bool {
    let gone = gone.filter(is_task);
    // a last line without a newline, once blank, is none of the file
    let task = |nr: &Nr| then.get(nr.index()).is_some_and(|l| is_task(&&**l));
    let mut held = held.filter(task);
    // most writes that stand are told by the first line they put in
    let more_of = |text: &[u8]| {
        let then = then.iter().filter(|l| ***l == *text).count();
        now.iter().filter(|l| l.raw() == text).count() > then
    };
    if gone.clone().next().is_some_and(more_of) {
        return false;
    }
    let went = then.iter().map(|l| &**l).filter(is_task);
    let came = now.iter().map(Line::raw).filter(is_task);
    let (went, came) = past_same(went, came);
    let (went, came) = past_same(went.rev(), came.rev());
    let text = |nr: Nr| &*then[nr.index()];
    let asked = gone.clone().chain(held.clone().map(text));
    if !meet(went.clone().chain(came.clone()), asked) {
        return true;
    }
    let mut more: HashMap<_, isize> = gone.map(|l| (l, 0)).collect();
    for line in went {
        more.entry(line).and_modify(|n| *n -= 1);
    }
    for line in came {
        more.entry(line).and_modify(|n| *n += 1);
    }
    let kept = lineid::kept(then, now).lines;
    more.into_values().all(|n| n <= 0)
        && held.all(|nr| kept[nr.index()].is_some())
}

/// Whether the line `raw` is a task: a blank one that came or went changes
/// nothing.
fn is_task(raw: &&[u8]) -> bool {
    !Line::is_blank_text(raw)
}

/// The lines of `a` and of `b` from the first that differs.
fn past_same<'a, A, B>(mut a: A, mut b: B) -> (A, B)
where
    A: Iterator<Item = &'a [u8]> + Clone,
    B: Iterator<Item = &'a [u8]> + Clone,
{
    loop {
        let (mut rest, mut other) = (a.clone(), b.clone());
        if rest.next().is_none_or(|l| Some(l) != other.next()) {
            return (a, b);
        }
        (a, b) = (rest, other);
    }
}

/// Whether a text of `a` is one of `b`: only the fewer are sorted.
fn meet<'a>(
    a: impl Iterator<Item = &'a [u8]> + Clone,
    mut b: impl Iterator<Item = &'a [u8]> + Clone,
) -> bool {
    if a.clone().count() > b.clone().count() {
        return meet(b, a);
    }
    let mut few: Vec<_> = a.collect();
    few.sort_unstable();
    b.any(|l| few.binary_search(&l).is_ok())
}

/// A sorted list whose items are looked up in about its own order: each is
/// looked for where the one before it was found, and by a search elsewhere.
pub struct InOrder<'a, T> {
    all: &'a [T],
    next: usize,
}

impl<'a, T> InOrder<'a, T> {
    /// Looks into `all`, which is sorted by the key it is asked for.
    #[must_use]
    pub const fn new(all: &'a [T]) -> Self {
        Self { all, next: 0 }
    }

    /// The item whose key, as `of` gives it, is `key`.
    pub fn find<K: Ord>(
        &mut self,
        key: &K,
        of: impl Fn(&T) -> K,
    ) -> Option<&'a T> {
        let next = self.all.get(self.next).filter(|t| of(t) == *key);
        let (at, item) = if let Some(item) = next {
            (self.next, item)
        } else {
            let at = self.all.binary_search_by_key(key, of).ok()?;
            (at, self.all.get(at)?)
        };
        self.next = at + 1;
        Some(item)
    }
}

/// The changes of the write that one with `changes`, whose other file took
/// the lines `from` it, turned back, as its own record would hold them.
fn turned(mut changes: Vec<Change>, from: &[(Nr, Option<Nr>)]) -> Vec<Change> {
    let at = |c: &Change| (c.nr_after.is_none(), c.nr_after);
    // most are in that order, and the sort takes room for half of them
    if !changes.is_sorted_by_key(at) {
        changes.sort_by_key(at);
    }
    let turn = |c: Change| {
        let kind = match (c.nr_after, c.nr_before) {
            (None, _) => ChangeKind::Added,
            (_, None) => ChangeKind::Removed,
            _ if c.before.is_empty() => ChangeKind::Blanked,
            _ => ChangeKind::Changed,
        };
        let came = c.nr_before.and_then(|nr| {
            let at = from.binary_search_by_key(&nr, |&(nr, _)| nr).ok()?;
            from[at].1
        });
        Change {
            kind,
            before: c.after,
            after: c.before,
            nr_before: c.nr_after,
            nr_after: c.nr_before,
            own: c.own,
            over: c.over,
            from: came,
        }
    };
    changes.into_iter().map(turn).collect()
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

/// What [`UndoRecord::keep_back`] holds of a write that was turned back.
#[derive(Debug)]
pub enum Back {
    /// The files in the order that write wrote them, each with whether it
    /// ended without a newline before: the rest is in the record of the
    /// undo, so no line is held twice.
    Told(Vec<(Source, bool)>),
    /// That write's own record, as the undo did not give back the same lines.
    Held(UndoRecord),
}

/// One written file: all its lines before and after, and the lines the
/// operation staged.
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
        changes: Vec<Change>,
    ) -> Self {
        Self {
            source,
            pre,
            post,
            changes,
            elsewhere: Vec::new(),
            open_end: false,
            diff: OnceLock::new(),
        }
    }

    /// The lines of the other file it took, in order, each with its line
    /// here.
    fn moved(&self) -> Vec<(Nr, Option<Nr>)> {
        let moved = self.changes.iter();
        let mut moved: Vec<_> =
            moved.filter_map(|c| Some((c.from?, c.nr_after))).collect();
        moved.sort_unstable();
        moved
    }

    /// The changes of the lines read, in their order: those the step
    /// added stand last.
    #[must_use]
    pub fn read(&self) -> &[Change] {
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
            // equal lines pair one by one, which needs no diff
            let diff = (pre.lines != post.lines)
                .then(|| lineid::remap(&pre.lines, &post.lines));
            for (n, &i) in pre.at.iter().enumerate() {
                let to = diff.as_ref().map_or(Some(n), |diff| diff[n]);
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
    let mut skip: Vec<usize> = staged.flatten().map(Nr::index).collect();
    skip.sort_unstable();
    skip.dedup();
    let mut skip = skip.into_iter().peekable();
    let (at, lines) = (0..lines.len())
        .filter(|i| skip.next_if_eq(i).is_none())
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
    /// For a line a move brought from the other file, or that one went
    /// over there, the line it was there before the write: an undo or redo
    /// gives the line it puts back there the task this one is then, so its
    /// own record says the same of that line.
    pub from: Option<Nr>,
}

// A record holds one for each line of a large step.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Change>() == 64);

fn shared_lines(file: &File) -> Vec<Arc<[u8]>> {
    file.lines.iter().map(Line::shared).collect()
}

impl StagedFile {
    /// The record of this file, which was read as `before` and left as
    /// `after`. `own` are the rows of the step's own changes and `over`
    /// the rows it wrote over, each in order.
    pub(super) fn record(
        &self,
        [before, after]: [&Snapshot; 2],
        [own, over]: [&[usize]; 2],
    ) -> FileRecord {
        let at = self.positions();
        let (mut changes, mut elsewhere) = (Vec::new(), false);
        let other = self.source.pick(Source::Done, Source::Todo);
        let mut own = InOrder::new(own);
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
                own: own.find(&i, |&i| i).is_some(),
                // only a line written over is changed with its bytes
                over: kind == ChangeKind::Changed && row.as_read(),
                // a move is from the other file
                from: row.origin.and_then(|o| before.task(o)).map(Task::nr),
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
            changes,
        );
        if elsewhere {
            rec.elsewhere = shared_lines(before.file(other));
        }
        rec.open_end = self.last_has_no_eol;
        rec
    }
}

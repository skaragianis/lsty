//! The lines of one file as an operation stages them: each line of the
//! file as read, the lines added, and the order they will be written in.

use std::{
    cell::{Cell, OnceCell},
    collections::HashSet,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub(super) use crate::errs::LineRef;
use crate::{
    errs::{Nr, Source},
    fsio,
    list::{Snapshot, Task, TaskId},
    todotxt::{BOM, Eol, File, Line},
};

/// Where the text of a staged line comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Path {
    /// The line read, or what a rule made of it: a `dep:` that follows its
    /// id or is cut with it, an id lsty renews.
    Rule,
    /// One of lsty's own actions; its text is not checked for stamps.
    Action,
    /// Stamps a person typed as stamps (`prepend`, `replace`): each may
    /// change, as the op already read them.
    Head,
    /// A whole line a person typed: a stamp word typed is a stamp, but a
    /// word of the task's own text may not become one.
    Line,
    /// Text a person typed (`append`, `tag`, `due`, `untag`, `del`): no
    /// stamp may change.
    Text,
}

/// One line of a staged file.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the flags are independent facts about one line"
)]
pub(super) struct Row {
    /// The line number it had when read; `None` for an added line.
    pub(super) nr: Option<Nr>,
    /// The task it was when read; `None` for a blank or added line.
    pub(super) task: Option<TaskId>,
    /// For a line made by moving a task, the task as it was read.
    pub(super) origin: Option<TaskId>,
    /// The text as read, sharing the bytes of the line read; empty for
    /// an added line.
    pub(super) orig: Arc<[u8]>,
    /// The text now: the same bytes as `orig` until it is set.
    pub(super) raw: Arc<[u8]>,
    pub(super) eol: Eol,
    pub(super) path: Path,
    /// For an added line, the line it was inserted after. A file read
    /// holds at most `u32::MAX` bytes (`fsio` `read::MAX_LEN`), so its line
    /// numbers fit.
    pub(super) anchor: Option<u32>,
    pub(super) handle: Option<String>,
    /// Whether the caller wrote the handle with `id:` before it.
    pub(super) id_typed: bool,
    pub(super) added: bool,
    pub(super) blanked: bool,
    pub(super) moved: bool,
    pub(super) removed: bool,
    /// Whether the operation is about this row.
    primary: bool,
    /// The line `raw` parses to, once it is asked for; see [`Row::line`].
    parsed: OnceCell<Arc<Line>>,
    /// Where the row is written, as of the last fill and the inserts since
    /// (see [`StagedFile::fresh`]); it rides in the padding of the row.
    slot: Cell<Slot>,
}

#[cfg(test)]
thread_local! {
    /// How many times the text of a staged row was parsed, so that a test
    /// can hold a write to one parse per row.
    pub(super) static PARSED: Cell<usize> =
        const { Cell::new(0) };
    /// How many of those parses a row kept for the next reader.
    pub(super) static KEPT: Cell<usize> =
        const { Cell::new(0) };
    /// How many rows still held a parse when their file was sealed.
    pub(super) static HELD: Cell<usize> =
        const { Cell::new(0) };
    /// How many rows a pass over a whole file visited, so that a test can
    /// hold a write to a cost that does not grow with each question.
    pub(super) static SCANNED: Cell<usize> = const { Cell::new(0) };
}

/// Parses the text of a staged row (counted in tests as `PARSED`).
pub(super) fn parse(raw: &Arc<[u8]>) -> Line {
    #[cfg(test)]
    PARSED.with(|n| n.set(n.get() + 1));
    Line::parse_shared(raw)
}

/// What an operation did to one line, as far as undo cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// The text differs.
    Changed,
    /// The line is new.
    Added,
    /// The line is gone from the file.
    Removed,
    /// The line is empty and keeps its place.
    Blanked,
    /// The line has another line number.
    Moved,
}

impl Row {
    fn read(index: usize, line: &Line, task: Option<&Task>) -> Self {
        Self {
            nr: Nr::from_index(index),
            task: task.map(Task::task_id),
            origin: None,
            orig: line.shared(),
            raw: line.shared(),
            eol: line.eol,
            path: Path::Rule,
            anchor: None,
            handle: None,
            id_typed: false,
            added: false,
            blanked: false,
            moved: false,
            removed: false,
            primary: false,
            parsed: OnceCell::new(),
            slot: Cell::new(Slot::UNKNOWN),
        }
    }

    pub(super) fn added(
        raw: Arc<[u8]>,
        path: Path,
        anchor: Option<u32>,
    ) -> Self {
        Self {
            nr: None,
            task: None,
            origin: None,
            orig: Arc::default(),
            raw,
            eol: Eol::None,
            path,
            anchor,
            handle: None,
            id_typed: false,
            added: true,
            blanked: false,
            moved: false,
            removed: false,
            primary: false,
            parsed: OnceCell::new(),
            slot: Cell::new(Slot::UNKNOWN),
        }
    }

    /// Whether the operation is about this row.
    pub(super) const fn is_primary(&self) -> bool {
        self.primary
    }

    /// Sets whether the operation is about this row.
    pub(super) const fn set_primary(&mut self, on: bool) {
        self.primary = on;
    }

    /// The task the line was when read: for a line made by a move, the
    /// task that was moved, or the copy an interrupted move left. Its id
    /// and its place are the row's, its text may not be: see [`Row::reads`].
    pub(super) fn was(&self) -> Option<TaskId> {
        self.origin.or(self.task)
    }

    /// The tasks whose text was the line's when read: the one in its place,
    /// then the one a move brought onto it.
    pub(super) fn reads(&self) -> impl Iterator<Item = TaskId> + Clone {
        [self.task, self.origin].into_iter().flatten()
    }

    /// The line a text edit made of the row, or `None` when the row is
    /// removed, blank or not on the text path (its text is as read until
    /// something sets it).
    pub(super) fn edited_line(&self) -> Option<Arc<Line>> {
        let unedited = self.path <= Path::Action
            || self.removed
            || Line::is_blank_text(&self.raw);
        (!unedited).then(|| self.line())
    }

    /// The line the text now parses to, parsed once however many checks
    /// ask. A line that is not the parse of the text now (the text was set
    /// by another way) is parsed again and not kept, so it can cost a
    /// parse but never give a wrong answer.
    pub(super) fn line(&self) -> Arc<Line> {
        self.parsed.get_or_init(|| {
            #[cfg(test)]
            KEPT.with(|n| n.set(n.get() + 1));
            Arc::new(parse(&self.raw))
        });
        self.fresh()
            .map_or_else(|| Arc::new(parse(&self.raw)), Arc::clone)
    }

    /// [`Row::line`] as a line of its own, for a reader that keeps it: the
    /// kept parse when there is one, else a parse that is not kept.
    pub(super) fn owned_line(&self) -> Line {
        self.fresh()
            .map_or_else(|| parse(&self.raw), |kept| Line::clone(kept))
    }

    /// The kept parse, when it is the parse of the text now.
    fn fresh(&self) -> Option<&Arc<Line>> {
        let now = &raw const *self.raw;
        self.parsed
            .get()
            .filter(|kept| std::ptr::eq(kept.raw(), now))
    }

    /// Stages `line`, already parsed, as the text now.
    pub(super) fn set_line(&mut self, line: Line) {
        self.raw = line.shared();
        self.parsed = OnceCell::from(Arc::new(line));
    }

    /// Whether the text of a kept line is not the one read.
    pub(super) fn edited(&self) -> bool {
        !self.removed && !self.as_read()
    }

    /// Whether the text is the one read: the same bytes until it is set.
    pub(super) fn as_read(&self) -> bool {
        Arc::ptr_eq(&self.raw, &self.orig) || self.raw == self.orig
    }

    /// Whether the line was edited or removed.
    pub(super) fn changed(&self) -> bool {
        self.removed || self.edited()
    }

    /// Whether the line no longer holds a task: it is removed, or blank.
    pub(super) fn is_gone(&self) -> bool {
        self.removed || Line::is_blank_text(&self.raw)
    }

    /// The text after the change; a removed line has none.
    pub(super) fn after(&self) -> &[u8] {
        if self.removed { &[] } else { &self.raw }
    }

    /// The kind of change, or `None` when the line is as it was read.
    /// `nr` is its line number now; `over` tells whether the step wrote it
    /// over (see [`StagedFile::write_over`]), asked of a row as read only.
    pub(super) fn kind(
        &self,
        nr: Option<Nr>,
        over: impl FnOnce() -> bool,
    ) -> Option<ChangeKind> {
        if self.added {
            return Some(ChangeKind::Added);
        }
        if self.removed {
            return Some(ChangeKind::Removed);
        }
        if self.blanked && self.raw.is_empty() {
            return Some(ChangeKind::Blanked);
        }
        if !self.as_read() || over() {
            return Some(ChangeKind::Changed);
        }
        (self.moved && nr != self.nr).then_some(ChangeKind::Moved)
    }
}

/// The lines of one file, staged.
#[derive(Debug)]
pub(super) struct StagedFile {
    pub(super) source: Source,
    bom: bool,
    /// The ending a line without one gets: the first line's.
    newline: Eol,
    /// Whether the file as read ended without a newline.
    pub(super) last_has_no_eol: bool,
    /// The row an undo restores as the last one; the file then ends without
    /// a newline as it did before the write.
    reopen: Option<usize>,
    create: bool,
    /// The number of lines when read.
    orig_len: usize,
    /// Every row, in the order they were made.
    all: Vec<Row>,
    /// Indexes into `all`, in the order the lines will be written.
    order: Vec<usize>,
    /// Where the last added line went; reset with the state whenever a
    /// row leaves or moves in `order`.
    tail: Option<Tail>,
    /// Which staged file this is: no other of the process has had it.
    uid: u64,
    /// How many writes may have changed the lines; see
    /// [`StagedFile::state`].
    writes: u64,
    /// In tests, the index of each row written since the last
    /// `take_touched`.
    #[cfg(test)]
    touched: Vec<usize>,
    /// Rows holding a position below this are right; `usize::MAX`: all are.
    fresh: Cell<usize>,
    /// `(k, last)`, read only while some entry is behind: `k` inserts since
    /// the fill, each at or below the one
    /// before; entries at or past `last`, the latest one's place in the
    /// fill's numbering, are `k` further down.
    below: Cell<(usize, usize)>,
    /// Asks answered by a walk of `order` since the positions were cleared:
    /// the first few cost no pass over the rows, which a write that names
    /// one line never pays for.
    walked: Cell<u8>,
}

/// How many asks are answered by a walk of the order before the table is
/// made. `relocate` needs at least one: its first ask walks the order it has
/// just changed, so it does not forget the order a second time.
const WALKS: u8 = 3;
const _: () = assert!(WALKS >= 1);

/// Counts `rows` visited by a pass over a whole file (`SCANNED`).
pub(super) fn scanned(
    #[cfg_attr(
        not(test),
        expect(unused_variables, reason = "counted in tests")
    )]
    rows: usize,
) {
    #[cfg(test)]
    SCANNED.with(|n| n.set(n.get() + rows));
}

/// The state of a staged file, [`StagedFile::state`]: which file, and how
/// many writes it has had.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Mark(u64, u64);

/// A number no staged file of the process has had before.
fn new_uid() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The last line added after an original line, remembered so that the
/// next one added there does not look for the place again.
#[derive(Clone, Copy, Debug)]
struct Tail {
    /// The original line it was added after, as given.
    after: usize,
    /// Its position in `order` when it was added.
    at: usize,
}

/// A position in the written order, in four bytes: a line number does not
/// go further. A position at or past `u32::MAX - 1` is not held: it is
/// worked out again each time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot(u32);

impl Slot {
    /// Not worked out yet.
    const UNKNOWN: Self = Self(u32::MAX);
    /// Worked out: not written.
    const NONE: Self = Self(u32::MAX - 1);

    fn of(position: usize) -> Self {
        u32::try_from(position)
            .ok()
            .filter(|&p| p < Self::NONE.0)
            .map_or(Self::UNKNOWN, Self)
    }

    fn get(self) -> Option<usize> {
        (self.0 < Self::NONE.0).then_some(self.0 as usize)
    }
}

/// The position of every row in the written order, by row index.
pub(super) struct Positions<'a>(&'a [Row]);

impl Positions<'_> {
    /// The position of row `index`; `None` for a row that is not written.
    pub(super) fn get(&self, index: usize) -> Option<usize> {
        self.0.get(index).and_then(|row| row.slot.get().get())
    }
}

/// A file as it will be written, fixed once planning is over.
#[derive(Debug)]
pub(super) struct SealedFile {
    /// The bytes to write.
    pub(super) bytes: Vec<u8>,
    /// Whether they differ from the file as read.
    pub(super) changed: bool,
    /// Whether the file is written: it changed, or it is new.
    pub(super) writes: bool,
}

/// The rows of the file of `source` as read: out of line, so that its
/// loop, once per line, has the registers to itself.
#[inline(never)]
fn read_rows(source: Source, snap: &Snapshot) -> Vec<Row> {
    let lines = snap.file(source).lines.iter().enumerate();
    lines
        .map(|(i, line)| {
            let task = Nr::from_index(i).and_then(|nr| snap.at(source, nr));
            Row::read(i, line, task)
        })
        .collect()
}

impl StagedFile {
    pub(super) fn new(source: Source, snap: &Snapshot, create: bool) -> Self {
        let file: &File = snap.file(source);
        let all = read_rows(source, snap);
        let newline = match file.lines.first().map(|l| l.eol) {
            Some(Eol::CrLf) => Eol::CrLf,
            Some(Eol::Lf | Eol::None) | None => Eol::Lf,
        };
        Self {
            source,
            bom: file.bom,
            newline,
            last_has_no_eol: file
                .lines
                .last()
                .is_some_and(|l| l.eol == Eol::None),
            reopen: None,
            create,
            orig_len: file.lines.len(),
            order: (0..all.len()).collect(),
            tail: None,
            all,
            uid: new_uid(),
            writes: 0,
            #[cfg(test)]
            touched: Vec::new(),
            fresh: Cell::new(0),
            below: Cell::new((0, 0)),
            walked: Cell::new(0),
        }
    }

    /// The state the lines are in. It is new whenever they may have
    /// changed (each way to change them takes a new one, even a change
    /// that is undone later), and no other staged file has had it, so
    /// two equal states are the same bytes to write.
    pub(super) const fn state(&self) -> Mark {
        Mark(self.uid, self.writes)
    }

    /// How many writes the file has had.
    pub(super) const fn writes(&self) -> u64 {
        self.writes
    }

    /// The rows written since the last call, in tests.
    #[cfg(test)]
    pub(super) fn take_touched(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.touched)
    }

    /// Every row, in the order they were made.
    pub(super) fn rows(&self) -> &[Row] {
        &self.all
    }

    /// Indexes into [`StagedFile::rows`], in the order the lines will
    /// be written.
    pub(super) fn order(&self) -> &[usize] {
        &self.order
    }

    /// Notes that the step wrote row `index`. A row that holds the bytes
    /// it was read with is recorded too, so that it must stand for an
    /// undo or redo; a row given other bytes is changed already.
    pub(super) fn write_over(&mut self, index: usize) {
        // only a moved row is looked up among the rows written over
        self.all[index].moved = true;
    }

    /// Row `index`, to change: the write is counted.
    pub(super) fn row_mut(&mut self, index: usize) -> Option<&mut Row> {
        self.log(index);
        self.all.get_mut(index)
    }

    /// Row `index`, to name: naming a row changes nothing written.
    pub(super) fn row_named(&mut self, index: usize) -> Option<&mut Row> {
        self.all.get_mut(index)
    }

    /// Counts a write that changed row `index`; tests also keep the index.
    fn log(
        &mut self,
        #[cfg_attr(
            not(test),
            expect(unused_variables, reason = "kept in tests")
        )]
        index: usize,
    ) {
        self.writes += 1;
        #[cfg(test)]
        self.touched.push(index);
    }

    /// Drops the parses the rows kept. The text and the state stay.
    pub(super) fn forget_lines(&mut self) {
        for row in &mut self.all {
            row.parsed.take();
        }
    }

    /// Keeps a row apart from the order and says its index.
    pub(super) fn push_row(&mut self, row: Row) -> usize {
        self.log(self.all.len());
        self.all.push(row);
        self.all.len() - 1
    }

    /// Drops what was worked out from the order: the state and the insert
    /// cursor.
    fn forget_order(&mut self) {
        self.writes += 1;
        self.tail = None;
        self.all.iter().for_each(|row| row.slot.set(Slot::UNKNOWN));
        self.fresh.set(0);
        self.walked.set(0);
    }

    /// Makes `order`, indexes of rows, the written order.
    pub(super) fn set_order(&mut self, order: Vec<usize>) {
        self.forget_order();
        self.order = order;
    }

    /// Lets the file end without a newline when its last line is row `row`.
    pub(super) fn end_open_after(&mut self, row: usize) {
        self.writes += 1;
        self.reopen = Some(row);
    }

    pub(super) fn line_ref(&self, index: usize) -> LineRef {
        LineRef {
            source: self.source,
            index,
        }
    }

    /// The position of row `index` in the written order.
    pub(super) fn position(&self, index: usize) -> Option<usize> {
        let (k, last) = self.below.get();
        let slot = self.all.get(index).map(|row| row.slot.get());
        match slot.and_then(Slot::get) {
            Some(q) if q < self.fresh.get() => Some(q),
            Some(q) if k > 0 && q >= last => Some(q + k),
            _ if slot == Some(Slot::NONE) => None,
            _ if self.walked.get() < WALKS => {
                self.walked.set(self.walked.get() + 1);
                scanned(self.order.len());
                self.order.iter().rposition(|&o| o == index)
            }
            _ => self.positions().get(index),
        }
    }

    /// Where a line goes that follows original line `nr`; 0 is the top.
    fn after(&self, nr: usize) -> usize {
        nr.min(self.orig_len)
            .checked_sub(1)
            .and_then(|i| self.position(i))
            .map_or(0, |at| at + 1)
    }

    /// Adds a line after original line `after`, behind the lines already
    /// added there.
    pub(super) fn insert(
        &mut self,
        after: usize,
        raw: Arc<[u8]>,
        path: Path,
    ) -> usize {
        let first = self.all.len();
        self.hold(Row::added(raw, path, None));
        self.place(after, first).start
    }

    /// Takes in `row`, made with [`Row::added`], on no line until
    /// [`StagedFile::place`] puts it on one.
    pub(super) fn hold(&mut self, row: Row) {
        self.all.push(row);
    }

    /// As [`StagedFile::insert`], the rows held from index `first` on as one
    /// block: what goes below it moves once, however many they are. Their
    /// indexes.
    pub(super) fn place(
        &mut self,
        after: usize,
        first: usize,
    ) -> Range<usize> {
        let mut at = self.run_start(after);
        while let Some(&next) = self.order.get(at) {
            let row = &self.all[next];
            if !(row.added && row.anchor.is_some_and(|a| a as usize == after))
            {
                break;
            }
            at += 1;
        }
        let anchor = u32::try_from(after).ok();
        let new = first..self.all.len();
        for row in self.all.iter_mut().skip(first) {
            row.anchor = anchor;
            // one asked for before it stood has none
            row.slot.set(Slot::UNKNOWN);
        }
        self.order.splice(at..at, new.clone());
        for (at, index) in (at..).zip(new.clone()) {
            self.log(index);
            self.placed(after, at);
        }
        new
    }

    /// Notes that a line added after original line `after` went in at `at`.
    fn placed(&mut self, after: usize, at: usize) {
        self.tail = Some(Tail { after, at });
        let (k, last) = self.below.get();
        if self.fresh.get() == usize::MAX {
            self.below.set((1, at));
            self.fresh.set(at);
        } else if k > 0 && at >= last + k {
            self.below.set((k + 1, at - k));
        } else {
            self.below.set((0, 0));
            self.fresh.set(self.fresh.get().min(at));
        }
    }

    /// Where the lines added after original line `after` begin: for the
    /// anchor of the line added last, the place just behind it, which is
    /// where the walk over the lines added before would start from.
    fn run_start(&self, after: usize) -> usize {
        self.tail
            .filter(|t| t.after == after)
            .map_or_else(|| self.after(after), |t| t.at)
    }

    /// Adds a line at the end of the file, behind every line already
    /// there or added.
    pub(super) fn append(&mut self, raw: Arc<[u8]>, path: Path) -> usize {
        let index = self.all.len();
        self.log(index);
        self.all.push(Row::added(raw, path, None));
        self.order.push(index);
        if self.fresh.get() == usize::MAX {
            self.all[index].slot.set(Slot::of(self.order.len() - 1));
        }
        index
    }

    /// Moves `rows` together after original line `after` (past the end
    /// means the last original line). `after` must not name one of the
    /// rows, past the end included for the last row: the rows are taken
    /// out first, so they would go to the top.
    pub(super) fn relocate(&mut self, rows: &[usize], after: usize) {
        self.forget_order();
        let block: HashSet<usize> = rows.iter().copied().collect();
        self.order.retain(|i| !block.contains(i));
        let to = self.after(after);
        self.order.splice(to..to, rows.iter().copied());
        for &i in rows {
            self.all[i].moved = true;
        }
    }

    /// Removes the blank lines.
    pub(super) fn compact(&mut self) {
        self.forget_order();
        let all = &mut self.all;
        self.order.retain(|&i| {
            if !Line::is_blank_text(&all[i].raw) {
                return true;
            }
            all[i].removed = true;
            false
        });
    }

    /// The ending of the row written at `at`. A file that ended without a
    /// newline keeps doing so while its last line is still the last: a
    /// write that adds a line, or takes the last line away, ends the file
    /// with a newline. A line that had none gets one that reads back as no
    /// part of its text: a carriage return it ends with stays its own.
    fn ending(&self, at: usize, row: &Row, keeps_open_end: bool) -> Eol {
        if at + 1 == self.order.len() && keeps_open_end {
            Eol::None
        } else if row.eol == Eol::None {
            if row.raw.ends_with(b"\r") {
                Eol::CrLf
            } else {
                self.newline
            }
        } else {
            row.eol
        }
    }

    /// The position of every row in the written order, by row index;
    /// `None` for a row that is not written. The rows from the first the
    /// inserts since the last fill moved are filled again.
    pub(super) fn positions(&self) -> Positions<'_> {
        if self.fresh.get() != usize::MAX {
            self.fill();
        }
        Positions(&self.all)
    }

    /// Writes the position of each row from `fresh` on.
    fn fill(&self) {
        if self.fresh.get() == 0 {
            // a row the order lacks is none, so that asking for it costs no
            // pass
            self.all.iter().for_each(|row| row.slot.set(Slot::NONE));
        }
        let rows = self.order.iter().enumerate().skip(self.fresh.get());
        for (pos, &i) in rows.inspect(|_| scanned(1)) {
            self.all[i].slot.set(Slot::of(pos));
        }
        self.fresh.set(usize::MAX);
    }

    /// How many rows hold a position.
    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        let held = self.all.iter().filter(|r| r.slot.get().get().is_some());
        held.count()
    }

    /// Fixes the bytes to write, once planning is over.
    pub(super) fn seal(&self) -> SealedFile {
        #[cfg(test)]
        HELD.with(|n| {
            let held = self.all.iter().filter(|r| r.parsed.get().is_some());
            n.set(n.get() + held.count());
        });
        let bytes = self.build();
        let changed = !self.reads_as_read(&bytes);
        SealedFile {
            bytes,
            changed,
            writes: self.create || changed,
        }
    }

    /// Whether `bytes` are the file as it was read: its byte order mark,
    /// then the text and ending of each line read, in the order read.
    pub(super) fn reads_as_read(&self, bytes: &[u8]) -> bool {
        let rows = self.all.iter().take(self.orig_len);
        let lines = rows.map(|row| (&*row.orig, row.eol.as_bytes()));
        fsio::reads_as(bytes, if self.bom { &BOM } else { &[] }, lines)
    }

    /// Whether the last line written ends without a newline.
    fn keeps_open_end(&self) -> bool {
        // the file still ends as it did: with the line that had no newline,
        // and with no line added
        let as_read = self.last_has_no_eol
            && self.order.last().is_some_and(|&i| i + 1 == self.orig_len)
            && !self.order.iter().any(|&i| self.all[i].added);
        as_read || self.reopen.is_some_and(|r| self.order.last() == Some(&r))
    }

    pub(super) fn build(&self) -> Vec<u8> {
        let mut out = if self.bom { BOM.to_vec() } else { Vec::new() };
        let keeps_open_end = self.keeps_open_end();
        for (at, &i) in self.order.iter().enumerate() {
            let row = &self.all[i];
            out.extend_from_slice(&row.raw);
            out.extend_from_slice(
                self.ending(at, row, keeps_open_end).as_bytes(),
            );
        }
        out
    }

    /// The file that [`StagedFile::seal`]'s bytes parse to. A line whose
    /// text is that of a line `snap` holds (the row as read, or the task
    /// a moved line was) is that line again; only the other lines are
    /// parsed. Should a written line not read back as itself, the bytes
    /// are parsed whole.
    pub(super) fn after_file(&self, snap: &Snapshot) -> File {
        let keeps_open_end = self.keeps_open_end();
        let read = snap.file(self.source);
        let mut lines = Vec::with_capacity(self.order.len());
        for (at, &i) in self.order.iter().enumerate() {
            let row = &self.all[i];
            let eol = self.ending(at, row, keeps_open_end);
            if !reads_back(&row.raw, eol) {
                return File::parse(&self.build());
            }
            let known = match row.origin {
                Some(origin) => snap.task(origin).map(|task| snap.line(task)),
                None => row.nr.and_then(|nr| read.line(nr)),
            };
            let mut line = match known {
                Some(line) if line.raw() == &*row.raw => line.clone(),
                Some(_) | None => row.owned_line(),
            };
            line.eol = eol;
            lines.push(line);
        }
        let file = File {
            lines,
            bom: self.bom,
        };
        debug_assert_eq!(
            file,
            File::parse(&self.build()),
            "after list of {:?}",
            self.build()
        );
        file
    }

    /// Whether a line that was read, and is not primary, has another
    /// number.
    pub(super) fn shifted(&self) -> bool {
        self.order.iter().enumerate().any(|(at, &i)| {
            let row = &self.all[i];
            row.task.is_some()
                && !row.is_primary()
                && Nr::from_index(at) != row.nr
        })
    }
}

/// Whether `raw`, written with `eol`, parses back to one line with that
/// text and ending. A line that starts with a byte order mark is left
/// to the whole parse, which takes a leading one for the file's.
fn reads_back(raw: &[u8], eol: Eol) -> bool {
    let whole = match eol {
        Eol::None => !raw.is_empty(),
        Eol::Lf => raw.last() != Some(&b'\r'),
        Eol::CrLf => true,
    };
    whole && !raw.contains(&b'\n') && !raw.starts_with(&BOM)
}

#[cfg(test)]
#[test]
fn slot_holds_only_positions_below_none() {
    let max = u32::MAX as usize;
    assert_eq!(Slot::of(max - 1), Slot::UNKNOWN);
    assert_eq!(Slot::of(max), Slot::UNKNOWN);
    assert_eq!(Slot::of(max - 2).get(), Some(max - 2));
}

/// Every row of the list is held at once: a field more is paid per line.
/// Counted where a pointer has 64 bits; the size is another elsewhere.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Row>() == 112);

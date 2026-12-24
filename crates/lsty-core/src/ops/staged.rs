//! The lines of one file as an operation stages them: each line of the
//! file as read, the lines added, and the order they will be written in.

use std::{
    cell::OnceCell,
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub(super) use crate::errs::LineRef;
use crate::{
    errs::{Nr, Source},
    list::{Snapshot, Task, TaskId},
    todotxt::{BOM, Eol, File, Line},
};

/// Where the text of a staged line comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Path {
    /// One of lsty's own actions; its text is not checked for stamps.
    Action,
    /// Text a person typed that may give the dates: the done mark and the
    /// `id` must be left alone, the dates are text.
    Typed,
    /// Text a person typed; stamps must be left alone.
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
    /// The line `raw` parses to, once it is asked for; see [`Row::line`].
    parsed: OnceCell<Arc<Line>>,
}

#[cfg(test)]
thread_local! {
    /// How many times the text of a staged row was parsed, so that a test
    /// can hold a write to one parse per row.
    pub(super) static PARSED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// How many of those parses a row kept for the next reader.
    pub(super) static KEPT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// How many rows still held a parse when their file was sealed.
    pub(super) static HELD: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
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
            path: Path::Action,
            anchor: None,
            handle: None,
            id_typed: false,
            added: false,
            blanked: false,
            moved: false,
            removed: false,
            parsed: OnceCell::new(),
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
            parsed: OnceCell::new(),
        }
    }

    /// The task the line was when read: for a line made by a move, the
    /// task that was moved.
    pub(super) fn was(&self) -> Option<TaskId> {
        self.origin.or(self.task)
    }

    /// The line a text edit made of the row, or `None` when the row is
    /// removed, blank or not on the text path (its text is as read until
    /// something sets it).
    pub(super) fn edited_line(&self) -> Option<Arc<Line>> {
        let unedited = self.path == Path::Action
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

    /// Whether a move wrote the line of another task over this row.
    pub(super) fn replaced(&self) -> bool {
        self.origin.is_some_and(|moved| Some(moved) != self.task)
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
    /// `nr` is its line number now.
    pub(super) fn kind(&self, nr: Option<Nr>) -> Option<ChangeKind> {
        if self.added && self.removed {
            return None;
        }
        if self.added {
            return Some(ChangeKind::Added);
        }
        if self.removed {
            return Some(ChangeKind::Removed);
        }
        if self.blanked && self.raw.is_empty() {
            return Some(ChangeKind::Blanked);
        }
        if self.raw != self.orig {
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
    /// The state the lines are in; see [`StagedFile::state`].
    state: u64,
}

/// A number no staged file of the process has been in before.
fn new_state() -> u64 {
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

impl StagedFile {
    pub(super) fn new(source: Source, snap: &Snapshot, create: bool) -> Self {
        let file: &File = snap.file(source);
        let all: Vec<Row> = file
            .lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let task =
                    Nr::from_index(i).and_then(|nr| snap.at(source, nr));
                Row::read(i, line, task)
            })
            .collect();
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
            state: new_state(),
        }
    }

    /// The state the lines are in. It is new whenever they may have
    /// changed (each way to change them takes a new one, even a change
    /// that is undone later), and no other staged file has had it, so
    /// two equal states are the same bytes to write.
    pub(super) const fn state(&self) -> u64 {
        self.state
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

    /// Every row, to change.
    pub(super) fn rows_mut(&mut self) -> &mut [Row] {
        self.state = new_state();
        &mut self.all
    }

    /// Drops the parses the rows kept. The text and the state stay.
    pub(super) fn forget_lines(&mut self) {
        for row in &mut self.all {
            row.parsed.take();
        }
    }

    /// Keeps a row apart from the order and says its index.
    pub(super) fn push_row(&mut self, row: Row) -> usize {
        self.state = new_state();
        self.all.push(row);
        self.all.len() - 1
    }

    /// Drops what was worked out from the order: the state and the insert
    /// cursor.
    fn forget_order(&mut self) {
        self.state = new_state();
        self.tail = None;
    }

    /// Makes `order`, indexes of rows, the written order.
    pub(super) fn set_order(&mut self, order: Vec<usize>) {
        self.forget_order();
        self.order = order;
    }

    /// Lets the file end without a newline when its last line is row `row`.
    pub(super) fn end_open_after(&mut self, row: usize) {
        self.state = new_state();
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
        self.order.iter().rposition(|&i| i == index)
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
        self.state = new_state();
        let mut at = self.run_start(after);
        while let Some(&next) = self.order.get(at) {
            let row = &self.all[next];
            if !(row.added && row.anchor.is_some_and(|a| a as usize == after))
            {
                break;
            }
            at += 1;
        }
        let index = self.all.len();
        self.all
            .push(Row::added(raw, path, u32::try_from(after).ok()));
        self.order.insert(at, index);
        self.tail = Some(Tail { after, at });
        index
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
        self.state = new_state();
        let index = self.all.len();
        self.all.push(Row::added(raw, path, None));
        self.order.push(index);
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
    /// with a newline.
    fn ending(&self, at: usize, row: &Row, keeps_open_end: bool) -> Eol {
        if at + 1 == self.order.len() && keeps_open_end {
            Eol::None
        } else if row.eol == Eol::None {
            self.newline
        } else {
            row.eol
        }
    }

    /// The position of every row in the written order, by row index;
    /// `None` for a row that is not written.
    pub(super) fn positions(&self) -> Vec<Option<usize>> {
        let mut at = vec![None; self.all.len()];
        for (pos, &i) in self.order.iter().enumerate() {
            if let Some(slot) = at.get_mut(i) {
                *slot = Some(pos);
            }
        }
        at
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
    fn reads_as_read(&self, bytes: &[u8]) -> bool {
        let mut rest = bytes;
        if self.bom {
            let Some(after) = rest.strip_prefix(&BOM) else {
                return false;
            };
            rest = after;
        }
        for row in self.all.iter().take(self.orig_len) {
            let Some(after) = rest
                .strip_prefix(&*row.orig)
                .and_then(|r| r.strip_prefix(row.eol.as_bytes()))
            else {
                return false;
            };
            rest = after;
        }
        rest.is_empty()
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

    fn build(&self) -> Vec<u8> {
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

    /// Whether a line that was read has another number, apart from the
    /// rows in `skip`.
    pub(super) fn shifted(&self, skip: &HashSet<usize>) -> bool {
        self.order.iter().enumerate().any(|(at, &i)| {
            let row = &self.all[i];
            row.task.is_some()
                && !skip.contains(&i)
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

/// Every row of the list is held at once: a field more is paid per line.
/// Counted where a pointer has 64 bits; the size is another elsewhere.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Row>() == 112);

//! Undo and redo: put back what a record says an operation wrote, but
//! only when every line it wrote still stands as it left it.
//!
//! The check takes the file as the operation left it for the reading an
//! action is aimed from, and covers both files: one line that changed,
//! moved or went refuses the whole undo, and nothing is written. A line
//! that was taken away is put back whatever became of its neighbours. The
//! rule layer does not run, since an undo restores what was there, but for
//! the check of loops; the ids it puts back are checked against those another
//! writer gave out.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::RangeInclusive,
    sync::Arc,
};

use super::{
    env::Env,
    landing::kept_in,
    result::Outcome,
    run::{Rules, run_with},
    staged::{ChangeKind, LineRef, Path, Row, StagedFile},
    tx::Tx,
    undo::{Change, FileRecord, UndoRecord},
};
use crate::{
    errs::{Clause, Code, Error, Fixed, Msg, Nr, Result, Source, Way},
    lineid,
    list::{Snapshot, TaskId},
    todotxt::{Line, raw_id, share},
};

/// Reverts `rec`, or refuses when a line it wrote no longer stands.
///
/// # Errors
///
/// `expect_mismatch` when one no longer stands, and whatever locking,
/// reading or writing the files fails with.
pub fn undo(env: &Env<'_>, rec: &UndoRecord) -> Result<Outcome> {
    apply(env, rec, Way::Undo)
}

/// Reverts `rec`, the record of an undo, the same way.
///
/// # Errors
///
/// As for [`undo`], with `can't redo` in the message.
pub fn redo(env: &Env<'_>, rec: &UndoRecord) -> Result<Outcome> {
    apply(env, rec, Way::Redo)
}

/// Whether an undo or redo of `rec` from the reading `snap` would put it
/// back: every line it wrote still stands there as it left it.
#[must_use]
pub fn lands(rec: &UndoRecord, snap: &Snapshot) -> bool {
    rec.files.iter().all(|f| {
        let now = &snap.file(f.source).lines;
        let kept = kept_in(f.post(), now).map(|k| k.lines);
        !rec.stale(f, now, kept.as_deref())
    })
}

impl UndoRecord {
    /// Whether `file`, one of its files, no longer stands in `now` as
    /// [`FileRecord::stale`] asks. A write that stopped may have been given
    /// up, so it stands only where every line is as it left it.
    fn stale(
        &self,
        file: &FileRecord,
        now: &[Line],
        kept: Option<&[Option<usize>]>,
    ) -> bool {
        (self.stopped && kept.is_some()) || file.stale(now, kept)
    }
}

impl FileRecord {
    /// Where each line of `pre` is in `post`, or `None`. The lines the
    /// operation staged are followed by number; the others by a diff.
    #[must_use]
    pub fn pre_to_post(&self) -> Vec<Option<usize>> {
        let mut map = self.diff_pre_to_post();
        for change in &self.changes {
            let Some(before) = change.nr_before else {
                continue;
            };
            if let Some(slot) = map.get_mut(before.index()) {
                *slot = change.nr_after.map(Nr::index);
            }
        }
        map
    }

    /// Whether a line an undo of this file writes on no longer stands in
    /// `now` as the record left it, or the lines a move crossed no longer
    /// stand side by side. `kept` is where the lines of `post` stand in
    /// `now`, `None` when they are the same lines.
    fn stale(&self, now: &[Line], kept: Option<&[Option<usize>]>) -> bool {
        let Some(kept) = kept else {
            return false;
        };
        let held = |line: usize| kept.get(line).copied().flatten();
        let gone = self.changes.iter().any(|c| {
            must_hold(c.kind)
                && c.nr_after.and_then(|nr| held(nr.index())).is_none()
        });
        let Some(lines) = self.crossed().filter(|_| !gone) else {
            return gone;
        };
        let post = self.post();
        let rows: Option<Vec<usize>> = lines
            .filter(|&i| post.get(i).is_some_and(|l| !Line::is_blank_text(l)))
            .map(held)
            .collect();
        let Some(rows) = rows else {
            return true;
        };
        let Some((&from, &to)) = rows.first().zip(rows.last()) else {
            return false;
        };
        let tasks = now[from..=to].iter();
        tasks.filter(|l| !Line::is_blank_text(l.raw())).count() != rows.len()
    }

    /// The lines of the record from the first to the last that a move left
    /// or took. They must all go back, so none can have gone.
    fn crossed(&self) -> Option<RangeInclusive<usize>> {
        let moved = self.changes.iter();
        let ends = moved
            .filter(|c| c.kind == ChangeKind::Moved)
            .flat_map(|c| [c.nr_before, c.nr_after])
            .flatten()
            .map(Nr::index);
        Some(ends.clone().min()?..=ends.max()?)
    }
}

/// The refusal `e` of an undo or a redo: one for a loop says which.
fn told_as(e: Error, way: Way) -> Error {
    if e.code() == Code::Cycle {
        e.led_by(Clause::Way(way, false))
    } else {
        e
    }
}

fn apply(env: &Env<'_>, rec: &UndoRecord, way: Way) -> Result<Outcome> {
    let refused = || {
        let said = Msg::from(Clause::Way(way, false))
            .with(Clause::Said(Fixed::ListChanged));
        Error::new(Code::ExpectMismatch, said)
    };
    let out = run_with(env, &rec.action, true, Rules::Skip, |tx| {
        let mut plans: Vec<Plan<'_>> =
            rec.files.iter().map(|f| Plan::new(tx, f)).collect();
        if plans.iter().any(|p| {
            let now = &tx.snap.file(p.rec.source).lines;
            rec.stale(p.rec, now, p.kept.as_deref())
        }) {
            return Err(refused());
        }
        let mut changes = rec.files.iter().flat_map(|f| &f.changes);
        if changes.any(|c| c.from.is_some()) {
            moved_from(tx, &mut plans);
        }
        let mut own = Vec::new();
        for plan in &plans {
            let source = plan.rec.source;
            let mut over = Vec::new();
            let rows = plan.revert(tx.file_mut(source), &mut over);
            tx.write_over(
                over.into_iter().map(|index| LineRef { source, index }),
            );
            own.extend(
                rows.into_iter().map(|index| LineRef { source, index }),
            );
        }
        for at in &own {
            if let Some(row) = tx.file_mut(at.source).row_named(at.index) {
                row.path = Path::Action;
            }
        }
        tx.own = Some(own);
        tx.dest = Some(returned_to(tx));
        if let Some(id) = tx.retaken(&plans) {
            return Err(refused().with_hint(tx.held_by(&id)));
        }
        Ok(())
    })
    .map_err(|e| told_as(e, way))?;
    // A line the record wrote stands, but one it moved or blanked went:
    // putting it back changes nothing, which is no undo.
    if !out.no_op() {
        return Ok(out);
    }
    env.give_back(out.into_after());
    Err(refused())
}

impl Tx {
    /// A line's own id the undo gives back on the rows it put back text on
    /// that it makes shared: on at most one line before the operation (for
    /// a redo, the undo) and on several after, another writer having put it
    /// on a line since. An id shared before is given back as it was.
    fn retaken(&self, plans: &[Plan<'_>]) -> Option<Vec<u8>> {
        if unchanged(&self.snap, plans) {
            return None;
        }
        // the ids of the lines put back that the step did not read there,
        // and that the list read on a line: two lines put back with one
        // were two before the step, so only a line read can make it shared
        let mut given: Vec<&[u8]> = self
            .edited_rows()
            .filter_map(|(_, row)| {
                let had = row.task.and_then(|t| self.snap.task(t));
                let had = had.and_then(|t| self.snap.id_text(t));
                raw_id(&row.raw).filter(|&id| had != Some(id))
            })
            .filter(|id| self.snap.tasks_with_id(id).next().is_some())
            .collect();
        given.sort_unstable();
        // on a line now: those read with it that stay as read, and the run
        // of lines put back with it; a line put back that keeps the id it
        // was read with held it before the step too, so `then` counts it
        let as_read = |id| {
            let read = self.snap.tasks_with_id(id);
            read.filter(|t| {
                self.row_at(t.line_ref()).is_some_and(|r| !r.changed())
            })
            .count()
        };
        let shared: Vec<&[u8]> = given
            .chunk_by(|a, b| a == b)
            .filter_map(|run| Some((*run.first()?, run.len())))
            .filter(|&(id, n)| as_read(id) + n > 1)
            .map(|(id, _)| id)
            .collect();
        // A file whose lines the record did not keep held none of them.
        let then = [Source::Todo, Source::Done]
            .into_iter()
            .filter_map(|source| before(plans, source))
            .flatten();
        let then = held(&shared, then);
        let lost = shared.into_iter().zip(then).find(|&(_, n)| n <= 1);
        lost.map(|(id, _)| id.to_vec())
    }
}

/// How many lines of `lines` hold each of `ids`, sorted, counted up to
/// two: one pass, which stops at a second holder of each.
fn held<'a>(
    ids: &[&[u8]],
    lines: impl Iterator<Item = &'a Bytes>,
) -> Vec<usize> {
    let at = |id: &[u8]| ids.binary_search(&id).ok();
    let mut held = vec![0_usize; ids.len()];
    let mut left = ids.len();
    for line in lines {
        if left == 0 {
            break;
        }
        // only a line with a word `id:` of one of them is read as a line
        let mut words = line.split(|&b| b == b' ' || b == b'\t');
        if !words.any(|w| w.strip_prefix(b"id:").and_then(at).is_some()) {
            continue;
        }
        if let Some(i) = raw_id(line).and_then(at) {
            held[i] += 1;
            left -= usize::from(held[i] == 2);
        }
    }
    held
}

/// Whether the list is as the operation left it: no file it wrote changed
/// since, and the other file is as the record kept it, or empty.
fn unchanged(snap: &Snapshot, plans: &[Plan<'_>]) -> bool {
    [Source::Todo, Source::Done].into_iter().all(|source| {
        if let Some(plan) = plans.iter().find(|p| p.rec.source == source) {
            return plan.kept.is_none();
        }
        let then = before(plans, source).unwrap_or_default();
        let now = &snap.file(source).lines;
        then.len() == now.len()
            && then.iter().zip(now).all(|(t, l)| **t == *l.raw())
    })
}

/// The lines of the file `source` before the operation: those it wrote
/// over, or those of the other file the record kept; `None` when it kept
/// none.
fn before<'p>(plans: &'p [Plan<'_>], source: Source) -> Option<&'p [Bytes]> {
    let written = plans.iter().find(|p| p.rec.source == source);
    written.map(|p| p.rec.pre()).or_else(|| {
        let mut kept = plans.iter().map(|p| p.rec.elsewhere.as_slice());
        kept.find(|lines| !lines.is_empty())
    })
}

/// Gives each plan the tasks the lines a move took from its file are now:
/// the line it puts back is that task as the undo or redo reads it.
#[cold]
#[inline(never)]
fn moved_from(tx: &Tx, plans: &mut [Plan<'_>]) {
    let mut given = Vec::new();
    for plan in &*plans {
        let file = tx.file(plan.rec.source);
        for change in &plan.rec.changes {
            let Some(from) = change.from else {
                continue;
            };
            let row = plan.row_index(change).and_then(|i| file.rows().get(i));
            if let Some(task) = row.and_then(|r| r.task) {
                let other = plan.rec.source.pick(Source::Done, Source::Todo);
                given.push((other, from.index(), task));
            }
        }
    }
    for plan in plans {
        let source = plan.rec.source;
        let mine = given.iter().filter(|g| g.0 == source);
        plan.from = mine.map(|&(_, line, task)| (line, task)).collect();
        plan.from.sort_unstable_by_key(|&(line, _)| line);
    }
}

/// A line's bytes, shared with the list it was read in.
type Bytes = Arc<[u8]>;

/// The file that lines were put back into: the first with a line that
/// was empty and is not any more. The todo file when there is none.
fn returned_to(tx: &Tx) -> Source {
    [Source::Todo, Source::Done]
        .into_iter()
        .find(|&source| {
            tx.file(source).rows().iter().any(|row| {
                row.orig.is_empty() && !row.raw.is_empty() && !row.removed
            })
        })
        .unwrap_or(Source::Todo)
}

/// The revert of one file of a record.
struct Plan<'a> {
    rec: &'a FileRecord,
    /// For each line the record wrote, its row now, for a line that is
    /// only a position: the row of a line that moved, too.
    at: Vec<Option<usize>>,
    /// For each line the record wrote, its row now for an action aimed at
    /// it. `None` when the file is as the record left it.
    kept: Option<Vec<Option<usize>>>,
    /// For each row, the line of the record's `pre` it is.
    pre_of: Vec<Option<usize>>,
    /// The lines of `pre` a move took to the other file, sorted, each with
    /// the task the line it became is now ([`moved_from`]).
    from: Vec<(usize, TaskId)>,
}

impl<'a> Plan<'a> {
    fn new(tx: &Tx, rec: &'a FileRecord) -> Self {
        let now = &tx.snap.file(rec.source).lines;
        let kept = kept_in(rec.post(), now).map(|k| k.lines);
        let at = if kept.is_some() {
            lineid::remap(rec.post(), now)
        } else {
            (0..now.len()).map(Some).collect()
        };
        let mut pre_of = vec![None; now.len()];
        for (pre, post) in rec.pre_to_post().into_iter().enumerate() {
            let row = post.and_then(|p| at.get(p).copied().flatten());
            if let Some(slot) = row.and_then(|r| pre_of.get_mut(r)) {
                *slot = Some(pre);
            }
        }
        Self {
            rec,
            at,
            kept,
            pre_of,
            from: Vec::new(),
        }
    }

    /// The row the change wrote, or `None` when it is gone.
    fn row_index(&self, change: &Change) -> Option<usize> {
        let line = change.nr_after?.index();
        self.at.get(line).copied().flatten()
    }

    /// Puts the lines a move crossed back in their old order, in the places
    /// they stand in. A blank line put among them from outside stays.
    fn order_moved(&self, order: &mut [usize]) {
        let Some(lines) = self.rec.crossed() else {
            return;
        };
        let rows: HashSet<usize> = lines
            .filter_map(|line| self.at.get(line).copied().flatten())
            .collect();
        let slots: Vec<usize> = (0..order.len())
            .filter(|&s| rows.contains(&order[s]))
            .collect();
        let mut back: Vec<usize> = slots.iter().map(|&s| order[s]).collect();
        back.sort_by_key(|&row| self.pre_of.get(row).copied().flatten());
        for (slot, row) in slots.into_iter().zip(back) {
            order[slot] = row;
        }
    }

    /// Reverts the file. Gives the rows of the changes that were the
    /// operation's own, and puts the rows it wrote over in `over`.
    fn revert(
        &self,
        file: &mut StagedFile,
        over: &mut Vec<usize>,
    ) -> Vec<usize> {
        let (mut back, mut own) = (Vec::new(), Vec::new());
        for change in &self.rec.changes {
            let row = self.revert_change(file, change, &mut back);
            if let Some(row) = row.filter(|_| !self.from.is_empty()) {
                self.give_origin(file, change, row);
            }
            own.extend(row.filter(|_| change.own));
            // a line the step wrote with its own bytes is written so again
            over.extend(row.filter(|_| change.over));
        }
        back.sort_by_key(|c| c.nr_before.map(Nr::get));
        // The rows the changes took out leave the order in one pass.
        let mut kept: Vec<usize> = file
            .order()
            .iter()
            .copied()
            .filter(|&i| !file.rows()[i].removed)
            .collect();
        self.order_moved(&mut kept);
        let mut places = Places::new(&kept, &self.pre_of);
        for change in back {
            let Some(line) = change.nr_before.map(Nr::index) else {
                continue;
            };
            let text = share(&change.before);
            let row = file.push_row(Row::added(text, Path::Rule, None));
            if !self.from.is_empty() {
                self.give_origin(file, change, row);
            }
            places.put(row, line);
            own.extend(change.own.then_some(row));
        }
        let mut order = places.order(&kept);
        let last = self.rec.pre().len().checked_sub(1);
        let last_row = last.and_then(|l| places.known.get(&l).copied());
        self.trim_done_end(file, &mut order);
        file.set_order(order);
        if self.rec.open_end
            && let Some(row) = last_row
        {
            file.end_open_after(row);
        }
        own
    }

    /// Makes `row`, which `change` put back, the task a move made of its
    /// line, when one did: so a line put back as it was read is no write
    /// that leaves a loop.
    #[cold]
    #[inline(never)]
    fn give_origin(&self, file: &mut StagedFile, change: &Change, row: usize) {
        let line = change.nr_before.map(Nr::index);
        let at = |line| self.from.binary_search_by_key(&line, |&(l, _)| l);
        let task = line.and_then(|line| at(line).ok()).map(|i| self.from[i].1);
        if let Some((row, task)) = file.row_named(row).zip(task) {
            row.origin = Some(task);
        }
    }

    /// Takes the lines the operation added off the end of the done file
    /// when they are still its end, so nothing but them goes; a line
    /// appended after them keeps them blank in their place.
    fn trim_done_end(&self, file: &mut StagedFile, order: &mut Vec<usize>) {
        if file.source != Source::Done {
            return;
        }
        let mut added = vec![false; file.rows().len()];
        for c in &self.rec.changes {
            if c.kind == ChangeKind::Added
                && let Some(slot) =
                    self.row_index(c).and_then(|i| added.get_mut(i))
            {
                *slot = true;
            }
        }
        while let Some(&last) = order.last() {
            if !added.get(last).copied().unwrap_or(false) {
                break;
            }
            order.pop();
            if let Some(row) = file.row_mut(last) {
                row.removed = true;
            }
        }
    }

    /// Reverts one change, or notes the line it has to put back, which has
    /// no blank line left to go into. Gives the row it took back.
    fn revert_change<'c>(
        &self,
        file: &mut StagedFile,
        change: &'c Change,
        back: &mut Vec<&'c Change>,
    ) -> Option<usize> {
        let row = self.row_index(change);
        match (change.kind, row) {
            (ChangeKind::Changed, Some(i)) => {
                set_text(file, i, &change.before);
                return Some(i);
            }
            (ChangeKind::Added, Some(i)) => {
                unadd(file, i, self.kept.is_none());
                return Some(i);
            }
            (ChangeKind::Moved, Some(i)) => {
                if let Some(row) = file.row_mut(i) {
                    row.moved = true;
                }
                return Some(i);
            }
            (ChangeKind::Blanked | ChangeKind::Removed, _) => {
                let row = row.filter(|&i| file.rows()[i].raw.is_empty());
                if let Some(i) = row {
                    set_text(file, i, &change.before);
                    return Some(i);
                }
                back.push(change);
            }
            (
                ChangeKind::Changed | ChangeKind::Added | ChangeKind::Moved,
                None,
            ) => {}
        }
        None
    }
}

/// Where the lines put back go: each after the nearest line that stood
/// before it, or at the top.
struct Places {
    /// The rows in the order, by the line of the record they are.
    known: BTreeMap<usize, usize>,
    /// The rows put after a row, in the order they were put.
    after: HashMap<usize, Vec<usize>>,
    /// The rows put at the top, in the order they were put.
    top: Vec<usize>,
}

impl Places {
    fn new(order: &[usize], pre_of: &[Option<usize>]) -> Self {
        let known = order
            .iter()
            .filter_map(|&row| {
                Some((pre_of.get(row).copied().flatten()?, row))
            })
            .collect();
        Self {
            known,
            after: HashMap::new(),
            top: Vec::new(),
        }
    }

    fn put(&mut self, row: usize, line: usize) {
        match self.known.range(..line).next_back() {
            Some((_, &anchor)) => {
                self.after.entry(anchor).or_default().push(row);
            }
            None => self.top.push(row),
        }
        self.known.insert(line, row);
    }

    /// The order with every row put back in its place. A row put later
    /// stands before one put earlier after the same row.
    fn order(&self, rows: &[usize]) -> Vec<usize> {
        let mut out = Vec::with_capacity(rows.len() + self.top.len());
        for &unit in self.top.iter().rev().chain(rows) {
            self.emit(unit, &mut out);
        }
        out
    }

    /// Writes `row`, then the rows put after it, each with its own.
    fn emit(&self, row: usize, out: &mut Vec<usize>) {
        let mut stack = vec![row];
        while let Some(row) = stack.pop() {
            out.push(row);
            stack.extend(self.after.get(&row).into_iter().flatten());
        }
    }
}

const fn must_hold(kind: ChangeKind) -> bool {
    matches!(kind, ChangeKind::Changed | ChangeKind::Added)
}

fn set_text(file: &mut StagedFile, index: usize, text: &[u8]) {
    if let Some(row) = file.row_mut(index) {
        row.raw = share(text);
        row.blanked = text.is_empty() && !row.orig.is_empty();
    }
}

/// Takes out a line the operation added: the todo file loses the line.
/// The done file blanks it, and when the file is as the operation left it
/// (`as_left`) loses it too; another writer's change since keeps the blank
/// in its place (`trim_done_end` removes those at the end).
fn unadd(file: &mut StagedFile, index: usize, as_left: bool) {
    if file.source == Source::Done && !as_left {
        set_text(file, index, &[]);
        return;
    }
    if let Some(row) = file.row_mut(index) {
        row.removed = true;
    }
}

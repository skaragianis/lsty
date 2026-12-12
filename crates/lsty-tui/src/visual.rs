//! VISUAL mode: a selection of whole shown rows, from the anchor to the
//! cursor, that an action takes as its tasks.

use std::cell::Cell;

use lsty_core::{
    errs::{Fixed, Notice, Nr},
    keys::{Action, Mode},
    list::{Snapshot, TaskId},
    ops::{Change, Landing},
};

use crate::{
    counts::ids_of,
    model::{Lost, Model},
    press::Refusal,
    rows::Row,
    track::{Moves, Place, Went, landed_at, text},
};

#[cfg(any(test, feature = "fuzzing"))]
thread_local! {
    /// How many selections have ended into the last one, which tells the
    /// fuzz which one `gv` takes.
    pub(crate) static ENDED: Cell<usize> = const { Cell::new(0) };
}

/// What `gv` would select: the rows of the anchor and the cursor, or why
/// not.
type Reselect = Result<(usize, usize), Refusal>;

/// The last selection, kept small whatever its size: the lines of its two
/// ends, from the anchor to the cursor, as the readings since have found
/// them; how many tasks it held and what they are known by, which tell
/// when `gv` is asked whether the rows between the ends are those tasks.
pub(crate) struct Last {
    ends: (Place, Place),
    len: usize,
    held: Held,
    /// The answer for the rows shown, until they are built again.
    seen: Cell<Option<Reselect>>,
    /// The rows the ends were last found on, where they are looked for
    /// first.
    rows: Cell<(usize, usize)>,
}

/// What the tasks of the last selection are known by: the rows they stand
/// on, until the rows are built again; from then on a digest of their
/// text, the person's own rewrites since counted with their new text, of
/// those that were then rows between the ends: a task rewritten while
/// hidden or sorted outside the ends no longer counts as selected.
#[derive(Clone, Copy)]
enum Held {
    Rows(usize, usize),
    Sum(u64),
}

impl Last {
    /// Takes the digest of the tasks while `rows`, built from `snap` (in
    /// file order when `ordered`), are still the rows they stand on: once,
    /// before the rows are built again. Drops the answer kept for them.
    pub(crate) fn settle(
        &mut self,
        rows: &[Row],
        snap: &Snapshot,
        ordered: bool,
    ) {
        if let Held::Rows(lo, hi) = self.held {
            let rows = rows.get(lo..=hi).unwrap_or_default();
            self.held = Held::Sum(sum_rows(snap, rows, ordered));
        }
        self.seen.set(None);
    }

    /// The selection after a reading `moves` made, its tasks known by
    /// `held`; none when the task of an end is gone. An end that moved
    /// without an id stays where the diff has its line go: the tasks
    /// between the ends tell, when asked, whether they are still the ones
    /// selected.
    fn follow(self, moves: &Moves<'_>, held: Held) -> Option<Self> {
        let end = |at| {
            if moves.outside() && moves.went(at) == Went::Unknown {
                moves.held(at)
            } else {
                moves.follow(at)
            }
        };
        let (anchor, cursor) = self.ends;
        let ends = (end(anchor)?, end(cursor)?);
        Some(Self {
            ends,
            held,
            seen: Cell::default(),
            ..self
        })
    }

    /// Whether `len` lines whose digests add up to `sum` are the tasks of
    /// the selection as far as their bytes tell: as many, and with the
    /// text they had or the person's own writes gave them.
    fn holds(&self, len: usize, sum: impl FnOnce() -> u64) -> bool {
        match self.held {
            // The rows were not built again: they are the ones selected.
            Held::Rows(..) => true,
            Held::Sum(held) => len == self.len && sum() == held,
        }
    }
}

/// The sum of the digests of the text of the lines `lines` in `snap`.
fn sum(snap: &Snapshot, lines: impl Iterator<Item = Place>) -> u64 {
    let digests = lines.map(|at| text(snap, at).map_or(0, digest));
    digests.fold(0, u64::wrapping_add)
}

/// The sum of the digests of the text of `rows` in `snap`. Rows in file
/// order (`ordered`) from the first's line to the last's in one file are
/// those lines, every one: they are read from the file in turn.
fn sum_rows(snap: &Snapshot, rows: &[Row], ordered: bool) -> u64 {
    let run = rows.first().zip(rows.last()).filter(|(first, last)| {
        let span = last.nr.get().checked_sub(first.nr.get());
        let span = span.map(|n| n as usize + 1);
        ordered && first.source == last.source && span == Some(rows.len())
    });
    let lines = run.and_then(|(first, _)| {
        let from = first.nr.index();
        snap.file(first.source).lines.get(from..from + rows.len())
    });
    lines.map_or_else(
        || sum(snap, rows.iter().map(Row::place)),
        |lines| {
            lines
                .iter()
                .map(|l| digest(l.raw()))
                .fold(0, u64::wrapping_add)
        },
    )
}

/// The digests of the text of a task before and after a change that
/// rewrote it.
#[derive(Clone, Copy)]
struct Rewrite {
    was: u64,
    now: u64,
}

impl Rewrite {
    fn of(change: &Change) -> Option<Self> {
        let task = |text: &[u8]| (!blank(text)).then(|| digest(text));
        let (was, now) = task(&change.before).zip(task(&change.after))?;
        (was != now).then_some(Self { was, now })
    }

    /// `sum` with the task counted with its new text.
    const fn count(self, sum: u64) -> u64 {
        sum.wrapping_sub(self.was).wrapping_add(self.now)
    }
}

/// The lines the person's own write in `moves` rewrote, in their order,
/// each at its place in the reading before.
fn rewrites(moves: &Moves<'_>) -> Vec<(Place, Rewrite)> {
    let files = moves.record.iter().flat_map(|r| &r.files);
    let mut rewrites: Vec<_> = files
        .flat_map(|f| f.changes.iter().map(move |c| (f.source, c)))
        .filter_map(|(source, c)| {
            let at = Place {
                source,
                nr: c.nr_before?,
            };
            Some((at, Rewrite::of(c)?))
        })
        .collect();
    rewrites.sort_unstable_by_key(|&(at, _)| at);
    rewrites
}

/// The digest of a line's text, which tells lines apart by their bytes:
/// each sixteen bytes multiplied with what came before into 128 bits,
/// whose halves are folded together.
/// The last sixteen bytes are read over the ones before them, a line under
/// sixteen bytes as its first eight and its last eight, under eight as
/// its first four and its last four, under four byte by byte.
#[inline]
fn digest(text: &[u8]) -> u64 {
    const K: u64 = 0x243F_6A88_85A3_08D3;
    let len = text.len() as u64;
    let mix = |h: u64, bytes: u128| {
        let (lo, hi) = halves(bytes);
        let (lo, hi) = halves(u128::from(lo ^ K) * u128::from(hi ^ h));
        lo ^ hi
    };
    let block = |at: usize| {
        let bytes = text.get(at..).and_then(<[u8]>::first_chunk);
        bytes.map_or(0, |&bytes| u128::from_le_bytes(bytes))
    };
    if text.len() < 16 {
        let (lo, hi) = match (text.first_chunk(), text.last_chunk()) {
            (Some(&lo), Some(&hi)) => {
                (u64::from_le_bytes(lo), u64::from_le_bytes(hi))
            }
            _ => match (text.first_chunk(), text.last_chunk()) {
                (Some(&lo), Some(&hi)) => (
                    u64::from(u32::from_le_bytes(lo)),
                    u64::from(u32::from_le_bytes(hi)),
                ),
                _ => (text.iter().fold(0, |w, &b| w << 8 | u64::from(b)), 0),
            },
        };
        return mix(len, u128::from(hi) << 64 | u128::from(lo));
    }
    let mut h = mix(len, block(0));
    let mut at = 16;
    while at + 16 < text.len() {
        h = mix(h, block(at));
        at += 16;
    }
    mix(h, block(text.len() - 16))
}

/// The low and the high half of `x`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "each half is taken on purpose"
)]
const fn halves(x: u128) -> (u64, u64) {
    (x as u64, (x >> 64) as u64)
}

fn blank(text: &[u8]) -> bool {
    text.trim_ascii().is_empty()
}

/// The lines of a selection, from the anchor to the cursor, each as the
/// line its task is found on after a reading; none when it is gone. One
/// that holds no line ends the selection.
#[derive(Default)]
pub(crate) struct Selected(Vec<Option<Place>>);

impl Selected {
    /// The lines of the rows from `anchor` to `cursor`, each as `at` finds
    /// it.
    pub(crate) fn of(
        (anchor, cursor): (usize, usize),
        at: impl Fn(usize) -> Option<Place>,
    ) -> Self {
        let mut lines: Vec<_> =
            (anchor.min(cursor)..=anchor.max(cursor)).map(at).collect();
        if anchor > cursor {
            lines.reverse();
        }
        Self(lines)
    }
}

impl Model {
    /// `enter_visual`: starts a selection at the cursor's row.
    pub(crate) fn enter_visual(&mut self) {
        let Some(at) = self.cursor_place() else {
            return;
        };
        self.lost = Lost::None;
        self.reset_keys();
        self.visual = Some(at);
    }

    /// `exit_visual`: ends the selection, remembering it for `gv`, and
    /// what a reading took from under it; the cursor stays.
    pub(crate) fn exit_visual(&mut self) {
        let place = |row| self.rows.get(row).map(Row::place);
        if let Some((anchor, cursor)) = self.selection_ends()
            && let Some(ends) = place(anchor).zip(place(cursor))
        {
            let (lo, hi) = (anchor.min(cursor), anchor.max(cursor));
            self.last_visual = Some(Last {
                ends,
                len: hi - lo + 1,
                held: Held::Rows(lo, hi),
                seen: Cell::default(),
                rows: Cell::new((anchor, cursor)),
            });
            #[cfg(any(test, feature = "fuzzing"))]
            ENDED.with(|n| n.set(n.get() + 1));
        }
        if self.visual.take().is_some() {
            self.lost = Lost::None;
        }
        self.reset_keys();
    }

    /// `o`/`O`: moves the cursor to the other end of the selection; the
    /// rows selected stay the same.
    pub(crate) fn swap_visual(&mut self) {
        let Some((anchor, cursor)) = self.selection_ends() else {
            return;
        };
        self.visual = self.rows.get(cursor).map(Row::place);
        self.cursor = anchor;
        self.reset_keys();
        self.scroll();
    }

    /// `gv`: selects again the tasks of the last selection, the cursor
    /// back on the end it was on; dim, with the reason
    /// [`Model::last_visual_rows`] gives, when it cannot.
    pub(crate) fn reselect_visual(&mut self) {
        if self.refused(Action::ReselectVisual, 1) {
            return;
        }
        let Ok((anchor, cursor)) = self.last_visual_rows() else {
            return;
        };
        self.visual = self.rows.get(anchor).map(Row::place);
        self.cursor = cursor;
        self.reset_keys();
        self.scroll();
    }

    /// The rows of the anchor and the cursor of the last selection, which
    /// `gv` and a range over the marks take: when its tasks are all shown,
    /// as one run from end to end with nothing else between. Else why not:
    /// none was made; one of them is not shown (an end, or a task that
    /// still stands between the ends in the file); or the list changed.
    /// Worked out once for the rows shown, for it is asked every frame
    /// while a range waits on the command line.
    pub(crate) fn last_visual_rows(&self) -> Reselect {
        let Some(last) = &self.last_visual else {
            return Err(Refusal::Says(Notice::NoLastVisual));
        };
        let answer = last.seen.get().unwrap_or_else(|| self.reselect(last));
        last.seen.set(Some(answer));
        answer
    }

    fn reselect(&self, last: &Last) -> Reselect {
        let hidden = Err(Refusal::Says(Notice::VisualNotShown));
        let (anchor, cursor) = last.ends;
        let Some((a, c)) = self.end_rows(last) else {
            return hidden;
        };
        let rows = self.rows_between(a.min(c), a.max(c));
        if last.holds(rows.len(), || sum_rows(&self.snap, rows, self.ordered))
        {
            return Ok((a, c));
        }
        let (lo, hi) = (anchor.nr.min(cursor.nr), anchor.nr.max(cursor.nr));
        let lines = (lo.index()..=hi.index())
            .filter_map(Nr::from_index)
            .map(|nr| Place { nr, ..anchor })
            .filter(|&at| !text(&self.snap, at).is_none_or(blank));
        let short = rows.len() < last.len && anchor.source == cursor.source;
        if short
            && last.holds(lines.clone().count(), || sum(&self.snap, lines))
        {
            hidden
        } else {
            Err(Refusal::Changed)
        }
    }

    /// Follows the places remembered across a reading `moves` made: the
    /// history, the clipboard, the sticky lines, the peek, the pointer, the
    /// last selection (dropped when the task of an end is gone, not merely
    /// unshown) and the jump list (`jumps.rs`).
    pub(crate) fn remap_places(&mut self, moves: &Moves<'_>) {
        self.hist.follow(&moves.remap);
        self.remap_clip(moves);
        self.sticky.remap(moves);
        self.remap_peek(moves);
        self.remap_pointer(moves);
        if let Some(last) = &mut self.last_visual {
            last.settle(&self.rows, moves.old, self.ordered);
        }
        self.last_visual = self.last_visual.take().and_then(|last| {
            let held = self.own_rewrites(&last, moves);
            last.follow(moves, held)
        });
        self.remap_jumps(moves);
    }

    /// The rows of the ends of `last`, looked for from the rows they were
    /// last found on: as quick as they are near.
    fn end_rows(&self, last: &Last) -> Option<(usize, usize)> {
        let (anchor, cursor) = last.ends;
        let (a, c) = last.rows.get();
        let rows = self.row_near(anchor, a).zip(self.row_near(cursor, c))?;
        last.rows.set(rows);
        Some(rows)
    }

    /// The rows from end to end of the last selection, when both are shown:
    /// those whose own rewrites [`Model::own_rewrites`] counts. Found as
    /// [`Model::end_rows`] finds them, leaving where it looks first as it was.
    #[cfg(any(test, feature = "fuzzing"))]
    pub(crate) fn last_visual_between(&self) -> &[Row] {
        let Some(last) = &self.last_visual else {
            return &[];
        };
        let ((anchor, cursor), (a, c)) = (last.ends, last.rows.get());
        let ends = self.row_near(anchor, a).zip(self.row_near(cursor, c));
        ends.map_or_default(|(a, c)| self.rows_between(a.min(c), a.max(c)))
    }

    /// The digest of the last selection after the person's own write in
    /// `moves`: each line it rewrote that was a row between the ends, the
    /// rows still those of the reading before, counts with its new text.
    /// Rows in file order are searched for each line written; one line
    /// written on the cursor's row is counted there; else the rows are
    /// walked from end to end.
    fn own_rewrites(&self, last: &Last, moves: &Moves<'_>) -> Held {
        let Held::Sum(sum) = last.held else {
            return last.held;
        };
        let rewrites = rewrites(moves);
        let ends = (!rewrites.is_empty()).then(|| self.end_rows(last));
        let Some((a, c)) = ends.flatten() else {
            return last.held;
        };
        let rows = self.rows_between(a.min(c), a.max(c));
        let count = |sum, (_, r): &(Place, Rewrite)| r.count(sum);
        let sum = if self.ordered {
            let shown = |(at, _): &&_| {
                rows.binary_search_by_key(at, Row::place).is_ok()
            };
            rewrites.iter().filter(shown).fold(sum, count)
        } else if let [(at, r)] = &rewrites[..]
            && self.rows.get(self.cursor).map(Row::place) == Some(*at)
        {
            let between = (a.min(c)..=a.max(c)).contains(&self.cursor);
            if between { r.count(sum) } else { sum }
        } else {
            let found = rows.iter().filter_map(|row| {
                let i = rewrites.binary_search_by_key(&row.place(), |r| r.0);
                rewrites.get(i.ok()?)
            });
            found.fold(sum, count)
        };
        Held::Sum(sum)
    }

    /// Says that the list changed under what was under way, which ends a
    /// selection and the loss; the cursor stays.
    pub(crate) fn say_changed(&mut self) {
        self.exit_visual();
        self.lost = Lost::None;
        self.look_again(Fixed::ListChanged);
    }

    /// Ends a loss of the keys typed with them, unless what holds them (a
    /// selection, an open command line) knows its lines. The loss of a
    /// selection a reading ended stays as what was seen.
    pub(crate) fn end_lost_keys(&mut self) {
        let held = self.line.is_some() || self.visual.is_some();
        match self.lost {
            Lost::Keys(..) if !held => self.lost = Lost::None,
            Lost::Selection => self.lost = Lost::Seen,
            Lost::None | Lost::Keys(..) | Lost::Seen => {}
        }
    }

    /// Drops the keys typed so far in every mode, but an open text line
    /// keeps its own and a selection what it knows of its lines.
    pub(crate) fn reset_keys(&mut self) {
        self.end_lost_keys();
        for mode in [
            Mode::Normal,
            Mode::Visual,
            Mode::Insert,
            Mode::Completion,
            Mode::Command,
        ] {
            if mode == Mode::Command && self.line.is_some() {
                continue;
            }
            if let Some(matcher) = self.matchers.get_mut(&mode) {
                matcher.reset();
            }
        }
    }

    /// The rows of the selection's ends, when there is one: the anchor, or
    /// the cursor when the anchor is not shown, and the cursor.
    pub(crate) fn selection_ends(&self) -> Option<(usize, usize)> {
        let at = self.row_at(self.visual?).unwrap_or(self.cursor);
        Some((at, self.cursor))
    }

    /// The rows of the selection, first and last, when there is one.
    pub(crate) fn selected_rows(&self) -> Option<(usize, usize)> {
        let (at, cursor) = self.selection_ends()?;
        Some((at.min(cursor), at.max(cursor)))
    }

    /// The row of the task `id`.
    fn row_of(&self, id: TaskId) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    /// The rows an action is about: the selection, or what a count asks
    /// for in NORMAL mode.
    pub(crate) fn rows_of(&self, count: usize) -> &[Row] {
        self.selected_rows().map_or_else(
            || self.picked(count).1,
            |(lo, hi)| self.rows_between(lo, hi),
        )
    }

    /// The tasks of `rows_of`.
    pub(crate) fn tasks_of(&self, count: usize) -> Vec<TaskId> {
        ids_of(self.rows_of(count))
    }

    /// The count that repeats an action over `n` tasks: the selection
    /// repeats as a count.
    pub(crate) const fn count_for(&self, count: usize, n: usize) -> usize {
        if self.visual.is_some() { n } else { count }
    }

    /// Runs a write over `tasks`. In VISUAL mode the selection ends
    /// first, with the cursor on the first task, and comes back when
    /// the write is refused for anything but a changed list: on the lines
    /// it was on, which a newer reading it took moves. Tells whether the
    /// write ran.
    pub(crate) fn ending(
        &mut self,
        tasks: &[TaskId],
        run: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        let Some(ends) = self.selection_ends() else {
            return run(self);
        };
        let (old, rows) = (self.snap.clone(), self.rows.clone());
        self.exit_visual();
        if let Some(i) = tasks.first().and_then(|id| self.row_of(*id)) {
            self.cursor = i;
        }
        if run(self) {
            return true;
        }
        if self.message.looks() {
            self.cursor = ends.1;
        } else {
            let landing = Landing::of(&old, &self.snap);
            let at = |i: usize| landed_at(&landing, rows.get(i)?.place());
            self.resume(Some(Selected::of(ends, at)));
        }
        self.reset_keys();
        self.scroll();
        false
    }

    /// Runs `list`, which lists the rows again, the lines staying, and puts
    /// the selection back on the tasks it held: rows the new list shows
    /// between its ends are not in it. The cursor is shown when that moved it.
    pub(crate) fn keeping_selection(&mut self, list: impl FnOnce(&mut Self)) {
        let held = self.held();
        list(self);
        let at = self.cursor;
        self.resume(held);
        if self.cursor != at {
            self.scroll();
        }
    }

    /// The lines of the selection, when there is one.
    fn held(&self) -> Option<Selected> {
        self.selection_ends().map(|ends| {
            Selected::of(ends, |row| Some(self.rows.get(row)?.place()))
        })
    }

    /// The rows of those of `lines` that are still shown, when they stand
    /// in one run: none when no line is shown, or when a task they never
    /// held stands between them. A selection and the count of an opener
    /// typed before a reading both narrow so.
    pub(crate) fn run_of(
        &self,
        lines: impl IntoIterator<Item = Place>,
    ) -> Option<Vec<usize>> {
        let row_of = self.row_index();
        let shown: Vec<usize> =
            lines.into_iter().filter_map(&row_of).collect();
        run_ends(&shown).map(|_| shown)
    }

    /// Puts a selection back after a reading, on the tasks of it that are
    /// still shown: an end whose task left moves inward to the nearest
    /// one that is. It ends when none is left, or when a task it never
    /// held stands between them (an insert, or a selected task moved
    /// away), so the selection never grows; `gv` then has nothing to
    /// select, and the next key that writes (not `y`, which copies the row
    /// drawn) says the list changed. The cursor goes to the end on the
    /// side where its task now lies from the anchor's, so after a reorder
    /// among the selected tasks it may land on another selected task.
    pub(crate) fn resume(&mut self, ends: Option<Selected>) {
        let Some(Selected(lines)) = ends else {
            return;
        };
        let shown = self.run_of(lines.into_iter().flatten());
        let Some((anchor, cursor)) = shown.as_deref().and_then(run_ends)
        else {
            self.visual = None;
            self.last_visual = None;
            // An open prompt says what became of its own tasks.
            if self.prompt().is_none() {
                self.lost = Lost::Selection;
            }
            return;
        };
        self.cursor = cursor;
        self.visual = self.rows.get(anchor).map(Row::place);
    }
}

/// The anchor and cursor rows of a selection that holds the rows `shown`,
/// the first and the last in order: none unless they stand as one run, so
/// that a selection never takes in a row it never held.
fn run_ends(shown: &[usize]) -> Option<(usize, usize)> {
    let (&lo, &hi) = shown.iter().min().zip(shown.iter().max())?;
    (hi - lo + 1 == shown.len()).then(|| {
        if shown.first() > shown.last() {
            (hi, lo)
        } else {
            (lo, hi)
        }
    })
}

#[cfg(test)]
mod digest_tests;

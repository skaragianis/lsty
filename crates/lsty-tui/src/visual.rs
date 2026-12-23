//! VISUAL mode: a selection of whole shown rows, from the anchor to the
//! cursor, that an action takes as its tasks.

use std::cell::Cell;

use lsty_core::{
    errs::{Fixed, Notice, Nr, Source},
    keys::{Action, Mode},
    list::{Snapshot, TaskId},
    ops::Landing,
};

use crate::{
    counts::ids_of,
    model::{Lost, Model},
    press::Refusal,
    rows::Row,
    track::{Moves, Place, landed_at, text},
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

/// The last selection: its tasks, and the answer of `gv` for the rows
/// shown, until they are built again.
pub(crate) struct Last {
    tasks: Tasks,
    seen: Cell<Option<Reselect>>,
}

impl Last {
    /// Takes the lines of the tasks from `rows`, built from `snap`, before
    /// they are built again, and forgets the answer kept for them.
    pub(crate) fn settle(&mut self, rows: &[Row], snap: &Snapshot) {
        if let Tasks::Shown(anchor, cursor) = self.tasks {
            let was = shown(rows, (anchor, cursor));
            let mut marks = Marks::none(was.ends, snap);
            was.lines.for_each(|at| marks.mark(at));
            let out = Vec::new();
            self.tasks = Tasks::Held(Held { marks, out });
        }
        self.seen.set(None);
    }
}

/// What became of the tasks of the last selection.
enum Tasks {
    /// The rows from the anchor to the cursor, as they were built when the
    /// selection ended.
    Shown(usize, usize),
    /// Known, whether they stand or a write of this session took them.
    Held(Held),
    /// Another program changed one of them, or left one not known to be
    /// the same task, or changed the files while one was out; or an undo
    /// did not give the files back as they were.
    Changed,
}

/// The tasks of a selection that stand, on these lines of the reading
/// shown, and those the writes of this session took, the latest last.
struct Held {
    marks: Marks,
    out: Vec<Took>,
}

/// The tasks of a selection one write took out, or put in the other file:
/// its undo, or its redo when it was an undo, gives them back.
struct Took {
    /// How many steps the undo stack held below that write.
    depth: usize,
    /// How many lines the files held before it.
    len: usize,
    /// Their lines before it, and those of the ends of the selection.
    lines: Vec<Place>,
    ends: (Place, Place),
}

/// The lines of the tasks of a selection, a mark for each line of todo.txt
/// and then of done.txt, and the lines of its anchor and its cursor.
struct Marks {
    on: Vec<bool>,
    /// How many of them are lines of todo.txt.
    todo: usize,
    len: usize,
    ends: (Place, Place),
}

/// How many lines todo.txt and done.txt hold in `snap`.
fn files(snap: &Snapshot) -> [usize; 2] {
    [Source::Todo, Source::Done].map(|s| snap.file(s).lines.len())
}

impl Marks {
    /// Marks none of the lines of `snap` yet.
    fn none(ends: (Place, Place), snap: &Snapshot) -> Self {
        let [todo, done] = files(snap);
        Self {
            on: vec![false; todo + done],
            todo,
            len: 0,
            ends,
        }
    }

    fn index(&self, at: Place) -> usize {
        at.source.pick(0, self.todo) + at.nr.index()
    }

    fn mark(&mut self, at: Place) {
        let i = self.index(at);
        if let Some(on) = self.on.get_mut(i) {
            *on = true;
            self.len += 1;
        }
    }

    fn has(&self, at: Place) -> bool {
        self.on.get(self.index(at)) == Some(&true)
    }

    /// The marked lines of both files.
    fn lines(&self) -> impl Iterator<Item = Place> {
        let on = self.on.iter().enumerate().filter(|(_, on)| **on);
        on.filter_map(|(i, _)| {
            let (source, i) = match i.checked_sub(self.todo) {
                Some(i) => (Source::Done, i),
                None => (Source::Todo, i),
            };
            let nr = Nr::from_index(i)?;
            Some(Place { source, nr })
        })
    }
}

impl Held {
    /// The marks when every task stands; else why `gv` selects none.
    fn standing(&self) -> Result<&Marks, Refusal> {
        if self.marks.len == 0 {
            Err(Refusal::Says(Notice::NoLastVisual))
        } else if self.out.is_empty() {
            Ok(&self.marks)
        } else {
            Err(Refusal::Changed)
        }
    }
}

/// The reading `new` that `moves` made of the one before: by an outside
/// edit, or by a write of this session, told by whether it is an undo or a
/// redo and by the steps of the undo stack.
struct Reading<'a> {
    moves: &'a Moves<'a>,
    new: &'a Snapshot,
    wrote: Option<(bool, usize)>,
}

impl Tasks {
    /// The tasks after the reading `now` of the lines `rows` were built
    /// from.
    fn follow(self, rows: &[Row], now: &Reading<'_>) -> Self {
        let held = match self {
            Self::Shown(anchor, cursor) => {
                shown(rows, (anchor, cursor)).follow(now)
            }
            Self::Held(Held { marks, out }) => {
                let (ends, lines) = (marks.ends, marks.lines());
                Was { lines, ends, out }.follow(now)
            }
            Self::Changed => None,
        };
        held.map_or(Self::Changed, Self::Held)
    }
}

/// The tasks of a selection in the reading before the one shown: the lines
/// of those that stood, and of the ends, and those out.
struct Was<I> {
    lines: I,
    ends: (Place, Place),
    out: Vec<Took>,
}

/// The tasks of a selection from the row `anchor` of `rows` to `cursor`.
fn shown(
    rows: &[Row],
    (anchor, cursor): (usize, usize),
) -> Was<impl Iterator<Item = Place>> {
    let selected = &rows[anchor.min(cursor)..=anchor.max(cursor)];
    Was {
        lines: selected.iter().map(Row::place),
        ends: (rows[anchor].place(), rows[cursor].place()),
        out: Vec::new(),
    }
}

impl<I: Iterator<Item = Place>> Was<I> {
    fn follow(self, now: &Reading<'_>) -> Option<Held> {
        match now.wrote {
            Some(wrote) => self.wrote(now, wrote),
            None => self.edited(now),
        }
    }

    /// The marks in the reading `new`, each line where `to` puts its task,
    /// the lines of those it puts nowhere, and those already out.
    fn moved(
        self,
        new: &Snapshot,
        to: impl Fn(Place) -> Option<Place>,
    ) -> (Marks, Vec<Place>, Vec<Took>) {
        let (anchor, cursor) = self.ends;
        let ends = to(anchor).zip(to(cursor));
        let mut marks = Marks::none(ends.unwrap_or(self.ends), new);
        let mut gone = Vec::new();
        for at in self.lines {
            match to(at) {
                Some(now) => marks.mark(now),
                None => gone.push(at),
            }
        }
        (marks, gone, self.out)
    }

    /// The tasks after an outside edit: none when it changed one of them,
    /// or came while one was out.
    fn edited(self, now: &Reading<'_>) -> Option<Held> {
        let Reading { moves, new, .. } = *now;
        // A line the edit kept has its text: only the rest are compared.
        let (marks, gone, out) = self.moved(new, |at| {
            moves.kept(at).or_else(|| {
                let now = moves.follow(at)?;
                (text(moves.old, at) == text(new, now)).then_some(now)
            })
        });
        let all = gone.is_empty() && out.is_empty();
        all.then_some(Held { marks, out })
    }

    /// The tasks after a write of this session: none when it is an undo
    /// that did not give the files back as they were.
    fn wrote(
        self,
        &Reading { moves, new, .. }: &Reading<'_>,
        (undone, depth): (bool, usize),
    ) -> Option<Held> {
        let ends = self.ends;
        let (mut marks, lines, mut out) =
            self.moved(new, |at| moves.follow(at));
        let back = if undone {
            out.pop_if(|took| took.depth == depth)
        } else {
            // The redo that would give these back is gone: no step does.
            let lost = out.iter_mut().filter(|took| took.depth >= depth);
            lost.for_each(|took| took.depth = usize::MAX);
            None
        };
        if let Some(back) = back {
            // An undo that leaves out a line numbers the rest anew.
            if back.len != marks.on.len() {
                return None;
            }
            marks.ends = back.ends;
            back.lines.into_iter().for_each(|at| marks.mark(at));
        }
        if !lines.is_empty() {
            let len = files(moves.old).iter().sum();
            out.push(Took {
                depth,
                len,
                lines,
                ends,
            });
        }
        Some(Held { marks, out })
    }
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
        if let Some((anchor, cursor)) = self.selection_ends()
            && anchor.max(cursor) < self.rows.len()
        {
            self.last_visual = Some(Last {
                tasks: Tasks::Shown(anchor, cursor),
                seen: Cell::default(),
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
    /// none was made; one of them is not shown; or the list changed.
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
        let marks = match &last.tasks {
            Tasks::Shown(anchor, cursor) => return Ok((*anchor, *cursor)),
            Tasks::Held(held) => held.standing()?,
            Tasks::Changed => return Err(Refusal::Changed),
        };
        let on = |row: &Row| marks.has(row.place());
        let Some(lo) = self.rows.iter().position(on) else {
            return Err(Refusal::Says(Notice::VisualNotShown));
        };
        let run = self.rows[lo..].iter().take_while(|r| on(r)).count();
        let hi = lo + run - 1;
        if run == marks.len {
            let (anchor, cursor) = marks.ends;
            let ends = self.row_at(anchor) <= self.row_at(cursor);
            return Ok(if ends { (lo, hi) } else { (hi, lo) });
        }
        let rest = self.rows[hi + 1..].iter().filter(|r| on(r)).count();
        Err(if run + rest == marks.len {
            Refusal::Changed
        } else {
            Refusal::Says(Notice::VisualNotShown)
        })
    }

    /// Follows the places remembered across a reading `moves` made: the
    /// history, the clipboard, the sticky lines, the peek, the pointer, the
    /// last selection and the jump list (`jumps.rs`). `undone` tells of a
    /// write of this session whether it is an undo or a redo.
    pub(crate) fn remap_places(
        &mut self,
        moves: &Moves<'_>,
        undone: Option<bool>,
    ) {
        self.hist.follow(&moves.remap);
        self.remap_clip(moves);
        self.sticky.remap(moves);
        self.remap_peek(moves);
        self.remap_pointer(moves);
        let now = Reading {
            moves,
            new: &self.snap,
            wrote: undone.map(|undone| (undone, self.hist.undo.len())),
        };
        self.last_visual = self.last_visual.take().map(|last| Last {
            tasks: last.tasks.follow(&self.rows, &now),
            seen: Cell::default(),
        });
        self.remap_jumps(moves);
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

//! VISUAL mode: a selection of whole shown rows, from the anchor to the
//! cursor, that an action takes as its tasks.

use lsty_core::{
    keys::{Action, Mode},
    list::{Snapshot, TaskId},
    ops::{self, Landing},
};

use crate::{
    counts::ids_of,
    model::{Lost, Model},
    rows::Row,
    track::{Moves, Place, Went, landed_at},
};

/// The last selection: its lines, from the anchor to the cursor, as the
/// readings since have found them, and whether an outside edit rewrote
/// one of them or left it not known to be the same task.
pub(crate) struct Last {
    pub(crate) lines: Vec<Place>,
    pub(crate) changed: bool,
}

impl Last {
    /// The selection after a reading `moves` made, `new`; none when one of
    /// its tasks is gone.
    fn follow(self, moves: &Moves<'_>, new: &Snapshot) -> Option<Self> {
        let unknown = |at| moves.outside() && moves.went(at) == Went::Unknown;
        let changed = self.changed
            || (self.lines.iter())
                .any(|&at| unknown(at) || moves.rewritten(at, new));
        let lines = (self.lines.into_iter())
            .map(|at| {
                if unknown(at) {
                    moves.held(at)
                } else {
                    moves.follow(at)
                }
            })
            .collect::<Option<_>>()?;
        Some(Self { lines, changed })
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

    /// `exit_visual`: ends the selection, remembering its lines for `gv`,
    /// and what a reading took from under it; the cursor stays.
    pub(crate) fn exit_visual(&mut self) {
        if let Some(lines) = self.selected_lines() {
            self.last_visual = Some(Last {
                lines,
                changed: false,
            });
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
    /// back on the end it was on; dim (with a reason) when either task is
    /// no longer shown or none was ever made.
    pub(crate) fn reselect_visual(&mut self) {
        if self.refused(Action::ReselectVisual, 1) {
            return;
        }
        let Some((anchor, cursor)) = self.last_visual_rows() else {
            return;
        };
        self.visual = self.rows.get(anchor).map(Row::place);
        self.cursor = cursor;
        self.reset_keys();
        self.scroll();
    }

    /// The lines of the selection, when it holds a task on every row.
    fn selected_lines(&self) -> Option<Vec<Place>> {
        let Selected(lines) = self.held()?;
        lines.into_iter().collect()
    }

    /// The rows of the lines of the last selection, when every one is still
    /// shown.
    pub(crate) fn last_visual_shown(&self) -> Option<Vec<usize>> {
        let last = self.last_visual.as_ref()?;
        let row_of = self.row_index();
        last.lines
            .iter()
            .map(|at| row_of.get(at).copied())
            .collect()
    }

    /// The rows of the ends of the last selection, when every one of its
    /// lines is still shown and they stand as one run, as a selection
    /// put back after a reading is.
    pub(crate) fn last_visual_rows(&self) -> Option<(usize, usize)> {
        run_ends(&self.last_visual_shown()?)
    }

    /// Follows the places remembered across a reading `moves` made: the
    /// history, the clipboard, the sticky lines, the peek, the pointer, the
    /// last selection's ends (gone when either line is gone, not merely
    /// unshown) and the jump list (`jumps.rs`).
    pub(crate) fn remap_places(&mut self, moves: &Moves<'_>) {
        self.hist.follow(&moves.remap);
        self.remap_clip(moves);
        self.sticky.remap(moves);
        self.remap_peek(moves);
        self.remap_pointer(moves);
        let new = &self.snap;
        self.last_visual = self
            .last_visual
            .take()
            .and_then(|last| last.follow(moves, new));
        self.remap_jumps(moves);
    }

    /// Says that the list changed under what was under way, which ends a
    /// selection and the loss; the cursor stays.
    pub(crate) fn say_changed(&mut self) {
        self.exit_visual();
        self.lost = Lost::None;
        self.look_again(ops::LIST_CHANGED);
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
    /// between its ends are not in it. The cursor is shown when that moved it,
    /// and stays among the pinned rows (see `keeping_span`).
    pub(crate) fn keeping_selection(&mut self, list: impl FnOnce(&mut Self)) {
        let held = self.held();
        self.keeping_span(|m| {
            list(m);
            let at = m.cursor;
            m.resume(held);
            if m.cursor != at {
                m.scroll();
            }
        });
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
        let shown: Vec<usize> = lines
            .into_iter()
            .filter_map(|at| row_of.get(&at).copied())
            .collect();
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
pub(crate) fn run_ends(shown: &[usize]) -> Option<(usize, usize)> {
    let (&lo, &hi) = shown.iter().min().zip(shown.iter().max())?;
    (hi - lo + 1 == shown.len()).then(|| {
        if shown.first() > shown.last() {
            (hi, lo)
        } else {
            (lo, hi)
        }
    })
}

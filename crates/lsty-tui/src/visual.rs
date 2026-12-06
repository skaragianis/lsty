//! VISUAL mode: a selection of whole shown rows, from the anchor to the
//! cursor, that an action takes as its tasks.

use lsty_core::{
    keys::{Action, Mode},
    list::TaskId,
    ops::{self, Landing},
};

use crate::{
    counts::ids_of,
    model::Model,
    rows::Row,
    track::{Moves, Place, landed_at},
};

/// An end of a selection: its row before a reading, and its line after.
pub(crate) struct End {
    pub(crate) row: usize,
    pub(crate) at: Option<Place>,
}

/// The ends of a selection.
pub(crate) struct Ends {
    pub(crate) anchor: End,
    pub(crate) cursor: End,
}

impl Ends {
    /// The ends at rows `(anchor, cursor)`, each with the line `at` finds
    /// for its row.
    pub(crate) fn of(
        (anchor, cursor): (usize, usize),
        at: impl Fn(usize) -> Option<Place>,
    ) -> Self {
        let end = |row| End { row, at: at(row) };
        Self {
            anchor: end(anchor),
            cursor: end(cursor),
        }
    }
}

impl Model {
    /// `enter_visual`: starts a selection at the cursor's row.
    pub(crate) fn enter_visual(&mut self) {
        let Some(at) = self.cursor_place() else {
            return;
        };
        self.reset_keys();
        self.visual = Some(at);
    }

    /// `exit_visual`: ends the selection, remembering its lines for `gv`;
    /// the cursor stays.
    pub(crate) fn exit_visual(&mut self) {
        if let Some((a, c)) = self
            .selection_ends()
            .and_then(|(a, c)| Some((self.rows.get(a)?, self.rows.get(c)?)))
        {
            self.last_visual = Some((a.place(), c.place()));
        }
        self.visual = None;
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

    /// The rows of the last selection's ends, when both lines are still
    /// shown.
    pub(crate) fn last_visual_rows(&self) -> Option<(usize, usize)> {
        let (a, c) = self.last_visual?;
        Some((self.row_at(a)?, self.row_at(c)?))
    }

    /// Follows the places remembered across a reading `moves` made: the
    /// history, the clipboard, the sticky lines, the peek, the pointer, the
    /// last selection's ends (gone when either line is gone, not merely
    /// unshown) and the jump list (`jumps.rs`).
    pub(crate) fn remap_places(&mut self, moves: &Moves<'_>) {
        self.hist.follow(&moves.remap);
        self.remap_clip(moves);
        self.sticky.remap(&moves.remap);
        self.remap_peek(&moves.remap);
        self.remap_pointer(&moves.remap);
        self.last_visual = self
            .last_visual
            .and_then(|(a, c)| Some((moves.follow(a)?, moves.follow(c)?)));
        self.remap_jumps(moves);
    }

    /// Says that the list changed under what was under way, which ends a
    /// selection; the cursor stays.
    pub(crate) fn say_changed(&mut self) {
        self.exit_visual();
        self.alert(ops::LIST_CHANGED.to_owned());
    }

    /// Drops the keys typed so far in every mode, but an open text line
    /// keeps its own and a selection what it knows of its lines.
    pub(crate) fn reset_keys(&mut self) {
        self.keys_lost &= self.visual.is_some();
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
            || self.picked_rows(count),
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
        if self.message.text() == Some(ops::LIST_CHANGED) {
            self.cursor = ends.1;
        } else {
            let landing = Landing::of(&old, &self.snap);
            let at = |i: usize| landed_at(&landing, rows.get(i)?.place());
            self.resume(Some(Ends::of(ends, at)));
        }
        self.reset_keys();
        self.scroll();
        false
    }

    /// Puts the ends of a selection back after a reading, each as the row
    /// it was lit on and the line it is found on now: on that line, else on
    /// the same row. Only an empty list ends it.
    pub(crate) fn resume(&mut self, ends: Option<Ends>) {
        let Some(Ends { anchor, cursor }) = ends else {
            return;
        };
        let last = self.rows.len().saturating_sub(1);
        let row = |end: End| {
            end.at.and_then(|at| self.row_at(at)).unwrap_or(end.row)
        };
        let (anchor, cursor) = (row(anchor), row(cursor));
        self.visual = self.rows.get(anchor.min(last)).map(Row::place);
        self.cursor = cursor.min(last);
    }
}

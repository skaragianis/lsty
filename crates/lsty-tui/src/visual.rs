//! VISUAL mode: a selection of whole shown rows, from the anchor to the
//! cursor, that an action takes as its tasks.

use std::collections::{BTreeMap, BTreeSet};

use lsty_core::{
    keys::{Action, Mode},
    list::TaskId,
    ops::{self, Landing},
};

use crate::{
    counts::ids_of,
    model::{Lost, Model},
    rows::Row,
    track::{Moves, Place, landed_at},
};

/// The lines of a selection, from the anchor to the cursor, each as the
/// line its task is found on after a reading; none when it is gone.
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

    /// The lines of its two ends, when both are still found.
    fn ends(&self) -> Option<(Place, Place)> {
        Some(((*self.0.first()?)?, (*self.0.last()?)?))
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
        if let Some(held) = self.held().filter(|s| s.ends().is_some()) {
            self.last_visual = Some(held);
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

    /// The rows of the last selection's ends, when both lines are still
    /// shown.
    pub(crate) fn last_visual_ends(&self) -> Option<(usize, usize)> {
        let (a, c) = self.last_visual.as_ref()?.ends()?;
        Some((self.row_at(a)?, self.row_at(c)?))
    }

    /// [`Self::last_visual_ends`], when every row between them is one the
    /// selection held: a row shown there since is never selected again.
    pub(crate) fn last_visual_rows(&self) -> Option<(usize, usize)> {
        let (a, c) = self.last_visual_ends()?;
        let Selected(lines) = self.last_visual.as_ref()?;
        let held: BTreeSet<&Place> = lines.iter().flatten().collect();
        self.rows_between(a.min(c), a.max(c))
            .iter()
            .all(|r| held.contains(&r.place()))
            .then_some((a, c))
    }

    /// Follows the places remembered across a reading `moves` made: the
    /// history, the clipboard, the sticky lines, the peek, the pointer, the
    /// last selection's lines (gone when either end's line is gone, not
    /// merely unshown) and the jump list (`jumps.rs`).
    pub(crate) fn remap_places(&mut self, moves: &Moves<'_>) {
        self.hist.follow(&moves.remap);
        self.remap_clip(moves);
        self.sticky.remap(&moves.remap);
        self.remap_peek(&moves.remap);
        self.remap_pointer(&moves.remap);
        self.last_visual = self
            .last_visual
            .take()
            .map(|Selected(lines)| {
                Selected(
                    lines.into_iter().map(|at| moves.follow(at?)).collect(),
                )
            })
            .filter(|s| s.ends().is_some());
        self.remap_jumps(moves);
    }

    /// Says that the list changed under what was under way, which ends a
    /// selection and the loss; the cursor stays.
    pub(crate) fn say_changed(&mut self) {
        self.exit_visual();
        self.lost = Lost::None;
        self.alert(ops::LIST_CHANGED.to_owned());
    }

    /// Ends a loss of the keys typed with them, unless what holds them (a
    /// selection, an open command line) knows its lines.
    pub(crate) fn end_lost_keys(&mut self) {
        let held = self.line.is_some() || self.visual.is_some();
        if self.lost == Lost::Keys && !held {
            self.lost = Lost::None;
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

    /// Puts a selection back after a reading, on the tasks of it that are
    /// still shown: an end whose task left moves inward to the nearest
    /// one that is. It ends when none is left, or when a task it never
    /// held stands between them (an insert, or a selected task moved
    /// away), so the selection never grows; `gv` then has nothing to
    /// select, and the next key that writes says the list changed. The
    /// cursor goes to the end on the side where its task now lies from
    /// the anchor's, so after a reorder among the selected tasks it may
    /// land on another selected task.
    pub(crate) fn resume(&mut self, ends: Option<Selected>) {
        let Some(Selected(lines)) = ends else {
            return;
        };
        let row_of: BTreeMap<Place, usize> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| (row.place(), i))
            .collect();
        let shown: Vec<usize> = lines
            .into_iter()
            .filter_map(|at| row_of.get(&at?).copied())
            .collect();
        let span = shown.iter().min().zip(shown.iter().max());
        let Some((&lo, &hi)) =
            span.filter(|&(lo, hi)| hi - lo + 1 == shown.len())
        else {
            self.visual = None;
            self.last_visual = None;
            self.lost = Lost::Seen;
            return;
        };
        let (anchor, cursor) = if shown.first() > shown.last() {
            (hi, lo)
        } else {
            (lo, hi)
        };
        self.cursor = cursor;
        self.visual = self.rows.get(anchor).map(Row::place);
    }
}

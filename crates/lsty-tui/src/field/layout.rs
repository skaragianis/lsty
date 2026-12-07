//! How a field falls on rows: where each cluster and each place is,
//! the rows as drawn, and moves between the rows.

use lsty_core::{
    theme::{Parts, Slot},
    todotxt::Line,
};
use unicode_segmentation::UnicodeSegmentation;

use super::{Field, Stop};
use crate::{
    text::{Span, cells_of},
    wrap::{Cell, place},
};

/// How a field falls on rows `w` cells wide: the cell of every cluster,
/// and of the end of the text, the cluster each place is before, and
/// the number of rows.
#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub(super) at: Vec<Cell>,
    first: Vec<usize>,
    pub(crate) rows: usize,
}

impl Layout {
    /// The cell of the cursor at `p`.
    pub(crate) fn cell(&self, p: Stop) -> Cell {
        let unit = self.first.get(p.0).and_then(|&u| self.at.get(u));
        unit.copied().unwrap_or_default()
    }
}

/// A cluster of a field: the piece it is of, where it starts in that
/// piece, and its text.
#[derive(Clone, Copy, Debug)]
pub(super) struct Unit<'a> {
    pub(super) piece: usize,
    at: usize,
    pub(super) text: &'a str,
}

impl Field {
    /// The clusters of the text: a piece of free text is one, a token
    /// is its own.
    pub(super) fn units(&self) -> Vec<Unit<'_>> {
        let mut units = Vec::with_capacity(self.pieces.len());
        for (piece, p) in self.pieces.iter().enumerate() {
            let text = self.piece(piece);
            if p.locked() {
                let all = text.grapheme_indices(true);
                units.extend(all.map(|(at, text)| Unit { piece, at, text }));
            } else {
                units.push(Unit { piece, at: 0, text });
            }
        }
        units
    }

    /// Lays the text out on rows `w` cells wide; a cluster that starts
    /// with a space is a space.
    pub(crate) fn layout(&self, w: usize) -> Layout {
        let units = self.units();
        let cells: Vec<Option<usize>> = units
            .iter()
            .map(|u| (!u.text.starts_with(' ')).then(|| cells_of(u.text)))
            .collect();
        let at = place(units.len(), |i| cells[i], |_| w, 0);
        let mut first: Vec<usize> =
            (0..units.len()).filter(|&u| units[u].at == 0).collect();
        first.push(units.len());
        let rows = at[units.len()].row + 1;
        Layout { at, first, rows }
    }

    /// The rows as drawn, the read-only clusters muted and the rest in
    /// the colours of the parts of a task.
    pub(crate) fn lines(
        &self,
        w: usize,
        parts: Parts,
    ) -> Vec<Vec<Span<'static>>> {
        let layout = self.layout(w);
        let text = self.text();
        let line = Line::parse(text);
        let parts = Parts {
            closed: parts.closed || line.is_done(),
            ..parts
        };
        let runs = parts.runs(&line);
        let mut byte = 0;
        // A cluster is drawn whole, in the style of its first character.
        let units = self.units().into_iter().zip(&layout.at);
        let drawn: Vec<(usize, Slot, &str)> = units
            .map(|(u, cell)| {
                let k = runs.partition_point(|r| r.1 <= byte);
                let run = runs.get(k).filter(|r| r.0 <= byte).map(|r| r.2);
                let locked = u.at < self.pieces[u.piece].token;
                byte += u.text.len();
                let muted = locked.then_some(Slot::Muted);
                (cell.row, muted.or(run).unwrap_or(Slot::Text), u.text)
            })
            .collect();
        let span = |run: &[(usize, Slot, &str)]| {
            let text: String = run.iter().map(|d| d.2).collect();
            Span::new(text, run.first().map(|d| d.1))
        };
        let mut rows: Vec<Vec<Span<'static>>> = vec![Vec::new(); layout.rows];
        for on in drawn.chunk_by(|a, b| a.0 == b.0) {
            if let Some(row) = on.first().and_then(|d| rows.get_mut(d.0)) {
                *row = on.chunk_by(|a, b| a.1 == b.1).map(span).collect();
            }
        }
        rows
    }

    /// The places the cursor may take on row `row`, last first.
    fn on_row(
        &self,
        layout: &Layout,
        row: usize,
    ) -> impl Iterator<Item = Stop> {
        let stops = (self.floor.0..=self.pieces.len()).rev().map(Stop);
        stops.filter(move |&p| layout.cell(p).row == row)
    }

    /// Moves the cursor to the row above or below, aiming at the column
    /// it had when the vertical moves began. Rows where the cursor
    /// cannot rest are passed over; on the first or last row nothing
    /// happens.
    pub(crate) fn vertical(&mut self, w: usize, up: bool) {
        let layout = self.layout(w);
        let from = layout.cell(self.cursor);
        let col = *self.col.get_or_insert(from.col);
        // The nearest row in the direction that has a place, then the
        // place on it nearest the column, the first of equals.
        let stops = (self.floor.0..=self.pieces.len()).map(Stop);
        let best = stops
            .filter(|&p| {
                let row = layout.cell(p).row;
                row != from.row && up == (row < from.row)
            })
            .min_by_key(|&p| {
                let c = layout.cell(p);
                (c.row.abs_diff(from.row), c.col.abs_diff(col))
            });
        self.cursor = best.unwrap_or(self.cursor);
    }

    /// The place the cursor goes to for a press on the cell at `col` of
    /// the wrapped row `row`, in rows `w` cells wide. On a token, or
    /// right of one that ends the row, the edge of it nearer in
    /// characters; elsewhere the place on the row nearest the cell, the
    /// cursor covering the cluster after it.
    pub(crate) fn place_at(&self, w: usize, row: usize, col: usize) -> Stop {
        let layout = self.layout(w);
        let units = self.units();
        let hit = (0..units.len()).rev().find(|&u| {
            let cell = layout.at[u];
            cell.row == row && cell.col <= col
        });
        let token = hit.map(|u| (units[u], layout.at[u].col));
        if let Some((u, at)) =
            token.filter(|(u, _)| self.pieces[u.piece].locked())
        {
            let (i, p) = (u.piece, self.piece(u.piece));
            // A cell right of the cluster counts from after it.
            let past = col >= at + cells_of(u.text).max(1);
            let into = p[..if past { u.at + u.text.len() } else { u.at }]
                .chars()
                .count();
            let token = p[..self.pieces[i].token].chars().count();
            let start = into <= token.saturating_sub(into);
            return Stop(i + usize::from(!start || Stop(i) < self.floor));
        }
        // How far the cell is from the cells the cursor covers at `p`.
        let off = |p: &Stop| {
            let cell = layout.cell(*p);
            let unit = layout.first.get(p.0).and_then(|&u| units.get(u));
            let wide = unit.map_or(1, |u| cells_of(u.text).max(1));
            let end = cell.col + wide - 1;
            cell.col.saturating_sub(col) + col.saturating_sub(end)
        };
        let best = self.on_row(&layout, row).min_by_key(off);
        best.unwrap_or_else(|| self.end())
    }
}

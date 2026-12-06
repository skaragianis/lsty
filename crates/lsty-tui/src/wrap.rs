//! A field that wraps softly: where each character falls on the rows,
//! the rows as drawn, and moves between the rows.

use std::iter;

use lsty_core::{
    theme::{Parts, Slot},
    todotxt::Line,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{field::Field, text::Span};

/// Where a character, or the cursor before it, is on the wrapped rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) row: usize,
    pub(crate) col: usize,
}

/// How a field falls on rows `w` cells wide: the cell of every
/// position, the end of the text included, and the number of rows.
#[derive(Clone, Debug)]
pub(crate) struct Layout {
    at: Vec<Cell>,
    pub(crate) rows: usize,
}

impl Layout {
    /// The cell of the cursor at position `p`.
    pub(crate) fn cell(&self, p: usize) -> Cell {
        self.at.get(p).copied().unwrap_or_default()
    }
}

/// The cells a grapheme cluster takes as drawn: a control character is
/// drawn as a one-cell picture.
fn cells_of(g: &str) -> usize {
    if g.chars().any(char::is_control) {
        1
    } else {
        g.width()
    }
}

/// Where each of `len` units falls on rows, and the cursor after the
/// last (on the next row if this one is full). Row `r` is `width(r)`
/// cells wide. `unit(i)` is the cells of unit `i`, `None` for a space.
/// Rows break only at spaces: a word that would not leave the last cell
/// of its row free starts the next row; a unit that would pass `slack`
/// cells short of the width moves down, which cuts a word longer than a
/// row; a space that does not fit goes on the next row.
pub(crate) fn place(
    len: usize,
    unit: impl Fn(usize) -> Option<usize>,
    width: impl Fn(usize) -> usize,
    slack: usize,
) -> Vec<Cell> {
    let mut at = Vec::with_capacity(len + 1);
    let (mut row, mut col) = (0, 0);
    for i in 0..len {
        let cells = unit(i);
        let w = width(row);
        let edge = w.saturating_sub(slack);
        let mut over = col + cells.unwrap_or(1) > cells.map_or(w, |_| edge);
        if cells.is_some() && (i == 0 || unit(i - 1).is_none()) {
            over |= col + (i..len).map_while(&unit).sum::<usize>() >= w;
        }
        if col > 0 && over {
            row += 1;
            col = 0;
        }
        at.push(Cell { row, col });
        col += cells.unwrap_or(1);
    }
    let (row, col) = if col >= width(row) {
        (row + 1, 0)
    } else {
        (row, col)
    };
    at.push(Cell { row, col });
    at
}

/// Breaks spans into lines, line `r` at most `width(r)` cells wide,
/// between words where it can (a span of one space is the only break)
/// and inside a word that is longer than a line; the space at a break
/// is dropped.
pub(crate) fn wrap_words(
    spans: &[Span<'_>],
    width: impl Fn(usize) -> usize,
) -> Vec<Vec<Span<'static>>> {
    wrap_from(spans, width)
        .into_iter()
        .map(|line| line.into_iter().map(|(_, span)| span).collect())
        .collect()
}

/// [`wrap_words`], each piece with the index of the span it is of.
pub(crate) fn wrap_from(
    spans: &[Span<'_>],
    width: impl Fn(usize) -> usize,
) -> Vec<Vec<(usize, Span<'static>)>> {
    let units: Vec<(usize, &str)> = spans
        .iter()
        .enumerate()
        .flat_map(|(n, s)| s.text.graphemes(true).map(move |g| (n, g)))
        .collect();
    let space = |i: usize| spans[units[i].0].text == " ";
    let cells = |i: usize| (!space(i)).then(|| units[i].1.width());
    let at = place(units.len(), cells, |r| width(r) + 1, 1);
    let mut lines: Vec<Vec<(usize, Span<'static>)>> =
        vec![Vec::new(); at[units.len()].row + 1];
    let mut prev = None;
    for (i, &(n, text)) in units.iter().enumerate() {
        let row = at[i].row;
        if space(i) && at[i + 1].row != row {
            continue;
        }
        match lines[row].last_mut() {
            Some((_, last)) if prev == Some((row, n)) => {
                last.text.to_mut().push_str(text);
            }
            _ => {
                lines[row]
                    .push((n, Span::new(text.to_owned(), spans[n].slot)));
            }
        }
        prev = Some((row, n));
    }
    lines.retain(|line| !line.is_empty());
    lines
}

impl Field {
    /// Lays the text out on rows `w` cells wide.
    pub(crate) fn layout(&self, w: usize) -> Layout {
        // A cluster has its width at its first character and none after,
        // so it stays on one row; one that starts with a space is a space.
        let text = self.text();
        let units: Vec<Option<usize>> = text
            .graphemes(true)
            .flat_map(|g| {
                let more = g.chars().count() - 1;
                let first = (!g.starts_with(' ')).then(|| cells_of(g));
                iter::once(first).chain(iter::repeat_n(Some(0), more))
            })
            .collect();
        let at = place(self.text.len(), |i| units[i], |_| w, 0);
        let rows = at[self.text.len()].row + 1;
        Layout { at, rows }
    }

    /// The rows as drawn, the read-only characters muted and the rest
    /// in the colours of the parts of a task.
    pub(crate) fn lines(
        &self,
        w: usize,
        parts: Parts,
    ) -> Vec<Vec<Span<'static>>> {
        let layout = self.layout(w);
        let mut out: Vec<Vec<(String, Slot)>> = vec![Vec::new(); layout.rows];
        let text = self.text();
        let line = Line::parse(&text);
        let parts = Parts {
            closed: parts.closed || line.is_done(),
            ..parts
        };
        let runs = parts.runs(&line);
        let (mut runs, mut next) = (runs.into_iter().peekable(), 0);
        // A cluster is drawn whole, in the style of its first character.
        for (byte, g) in text.grapheme_indices(true) {
            let i = next;
            next += g.chars().count();
            while runs.next_if(|r| r.1 <= byte).is_some() {}
            let run = runs.peek().filter(|r| r.0 <= byte);
            let slot = if self.is_locked(i) {
                Slot::Muted
            } else {
                run.map_or(Slot::Text, |r| r.2)
            };
            let Some(row) = out.get_mut(layout.cell(i).row) else {
                continue;
            };
            match row.last_mut() {
                Some((text, last)) if *last == slot => text.push_str(g),
                Some(_) | None => row.push((g.to_owned(), slot)),
            }
        }
        out.into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|(text, slot)| Span::new(text, Some(slot)))
                    .collect()
            })
            .collect()
    }

    /// Moves the cursor to the row above or below, aiming at the column
    /// it had when the vertical moves began. Rows where the cursor
    /// cannot rest are passed over; on the first or last row nothing
    /// happens.
    pub(crate) fn vertical(&mut self, w: usize, up: bool) {
        let layout = self.layout(w);
        let from = layout.cell(self.cursor);
        let col = *self.col.get_or_insert(from.col);
        let rows: Vec<usize> = if up {
            (0..from.row).rev().collect()
        } else {
            (from.row + 1..layout.rows).collect()
        };
        let rests = self.rests();
        let found = rows.into_iter().find_map(|row| {
            let on = rests.iter().filter(|&&p| layout.cell(p).row == row);
            on.copied()
                .min_by_key(|&p| layout.cell(p).col.abs_diff(col))
        });
        if let Some(best) = found {
            self.cursor = best;
        }
    }
}

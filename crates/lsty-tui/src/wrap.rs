//! Text that wraps softly: where each unit falls on the rows, and the
//! rows of spans.

use unicode_segmentation::UnicodeSegmentation;

use crate::text::{Span, width_of};

/// Where a unit, or the cursor before it, is on the wrapped rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) row: usize,
    pub(crate) col: usize,
}

/// Where each of `len` units falls on rows, and the cursor after the
/// last (on the next row if this one is full). Row `r` is `width(r)`
/// cells wide. `unit(i)` is the cells of unit `i`, `None` for a space.
/// Rows break only at spaces: a word that would not leave the last cell
/// of its row free starts the next row; a unit that would pass `slack`
/// cells short of the width moves down, which cuts a word longer than a
/// row, and so does a unit at the end of a full row; a space that does
/// not fit goes on the next row.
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
        let mut over = spills(col, cells, w, slack);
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

/// Whether a unit at `col` must start the next row.
fn spills(col: usize, cells: Option<usize>, w: usize, slack: usize) -> bool {
    let edge = cells.map_or(w, |_| w.saturating_sub(slack));
    col >= w || col + cells.unwrap_or(1) > edge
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
    let cells = |i: usize| (!space(i)).then(|| width_of(units[i].1));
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

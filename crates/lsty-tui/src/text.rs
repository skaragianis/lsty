//! Text in terminal cells: widths, cutting and pieces of text that each
//! have a slot.

use std::borrow::Cow;

use lsty_core::{theme::Slot, visible::visible};
use ratatui::buffer::Buffer;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{sizes::Sizes, styles::Styles};

/// The ellipsis that ends a value that was cut.
pub(crate) const ELLIPSIS: &str = "…";
/// The horizontal rule of a frame.
pub(crate) const RULE: &str = "─";

/// Spaces to borrow from.
const SPACES: &str = concat!(
    "                                                                ",
    "                                                                ",
    "                                                                ",
    "                                                                ",
);

/// A piece of text in the style of one slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span<'a> {
    pub(crate) text: Cow<'a, str>,
    pub(crate) slot: Option<Slot>,
}

impl<'a> Span<'a> {
    pub(crate) fn new(
        text: impl Into<Cow<'a, str>>,
        slot: Option<Slot>,
    ) -> Self {
        Self {
            text: visible(text.into()),
            slot,
        }
    }

    /// `n` blanks in `slot`.
    pub(crate) fn blanks(n: usize, slot: Option<Slot>) -> Self {
        Self {
            text: blanks(n),
            slot,
        }
    }

    pub(crate) fn cells(&self) -> usize {
        width_of(&self.text)
    }
}

/// `n` spaces, borrowed when there are few.
pub(crate) fn blanks(n: usize) -> Cow<'static, str> {
    match SPACES.get(..n) {
        Some(spaces) => Cow::Borrowed(spaces),
        None => Cow::Owned(" ".repeat(n)),
    }
}

/// The first of `len` entries to show when `rows` fit: `top` moved the
/// least that keeps entry `at` in view, and never past the last page.
pub(crate) fn window(top: usize, at: usize, len: usize, rows: usize) -> usize {
    Sizes::flat(len, rows).window(top, at)
}

/// `top` moved by `by`, never past the last page of `len` entries when
/// `rows` fit.
pub(crate) fn scrolled(
    top: usize,
    by: isize,
    len: usize,
    rows: usize,
) -> usize {
    Sizes::flat(len, rows).scrolled(top, by)
}

/// The width of all the spans in cells.
pub(crate) fn width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(Span::cells).sum()
}

/// Where each grapheme cluster of `s` starts, and then where `s` ends, as
/// numbers of characters: the places a cursor may rest at.
pub(crate) fn edges(s: &str) -> Vec<usize> {
    let mut at = 0;
    let mut edges = Vec::new();
    for g in s.graphemes(true) {
        edges.push(at);
        at += g.chars().count();
    }
    edges.push(at);
    edges
}

/// The place, as a number of characters, where the cluster of `s` that
/// character `at` is in starts.
pub(crate) fn snap(s: &str, at: usize) -> usize {
    edges(s).into_iter().rev().find(|&e| e <= at).unwrap_or(0)
}

/// The longest start of `s` made of whole grapheme clusters that fits in
/// `w` cells.
pub(crate) fn prefix(s: &str, w: usize) -> &str {
    let mut used = 0;
    let mut end = 0;
    for (at, grapheme) in s.grapheme_indices(true) {
        used += cells_of(grapheme);
        if used > w {
            break;
        }
        end = at + grapheme.len();
    }
    s.get(..end).unwrap_or_default()
}

/// The longest end of `s` made of whole grapheme clusters that fits in
/// `w` cells.
pub(crate) fn suffix(s: &str, w: usize) -> &str {
    let mut used = 0;
    let mut start = s.len();
    for (at, grapheme) in s.grapheme_indices(true).rev() {
        used += cells_of(grapheme);
        if used > w {
            break;
        }
        start = at;
    }
    s.get(start..).unwrap_or_default()
}

/// `s` in `w` cells: whole, or its end behind an ellipsis.
pub(crate) fn ending(s: &str, w: usize) -> String {
    if width_of(s) <= w {
        return s.to_owned();
    }
    w.checked_sub(1)
        .map_or_else(String::new, |n| format!("{ELLIPSIS}{}", suffix(s, n)))
}

/// `s` in `w` cells: whole, or its start before an ellipsis.
pub(crate) fn head(s: &str, w: usize) -> String {
    if width_of(s) <= w {
        return s.to_owned();
    }
    w.checked_sub(1)
        .map_or_else(String::new, |n| format!("{}{ELLIPSIS}", prefix(s, n)))
}

/// The start of `text`, `n` cells at most, in the same kind of string.
fn shorten(text: Cow<'_, str>, n: usize) -> Cow<'_, str> {
    match text {
        Cow::Borrowed(s) => Cow::Borrowed(prefix(s, n)),
        Cow::Owned(s) => Cow::Owned(prefix(&s, n).to_owned()),
    }
}

/// Extends `spans` with blanks in `slot` up to `w` cells.
pub(crate) fn pad(spans: &mut Vec<Span<'_>>, w: usize, slot: Option<Slot>) {
    let gap = w.saturating_sub(width(spans));
    if gap > 0 {
        spans.push(Span::blanks(gap, slot));
    }
}

/// Shortens `spans` to `w` cells, ending with an ellipsis when it cuts
/// (one that already ends the cut serves).
pub(crate) fn fit(spans: Vec<Span<'_>>, w: usize) -> Vec<Span<'_>> {
    if w == 0 {
        return Vec::new();
    }
    if width(&spans) <= w {
        return spans;
    }
    let mut out = cut(spans, w - 1);
    let ends = out
        .iter()
        .rfind(|s| !s.text.is_empty())
        .is_some_and(|s| s.text.ends_with(ELLIPSIS));
    if let Some(last) = out.last_mut().filter(|_| !ends) {
        last.text.to_mut().push_str(ELLIPSIS);
    }
    out
}

/// Keeps the first `w` cells of `spans`, with no ellipsis.
pub(crate) fn cut(spans: Vec<Span<'_>>, mut w: usize) -> Vec<Span<'_>> {
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        let cells = span.cells();
        if cells <= w {
            w -= cells;
            out.push(span);
            continue;
        }
        out.push(Span::new(shorten(span.text, w), span.slot));
        break;
    }
    out
}

/// Writes `spans` from column `x` of row `y`, never past `limit` cells.
pub(crate) fn put(
    buf: &mut Buffer,
    at: (u16, u16),
    limit: usize,
    spans: &[Span<'_>],
    styles: &Styles,
) {
    let (mut x, y) = at;
    let end = usize::from(x) + limit;
    for span in spans {
        let room = end.saturating_sub(usize::from(x));
        if room == 0 {
            return;
        }
        let style = styles.get(span.slot);
        x = buf.set_stringn(x, y, &span.text, room, style).0;
    }
}

/// The cells `text` is drawn in: each grapheme cluster counted on its own,
/// as the terminal draws them (a joiner between clusters makes the
/// whole-string width less).
pub(crate) fn width_of(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    text.graphemes(true).map(cells_of).sum()
}

/// The cells a grapheme cluster takes as drawn: each control character is
/// drawn as a one-cell picture, so a CR LF takes two.
pub(crate) fn cells_of(g: &str) -> usize {
    if g.chars().any(char::is_control) {
        g.chars().count()
    } else {
        g.width()
    }
}

/// `left`, `title` cut to what fits, dashes up to `w` cells, `right`: the
/// title has its own slot, the corners and dashes have `line`.
pub(crate) fn titled_spans<'a>(
    (left, title, right): (&str, &'a str, &str),
    w: usize,
    (line, title_slot): (Option<Slot>, Option<Slot>),
) -> Vec<Span<'a>> {
    framed((left, vec![Span::new(title, title_slot)], right), w, line)
}

/// As `titled_spans`, with the title in spans of their own slots.
pub(crate) fn framed<'a>(
    (left, title, right): (&str, Vec<Span<'a>>, &str),
    w: usize,
    line: Option<Slot>,
) -> Vec<Span<'a>> {
    let room = w.saturating_sub(width_of(left) + width_of(right));
    let title = fit(title, room);
    let rest = RULE.repeat(room.saturating_sub(width(&title)));
    let mut spans = vec![Span::new(left.to_owned(), line)];
    spans.extend(title);
    spans.push(Span::new(format!("{rest}{right}"), line));
    spans
}

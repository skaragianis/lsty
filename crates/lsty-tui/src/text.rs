//! Text in terminal cells: widths, cutting and pieces of text that each
//! have a slot.

use std::borrow::Cow;

use lsty_core::{
    theme::Slot,
    visible::{is_raw, visible},
};
use ratatui::{
    buffer::{Buffer, CellWidth as _},
    style::Style,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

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

/// The longest start of `s` made of whole grapheme clusters that fits in
/// `w` cells.
pub(crate) fn prefix(s: &str, w: usize) -> &str {
    start_within(s, w).0
}

/// [`prefix`], and the cells it takes. Out of line, so that the callers
/// hold only their check for ASCII.
#[inline(never)]
fn start_within(s: &str, w: usize) -> (&str, usize) {
    let mut used = 0;
    let mut each = s.graphemes(true);
    while let Some(grapheme) = each.next() {
        let cells = cells_of(grapheme);
        if used + cells > w {
            let end = s.len() - each.as_str().len() - grapheme.len();
            return (&s[..end], used);
        }
        used += cells;
        // looked for only here, so that a rule costs no more for it
        let plain = match grapheme.len() {
            1 => plain_start(each.as_str(), w - used),
            _ => 0,
        };
        if plain > 0 {
            used += plain;
            each = each.as_str()[plain..].graphemes(true);
        }
    }
    (s, used)
}

/// How many characters of ASCII, `most` or fewer, `s` starts with that are
/// each a cluster of one cell: the last one before other text may be one with
/// its start. Most text holds few others, and a cluster costs far more to
/// find. No more of `s` is read, as it can be far longer than `most`.
fn plain_start(s: &str, most: usize) -> usize {
    let plain = |b: &u8| matches!(b, b' '..=b'~');
    let run = s.bytes().take(most).take_while(plain).count();
    match s.as_bytes().get(run) {
        Some(next) if !next.is_ascii() => run.saturating_sub(1),
        _ => run,
    }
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
    let mut each = spans.iter();
    if each
        .try_fold(w, |left, s| Some(left - within(&s.text, left)?))
        .is_some()
    {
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
        if let Some(cells) = within(&span.text, w) {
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
        x = if span.text.is_ascii() {
            let fits = room.min(span.text.len());
            put_ascii(buf, (x, y), &span.text[..fits], style)
        } else {
            buf.set_stringn(x, y, &span.text, room, style).0
        };
    }
}

/// What [`Buffer::set_stringn`] does for an ASCII `text` with no control
/// character, as a span has none: each character is a cell.
fn put_ascii(
    buf: &mut Buffer,
    (mut x, y): (u16, u16),
    mut text: &str,
    style: Style,
) -> u16 {
    let right = usize::from(buf.area.right().saturating_sub(x));
    for _ in 0..right.min(text.len()) {
        let (one, more) = text.split_at(1);
        buf[(x, y)].set_symbol(one).set_style(style);
        (x, text) = (x + 1, more);
    }
    x
}

/// The cells `text` is drawn in: each grapheme cluster counted on its own,
/// as the terminal draws them (a joiner between clusters makes the
/// whole-string width less).
pub(crate) fn width_of(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        start_within(text, usize::MAX).1
    }
}

/// The cells `text` is drawn in, if they are at most `w`: a message can be
/// far longer than its line, and is not read to its end then.
fn within(text: &str, w: usize) -> Option<usize> {
    if text.is_ascii() {
        return Some(text.len()).filter(|&cells| cells <= w);
    }
    let (start, cells) = start_within(text, w);
    (start.len() == text.len()).then_some(cells)
}

/// The cells the grapheme cluster `g` takes as drawn. A cluster of one
/// character is measured by that character, which costs less than text.
pub(crate) fn cells_of(g: &str) -> usize {
    let mut rest = g.chars();
    match (rest.next(), rest.as_str()) {
        (None, _) => 0,
        (Some(c), "") => cells_of_char(c),
        // CR LF, two pictures, or a sound mark in a cell of its own
        (Some(c), "\n" | "\u{ff9e}" | "\u{ff9f}") => cells_of_char(c) + 1,
        (Some(c), rest) => cells_of_several(g, c, rest),
    }
}

/// [`cells_of`] for the cluster `g` of `first` and `rest`. `cell_width`
/// walks the characters again to count the sound marks, so only a cluster
/// that has one pays for it. Out of line, so that the callers hold only the
/// cheap cases.
#[inline(never)]
fn cells_of_several(g: &str, first: char, rest: &str) -> usize {
    if is_sound_mark(first) || rest.contains(is_sound_mark) {
        usize::from(g.cell_width())
    } else {
        g.width()
    }
}

/// The cells `c` takes as drawn: one for the picture of a raw character
/// and for a half-width sound mark, which `width` leaves out.
fn cells_of_char(c: char) -> usize {
    if is_raw(c) || is_sound_mark(c) {
        1
    } else {
        c.width().unwrap_or(0)
    }
}

/// Whether `c` is a half-width sound mark.
fn is_sound_mark(c: char) -> bool {
    matches!(c, '\u{ff9e}' | '\u{ff9f}')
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

/// How many bytes `a` and `b` start with alike.
pub(crate) fn shared(a: &[u8], b: &[u8]) -> usize {
    if a.first() != b.first() {
        return 0;
    }
    // most edits add to the line, or take that off again
    if b.starts_with(a) || a.starts_with(b) {
        return a.len().min(b.len());
    }
    let (whole, _) = a.as_chunks::<16>();
    let whole = whole.iter().zip(b.as_chunks::<16>().0);
    let whole = 16 * whole.take_while(|(a, b)| a == b).count();
    let rest = a[whole..].iter().zip(&b[whole..]);
    whole + rest.take_while(|(a, b)| a == b).count()
}

/// How many bytes `a` and `b` end with alike.
pub(crate) fn shared_end(a: &[u8], b: &[u8]) -> usize {
    if a.last() != b.last() {
        return 0;
    }
    if b.ends_with(a) || a.ends_with(b) {
        return a.len().min(b.len());
    }
    let (_, whole) = a.as_rchunks::<16>();
    let whole = whole.iter().rev().zip(b.as_rchunks::<16>().1.iter().rev());
    let whole = 16 * whole.take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[..a.len() - whole], &b[..b.len() - whole]);
    let rest = a.iter().rev().zip(b.iter().rev());
    whole + rest.take_while(|(a, b)| a == b).count()
}

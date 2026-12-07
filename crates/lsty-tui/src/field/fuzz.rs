//! The property the fuzz target `field_ops` checks: a run of edits,
//! clicks, row moves, completions and pastes over a field whose text is
//! heavy with grapheme clusters, each step checked against the rules of
//! a field; and the helpers that cut text to a width, over the same text.

use std::ops::Range;

use lsty_core::{
    keys::{Action, Mods, Named, Stroke},
    theme::Parts,
    visible::visible,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{Field, is_sep};
use crate::{
    cmdline::split_line,
    cmdpool::filter_span,
    search::alternative,
    segments::line_field,
    text::{ELLIPSIS, Span, cut, edges, ending, fit, head, prefix, suffix},
    wrap::Layout,
};

/// The characters typed, mostly the hard cases. A byte picks one by its
/// remainder of the length, which the type fixes: the saved seeds depend
/// on it, so an entry is never added or moved here. No CR: CR LF reaches
/// no field (a task line holds no line break, a key drops a control
/// character, a paste makes CR LF one space).
const CHARS: [char; 20] = [
    'a',
    'b',
    ' ',
    '\t',
    '\u{301}',
    '\u{200D}',
    '\u{1F469}',
    '\u{1F467}',
    '\u{1F468}',
    '\u{1F1EC}',
    '\u{1F1E7}',
    '\u{FE0F}',
    '日',
    '\u{1100}',
    '\u{1161}',
    '\u{11A8}',
    '\u{600}',
    '|',
    '\n',
    '\u{7}',
];

/// Words that a piece may be besides one of `CHARS`, fixed like it.
const WORDS: [&str; 6] =
    ["id:", "dep:a", "dep:b", "x ", "2026-01-02 ", ELLIPSIS];

/// What a done task starts with: the done mark and its date.
const DONE: &str = "x 2026-01-02 ";

/// What a `:` line that reads a filter term starts with.
const COMMAND: &str = "ls --filter=";

/// The editing actions, fixed like `CHARS`.
const EDITS: [Action; 11] = [
    Action::CursorLeft,
    Action::CursorRight,
    Action::WordBack,
    Action::WordForward,
    Action::LineStart,
    Action::LineEnd,
    Action::DeleteChar,
    Action::DeleteWordBack,
    Action::DeleteWordForward,
    Action::DeleteToStart,
    Action::DeleteToEnd,
];

/// The piece of text a byte picks: one of `CHARS`, else one of `WORDS`.
fn piece(b: usize) -> String {
    let i = b % (CHARS.len() + WORDS.len());
    CHARS
        .get(i)
        .map_or_else(|| WORDS[i - CHARS.len()].to_owned(), char::to_string)
}

/// Which field it is, as the field's completion depends on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A task line in INSERT mode, drawn on rows.
    Insert,
    /// The `/` line, drawn on one line as the `:` line is.
    Search,
    /// The `:` line.
    Command,
}

/// A field, its rows' width and what was true of it when it opened.
struct Run {
    field: Field,
    w: usize,
    kind: Kind,
    /// The text of each read-only token as the field opened.
    tokens: Vec<String>,
    trail: Vec<String>,
}

/// Builds a field from `data`, then does each step it names, checking
/// the rules of a field after each; the start text also goes through the
/// helpers that cut text to a width.
///
/// The first byte picks the field, one bit each: a task line opened for
/// INSERT rather than a prompt (1), the done mark and a date before the
/// text (2), an `id:` after it (4), a `:` line's command before it, and
/// a prompt the `:` line rather than the `/` line (8); a `:` line's
/// range before all that (64).
/// The second is the width: of a row, 1 to 40, and for the helpers, 0 to
/// 40. The third is where the cursor starts; the fourth, modulo 24, how
/// many bytes follow it, each a piece of the text (see `piece`). Each
/// byte after those is a step (see `step`).
///
/// # Panics
///
/// When a step breaks a rule.
pub fn field_property(data: &[u8]) {
    let [setup, w, at, count, rest @ ..] = data else {
        return;
    };
    let (picked, steps) =
        rest.split_at(usize::from(count % 24).min(rest.len()));
    let parts: Vec<String> =
        picked.iter().map(|&b| piece(usize::from(b))).collect();
    cuts_hold(&parts, usize::from(*w) % 41);
    let w = 1 + usize::from(*w) % 40;
    let text = start_text(&parts, *setup);
    let at = usize::from(*at) % (text.chars().count() + 1);
    let kind = match (setup & 1, setup & 8) {
        (1, _) => Kind::Insert,
        (_, 0) => Kind::Search,
        _ => Kind::Command,
    };
    let field = if kind == Kind::Insert {
        line_field(&text, at)
    } else {
        Field::new(&text)
    };
    let tokens = field.ro.iter().map(|r| field.slice(r.start, r.end));
    let mut run = Run {
        tokens: tokens.collect(),
        trail: vec![format!("{text:?} w {w} at {at}")],
        field,
        w,
        kind,
    };
    run.check();
    let mut bytes = steps.iter().copied();
    while let Some(op) = bytes.next() {
        run.step(op, &mut bytes);
        run.check();
    }
}

/// The text a field starts with: the `parts`, what the first byte `setup`
/// puts before and after them, and no line break in a task line (a step
/// may still put one in).
fn start_text(parts: &[String], setup: u8) -> String {
    let mut text = parts.concat();
    if setup & 1 != 0 {
        text.retain(|c| c != '\n');
    }
    for (bit, start) in [(8, COMMAND), (2, DONE), (64, "'<,'>")] {
        if setup & bit != 0 {
            text.insert_str(0, start);
        }
    }
    if setup & 4 != 0 {
        text.push_str(" id:a");
    }
    text
}

impl Run {
    /// Does the step `op` names, taking the bytes it needs: a typed
    /// character, `<BS>`, `<C-h>`, `<Del>`, an editing action, a paste,
    /// a click, a row up or down, a completion as the field's kind does
    /// it, a swap of a `dep:` word, or a typed piece.
    fn step(&mut self, op: u8, bytes: &mut impl Iterator<Item = u8>) {
        let mut next = || usize::from(bytes.next().unwrap_or(0));
        let ctrl_h = Stroke::char('h').with_mods(Mods::NONE.with(Mods::CTRL));
        let op = op % 23;
        match op {
            0 => self.typed(&CHARS[next() % CHARS.len()].to_string()),
            1 => self.stroke(Stroke::named(Named::Bs), "<BS>"),
            2 => self.stroke(ctrl_h, "<C-h>"),
            3 => self.stroke(Stroke::named(Named::Del), "<Del>"),
            4..=14 => self.act(EDITS[usize::from(op - 4)]),
            15 => {
                let count = next() % 8;
                let text: String = (0..count).map(|_| piece(next())).collect();
                self.paste(&text);
            }
            16 => self.click(next(), next()),
            17 | 18 => self.vertical(op == 17),
            19 | 20 => self.complete(&piece(next())),
            21 => self.swap(CHARS[next() % 2], CHARS[next() % 2]),
            _ => self.typed(&piece(next())),
        }
    }

    /// Puts `dep:to` in place of each `dep:from`, as a taken id is
    /// swapped for a fresh one.
    fn swap(&mut self, from: char, to: char) {
        self.trail.push(format!("swap dep:{from} dep:{to}"));
        self.field
            .swap_token(&format!("dep:{from}"), &format!("dep:{to}"));
    }

    /// Types each character of `text` as a key.
    fn typed(&mut self, text: &str) {
        self.trail.push(format!("type {text:?}"));
        for c in text.chars() {
            self.field.typed(Stroke::char(c));
        }
    }

    fn stroke(&mut self, stroke: Stroke, name: &str) {
        self.trail.push(name.to_owned());
        self.field.typed(stroke);
    }

    fn paste(&mut self, text: &str) {
        self.trail.push(format!("paste {text:?}"));
        self.field.paste(text);
    }

    /// Rule 7: `acts(a)` is true exactly when `act(a)` changes the text
    /// or the cursor. `acts` runs `act` on a copy today, so this guards a
    /// change to it.
    fn act(&mut self, action: Action) {
        self.trail.push(format!("{action}"));
        let acts = self.field.acts(action);
        let was = (self.field.text.clone(), self.field.cursor);
        self.field.act(action);
        let moved = was != (self.field.text.clone(), self.field.cursor);
        assert_eq!(acts, moved, "rule 7 {:?}", self.trail);
    }

    /// Rule 5: a click on a row and column, as the mouse puts the
    /// cursor, lands on a rest. On a read-only token (the cluster drawn
    /// there, or the row's last one left of the cell) it lands on the
    /// token's edge nearer in characters, on any row. Elsewhere it lands
    /// on the rest of the row clicked nearest the cell, the cursor at a
    /// rest covering the cluster after it.
    fn click(&mut self, row: usize, col: usize) {
        let layout = self.field.layout(self.w);
        let (row, col) = (row % layout.rows, col % (self.w + 1));
        self.trail.push(format!("click {row} {col}"));
        let at = self.field.place_at(self.w, row, col);
        self.field.put_cursor(at);
        let rests = self.field.rests();
        assert!(rests.contains(&at), "rule 5 {:?}", self.trail);
        let text = self.field.text();
        let all = clusters(&text, &layout);
        let on_row = all.iter().filter(|c| c.row == row);
        let hit = on_row.take_while(|c| c.col <= col).last();
        let token = hit.and_then(|c| {
            let p = c.chars.start;
            let r = self.field.ro.iter().find(|r| r.contains(&p))?;
            // Each edge, or where the cursor rests for it: the rest before
            // the start, the rest after the end.
            let start = rests.iter().rfind(|&&e| e <= r.start);
            let end = rests.iter().find(|&&e| e >= r.end);
            let edges = [(p - r.start, start), (r.end - p, end)];
            let edges = edges.into_iter().filter_map(|(d, e)| Some((d, *e?)));
            Some(edges.collect::<Vec<_>>())
        });
        let near = if let Some(edges) = token {
            let best = edges.iter().map(|(d, _)| d).min();
            edges.iter().any(|&(d, e)| e == at && Some(&d) == best)
        } else {
            // How far the cell clicked is from the cells the cursor
            // covers at `p`, if `p` is on the row clicked.
            let off = |p: usize| {
                let cell = layout.cell(p);
                let cluster = all.iter().find(|c| c.chars.start == p);
                let wide = cluster.map_or(1, |c| c.cells.max(1));
                let end = cell.col + wide - 1;
                let off =
                    cell.col.saturating_sub(col) + col.saturating_sub(end);
                (cell.row == row).then_some(off)
            };
            let best = rests.iter().filter_map(|&p| off(p)).min();
            best.is_some() && off(at) == best
        };
        assert!(near, "rule 5 nearest {:?}", self.trail);
    }

    /// Rule 6: a row up or down lands on a rest.
    fn vertical(&mut self, up: bool) {
        self.trail.push(if up { "up" } else { "down" }.to_owned());
        self.field.vertical(self.w, up);
        let rests = self.field.rests();
        assert!(
            rests.contains(&self.field.cursor),
            "rule 6 {:?}",
            self.trail
        );
    }

    /// Puts `word` in place of what is completed, as the field's kind
    /// does: on the `/` line, the alternative of the word under the
    /// cursor; on the `:` line, the alternative of the filter term under
    /// it, or else the word under it after the command; in INSERT mode,
    /// the word before the cursor. No candidate is offered for a word that
    /// holds a read-only token: the `id:` and the done mark are never
    /// completed.
    ///
    /// Rule 12: each span handed out on the way starts and ends at a
    /// cluster edge.
    fn complete(&mut self, word: &str) {
        let field = &self.field;
        let skip = split_line(&field.text()).0.unwrap_or(0);
        let term = match self.kind {
            Kind::Search => Some(field.word_span()),
            Kind::Command => filter_span(field, skip),
            Kind::Insert => None,
        };
        let span = match (&term, self.kind) {
            (Some(term), _) => alternative(field, term),
            (None, Kind::Command) => field.word_span_after(skip),
            (None, _) => match field.word_before() {
                Some((from, _)) => from..field.cursor,
                None => return,
            },
        };
        self.trail.push(format!(
            "complete {:?} {term:?} {span:?} {word:?}",
            self.kind
        ));
        let text = field.text();
        let edges = edges(&text);
        for s in term.iter().chain([&span]) {
            let held = edges.contains(&s.start) && edges.contains(&s.end);
            assert!(held, "rule 12 {s:?} {text:?} {:?}", self.trail);
        }
        if span.clone().any(|at| field.is_locked(at)) {
            return;
        }
        self.field.replace(span.start, span.end, word);
    }

    /// Checks every rule of the field as it is now.
    fn check(&self) {
        let field = &self.field;
        let trail = &self.trail;
        let rests = field.rests();
        // Rule 1: the cursor rests at a cluster edge, at or after the
        // floor, not inside a read-only token.
        let text = field.text();
        let inside = field
            .ro
            .iter()
            .any(|r| r.start < field.cursor && field.cursor < r.end);
        assert!(
            edges(&text).contains(&field.cursor)
                && field.cursor >= field.floor
                && !inside,
            "rule 1 cursor {} {trail:?}",
            field.cursor
        );
        assert!(rests.contains(&field.cursor), "rule 1 rests {trail:?}");
        self.tokens_hold();
        // Rule 8: opening the field again gives the same field.
        let again =
            Field::locked(&text, field.ro.clone(), field.floor, field.cursor);
        assert_eq!(
            (&again.text, again.cursor, &again.ro, again.floor),
            (&field.text, field.cursor, &field.ro, field.floor),
            "rule 8 {trail:?}"
        );
        let layout = field.layout(self.w);
        let all = clusters(&text, &layout);
        self.rows_hold(&layout, &all);
        self.breaks_hold(&all);
    }

    /// Rules 2 and 3: each read-only token reads as it did when the
    /// field opened, in the same order, apart and inside the text; and a
    /// space keeps it from free text: after it unless it ends in one,
    /// and before it likewise.
    fn tokens_hold(&self) {
        let field = &self.field;
        let trail = &self.trail;
        let now: Vec<String> = field
            .ro
            .iter()
            .map(|r| field.slice(r.start, r.end))
            .collect();
        assert_eq!(now, self.tokens, "rule 2 {trail:?}");
        let mut end = 0;
        for r in &field.ro {
            assert!(
                end <= r.start && r.end <= field.text.len(),
                "rule 2 {trail:?}"
            );
            end = r.end;
            let spaced =
                |at: usize| field.text.get(at).is_none_or(|&c| is_sep(c));
            let ends_in_space = spaced(r.end - 1);
            let before = r.start == 0 || spaced(r.start - 1);
            assert!(
                ends_in_space || before && spaced(r.end),
                "rule 3 {r:?} {trail:?}"
            );
        }
    }

    /// Rule 4: every character of a cluster is on one row; the cursor
    /// stands as `cursor_holds` says; a row is no wider than the width
    /// unless it holds one cluster that is; the rows as drawn give the
    /// text.
    fn rows_hold(&self, layout: &Layout, all: &[Cluster<'_>]) {
        let field = &self.field;
        let trail = &self.trail;
        for c in all {
            let rows = c.chars.clone().map(|i| layout.cell(i).row);
            assert!(
                rows.into_iter().all(|r| r == c.row),
                "rule 4 split {c:?} {trail:?}"
            );
        }
        self.cursor_holds(layout, all);
        let shown_rows = field.lines(self.w, Parts::default());
        assert_eq!(shown_rows.len(), layout.rows, "rule 4 rows {trail:?}");
        for (row, spans) in shown_rows.iter().enumerate() {
            let on: Vec<&Cluster<'_>> =
                all.iter().filter(|c| c.row == row).collect();
            let seen: Vec<_> = on.iter().filter(|c| c.cells > 0).collect();
            let wide = matches!(seen.as_slice(), [one] if one.cells > self.w);
            let cells: usize = spans.iter().map(|s| drawn(&s.text)).sum();
            assert!(cells <= self.w || wide, "rule 4 width {row} {trail:?}");
            let shown: String =
                spans.iter().map(|s| s.text.as_ref()).collect();
            let kept: String = on.iter().map(|c| c.text).collect();
            assert_eq!(
                shown,
                visible(kept.into()),
                "rule 4 text {row} {trail:?}"
            );
        }
    }

    /// Rule 4 for the cursor: it stands after the cells drawn before it
    /// on its row; in a prompt, drawn on one line, after all those
    /// before it.
    fn cursor_holds(&self, layout: &Layout, all: &[Cluster<'_>]) {
        let field = &self.field;
        let trail = &self.trail;
        let cursor = layout.cell(field.cursor);
        let before = all
            .iter()
            .filter(|c| c.row == cursor.row && c.chars.end <= field.cursor);
        let cells: usize = before.map(|c| c.cells).sum();
        assert_eq!(cursor.col, cells, "rule 4 cursor {trail:?}");
        if self.kind != Kind::Insert {
            let drawn_before = drawn(&field.slice(0, field.cursor));
            assert_eq!(field.cells(), drawn_before, "rule 4 prompt {trail:?}");
        }
    }

    /// Rule 11: rows break only between words, or inside a word wider
    /// than a row; and no break is early or late: what starts a row did
    /// not fit at the end of the row above, and a word after a space on
    /// a row fits there, the last cell of a row kept free for a word.
    fn breaks_hold(&self, all: &[Cluster<'_>]) {
        let trail = &self.trail;
        // The cells of the word that starts at cluster `k`.
        let word = |k: usize| -> usize {
            let rest = all[k..].iter().take_while(|c| !c.space);
            rest.map(|c| c.cells).sum()
        };
        for (k, pair) in all.windows(2).enumerate() {
            let [prev, c] = pair else { continue };
            let end = prev.col + prev.cells;
            if c.row == prev.row {
                let late =
                    prev.space && !c.space && c.col + word(k + 1) >= self.w;
                assert!(!late, "rule 11 late break before {k} {trail:?}");
                continue;
            }
            let fits = match (prev.space, c.space) {
                (_, true) => end < self.w,
                (true, false) => end + word(k + 1) < self.w,
                (false, false) => {
                    let start = all[..k]
                        .iter()
                        .rposition(|c| c.space)
                        .map_or(0, |i| i + 1);
                    let long = word(start) > self.w && all[start].col == 0;
                    assert!(long, "rule 11 inside a word {k} {trail:?}");
                    end + c.cells <= self.w
                }
            };
            assert!(!fits, "rule 11 early break before {k} {trail:?}");
        }
    }
}

/// A grapheme cluster of the text and where it is.
#[derive(Debug)]
struct Cluster<'a> {
    text: &'a str,
    /// Its characters.
    chars: Range<usize>,
    row: usize,
    col: usize,
    /// The cells it is drawn in.
    cells: usize,
    /// Whether it is a space: one that starts with a space.
    space: bool,
}

/// The cells `text` is drawn in: each cluster of it as shown, one by one.
fn drawn(text: &str) -> usize {
    visible(text.into())
        .graphemes(true)
        .map(UnicodeWidthStr::width)
        .sum()
}

/// The clusters of `text` and where `layout` puts them.
fn clusters<'a>(text: &'a str, layout: &Layout) -> Vec<Cluster<'a>> {
    let mut at = 0;
    text.graphemes(true)
        .map(|g| {
            let chars = at..at + g.chars().count();
            at = chars.end;
            let cell = layout.cell(chars.start);
            Cluster {
                text: g,
                chars,
                row: cell.row,
                col: cell.col,
                cells: drawn(g),
                space: g.starts_with(' '),
            }
        })
        .collect()
}

/// How many of `clusters`, from the first, fit in `w` cells as drawn.
fn longest<'a>(
    clusters: impl IntoIterator<Item = &'a str>,
    w: usize,
) -> usize {
    let mut left = Some(w);
    clusters
        .into_iter()
        .take_while(|g| {
            left = left.and_then(|l| l.checked_sub(drawn(g)));
            left.is_some()
        })
        .count()
}

/// Rules 9 and 10: each helper that cuts text to `w` cells keeps a run
/// of whole clusters of its input, no wider than `w` unless one cluster
/// is, and the longest such run; an ellipsis takes a cell of it.
fn cuts_hold(parts: &[String], w: usize) {
    let text = parts.concat();
    let s = text.as_str();
    let clusters: Vec<&str> = s.graphemes(true).collect();
    let n = clusters.len();
    let start = |w| clusters[..longest(clusters.iter().copied(), w)].concat();
    let end = |w| {
        let k = longest(clusters.iter().rev().copied(), w);
        clusters[n - k..].concat()
    };
    assert_eq!(prefix(s, w), start(w), "rule 9/10 prefix {s:?} {w}");
    assert_eq!(suffix(s, w), end(w), "rule 9/10 suffix {s:?} {w}");
    let whole = longest(clusters.iter().copied(), w) == n;
    let marked = |kept: String| {
        if whole {
            text.clone()
        } else if w == 0 {
            String::new()
        } else {
            kept
        }
    };
    let headed = marked(start(w.saturating_sub(1)) + ELLIPSIS);
    assert_eq!(head(s, w), headed, "rule 9/10 head {s:?} {w}");
    let ended = marked(format!("{ELLIPSIS}{}", end(w.saturating_sub(1))));
    assert_eq!(ending(s, w), ended, "rule 9/10 ending {s:?} {w}");
    spans_hold(parts, w);
}

/// Rules 9 and 10 for `cut` and `fit`, which take spans: each span kept
/// is the input span or, the last, a start of it made of whole clusters;
/// `fit` adds an ellipsis unless one already ends what it keeps.
fn spans_hold(parts: &[String], w: usize) {
    let spans = || {
        parts
            .iter()
            .map(|p| Span::new(p.as_str(), None))
            .collect::<Vec<_>>()
    };
    let all = spans();
    let kept = |w: usize| {
        let mut left = w;
        let mut out = Vec::new();
        for span in &all {
            let clusters: Vec<&str> = span.text.graphemes(true).collect();
            let k = longest(clusters.iter().copied(), left);
            out.push(clusters[..k].concat());
            if k < clusters.len() {
                break;
            }
            left -= drawn(&span.text);
        }
        out
    };
    let texts = |spans: Vec<Span<'_>>| {
        spans
            .into_iter()
            .map(|s| s.text.into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        texts(cut(spans(), w)),
        kept(w),
        "rule 9/10 cut {parts:?} {w}"
    );
    let wide: usize = all.iter().map(|s| drawn(&s.text)).sum();
    let fitted = if w == 0 {
        Vec::new()
    } else if wide <= w {
        texts(spans())
    } else {
        let mut out = kept(w - 1);
        let ends = out.iter().rfind(|t| !t.is_empty());
        if !ends.is_some_and(|t| t.ends_with(ELLIPSIS))
            && let Some(last) = out.last_mut()
        {
            last.push_str(ELLIPSIS);
        }
        out
    };
    assert_eq!(
        texts(fit(spans(), w)),
        fitted,
        "rule 9/10 fit {parts:?} {w}"
    );
}

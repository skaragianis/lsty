//! The property the fuzz target `field_ops` checks: a run of edits,
//! clicks, row moves, completions and pastes over a field whose text is
//! heavy with grapheme clusters, each step checked against the rules of
//! a field; and the helpers that cut text to a width, over the same text.

use std::ops::Range;

use lsty_core::{
    keys::{Action, Mods, Named, Stroke},
    theme::Parts,
    todotxt::Line,
    visible::visible,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{Field, Piece, Stop, is_sep, layout::Layout};
use crate::{
    cmdpool::filter_span,
    complete::Candidate,
    line::after_range,
    prompt::Completion,
    search::alternative,
    segments::{Segments, cluster_edges, line_field},
    text::{ELLIPSIS, Span, cut, ending, fit, head, prefix, suffix, width_of},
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

/// How many separators end `bytes`.
fn run(bytes: &[u8]) -> usize {
    let sep = |b: &&u8| is_sep(char::from(**b));
    bytes.iter().rev().take_while(sep).count()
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
    /// The bytes before the first place the cursor may take, as the
    /// field opened.
    floor: usize,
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
    let at = text.char_indices().nth(at).map_or(text.len(), |c| c.0);
    let kind = match (setup & 1, setup & 8) {
        (1, _) => Kind::Insert,
        (_, 0) => Kind::Search,
        _ => Kind::Command,
    };
    let (field, floor) = if kind == Kind::Insert {
        (line_field(&text, at, true), Segments::of(&text, true).floor)
    } else {
        (Field::locked(&text, &[], 0, at), 0)
    };
    let locked = tokens(&field);
    if kind == Kind::Insert && setup & 4 != 0 {
        // The first `id:` of the line, the appended one if no other.
        let line = Line::parse(&text);
        let id = line.tokens().find(|t| t.is_tag(b"id"));
        let held = id.is_some_and(|t| {
            let end = t.start + t.text.len();
            locked.iter().any(|r| r.start <= t.start && end <= r.end)
        });
        assert!(held, "the first id is not a locked token: {text:?}");
    }
    let tokens: Vec<String> =
        locked.into_iter().map(|r| text[r].to_owned()).collect();
    let mut run = Run {
        tokens,
        floor,
        trail: vec![format!("{text:?} w {w} at {at}")],
        field,
        w,
        kind,
    };
    run.check();
    let mut bytes = steps.iter().copied();
    while let Some(op) = bytes.next() {
        run.checked(op, &mut bytes);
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
    /// Does the step `op` names, then checks every rule.
    fn checked(&mut self, op: u8, bytes: &mut impl Iterator<Item = u8>) {
        let before = self.gaps();
        self.step(op, bytes);
        self.check();
        self.gaps_hold(&before);
    }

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
            19 | 20 => {
                let b = next();
                self.complete(&piece(b), &piece(b / 10), op == 20);
            }
            21 => self
                .swap(CHARS[next() % 2], ["dep:a", "dep:b", ""][next() % 3]),
            _ => self.typed(&piece(next())),
        }
    }

    /// Puts `to` in place of each `dep:from`, as a taken id is swapped
    /// for a fresh one, or taken away.
    fn swap(&mut self, from: char, to: &str) {
        self.trail.push(format!("swap dep:{from} {to:?}"));
        self.field.swap_token(&format!("dep:{from}"), to);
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
        let was = (self.field.text().to_owned(), self.field.cursor);
        self.field.act(action);
        let moved = was != (self.field.text().to_owned(), self.field.cursor);
        assert_eq!(acts, moved, "rule 7 {:?}", self.trail);
    }

    /// Rule 5: a click on a row and column, as the mouse puts the
    /// cursor, lands on a rest. On a read-only token (the cluster drawn
    /// there, or the row's last one left of the cell) it lands on the
    /// token's edge nearer the cell clicked (the cells before it, or all
    /// of the cluster for a cell right of it, against those from it to
    /// the end; the start at a tie), on any row. Elsewhere it lands on
    /// the rest of the row clicked nearest the cell, the later of equals,
    /// the cursor at a rest covering the cluster after it.
    fn click(&mut self, row: usize, col: usize) {
        let layout = self.field.layout(self.w);
        let (row, col) = (row % layout.rows, col % (self.w + 1));
        self.trail.push(format!("click {row} {col}"));
        self.field.place(self.field.place_at(self.w, row, col));
        let rests = self.rests();
        let at = self.field.byte(self.field.cursor);
        assert!(rests.contains(&at), "rule 5 {:?}", self.trail);
        let text = self.field.text();
        let cells = |r: Range<usize>| width_of(&text[r]);
        let all = clusters(&self.field, &layout);
        let on_row = all.iter().filter(|c| c.row == row);
        let hit = on_row.take_while(|c| c.col <= col).last();
        let token = hit.and_then(|c| {
            let mut tokens = tokens(&self.field).into_iter();
            let r = tokens.find(|r| r.contains(&c.bytes.start))?;
            // The cells before the one clicked: right of the cluster is
            // after it, or after the token's end when marks glued on
            // after the token are drawn in it.
            let total = cells(r.clone());
            let into = (col - c.col).min(c.cells);
            let before = (cells(r.start..c.bytes.start) + into).min(total);
            // Each edge, or where the cursor rests for it: the rest before
            // the start, the rest after the end.
            let start = rests.iter().rfind(|&&e| e <= r.start);
            let end = rests.iter().find(|&&e| e >= r.end);
            let edges = [(before, start), (total - before, end)];
            let edges = edges.into_iter().filter_map(|(d, e)| Some((d, *e?)));
            Some(edges.collect::<Vec<_>>())
        });
        let near = if let Some(edges) = token {
            let best = edges.iter().min_by_key(|(d, _)| *d);
            best.is_some_and(|&(_, e)| e == at)
        } else {
            // How far the cell clicked is from the cells the cursor
            // covers at `p`, if `p` is on the row clicked.
            let end = all.last().map_or(0, |c| c.bytes.end);
            let off = |p: usize| {
                let i = all.binary_search_by_key(&p, |c| c.bytes.start).ok();
                let i = i.or_else(|| (p == end).then_some(all.len()))?;
                let cell = layout.at[i];
                let wide = all.get(i).map_or(1, |c| c.cells.max(1));
                let last = cell.col + wide - 1;
                let off =
                    cell.col.saturating_sub(col) + col.saturating_sub(last);
                (cell.row == row).then_some(off)
            };
            let best = rests.iter().rev().filter_map(|&p| Some((off(p)?, p)));
            best.min_by_key(|b| b.0).is_some_and(|b| b.1 == at)
        };
        assert!(near, "rule 5 nearest {:?}", self.trail);
    }

    /// The places the cursor may rest at, as bytes: the edges of the
    /// clusters of the text, not before the floor and not inside a
    /// read-only token.
    fn rests(&self) -> Vec<usize> {
        let tokens = tokens(&self.field);
        let mut edges = cluster_edges(self.field.text());
        edges.retain(|&e| {
            let inside = tokens.iter().any(|r| r.start < e && e < r.end);
            e >= self.floor && !inside
        });
        edges
    }

    /// Rule 6: a row up or down lands on a rest.
    fn vertical(&mut self, up: bool) {
        self.trail.push(if up { "up" } else { "down" }.to_owned());
        self.field.vertical(self.w, up);
        let at = self.field.byte(self.field.cursor);
        assert!(self.rests().contains(&at), "rule 6 {:?}", self.trail);
    }

    /// Puts `word` in place of what is completed, as the field's kind
    /// does: on the `/` line, the alternative of the word under the
    /// cursor; on the `:` line, the alternative of the filter term under
    /// it, or else the word under it after the command; in INSERT mode,
    /// the word before the cursor. No candidate is offered for a word that
    /// holds a read-only token: the `id:` and the done mark are never
    /// completed.
    ///
    /// Rule 12: on the `/` and `:` lines, `<Tab>` and `<S-Tab>` go round
    /// the candidates `word` and `other` and the word as typed; at each
    /// step the text is the text as it was with that word in place of
    /// the one typed; the cursor is after a candidate, at the first rest
    /// at or after its end (a word can join the cluster after it), and
    /// where it was left on the word as typed.
    /// The round ends on a candidate when `ends_on` says so.
    fn complete(&mut self, word: &str, other: &str, ends_on: bool) {
        let field = &self.field;
        let skip = after_range(field);
        let term = match self.kind {
            Kind::Search => Some(field.word_span()),
            Kind::Command => filter_span(field, skip),
            Kind::Insert => None,
        };
        let span = match (&term, self.kind) {
            (Some(term), _) => alternative(field, term),
            (None, Kind::Command) => field.word_span_after(skip),
            (None, _) => field.word_before(),
        };
        self.trail.push(format!(
            "complete {:?} {term:?} {span:?} {word:?} {other:?} {ends_on}",
            self.kind
        ));
        if field.pieces[span.start.0..span.end.0]
            .iter()
            .any(Piece::locked)
        {
            return;
        }
        if self.kind == Kind::Insert {
            return self.field.splice(span, word);
        }
        self.round(span, [word, other], ends_on);
    }

    /// Rule 12 (see `complete`) for the places `span` of the field and
    /// the candidates `cands`, in order.
    fn round(&mut self, span: Range<Stop>, cands: [&str; 2], ends_on: bool) {
        let typed = self.field.byte(span.start)..self.field.byte(span.end);
        let list = cands.map(|w| Candidate::plain(w.to_owned()));
        let mut comp = Completion::new(&self.field, span, list.into());
        let text = self.field.text().to_owned();
        let (head, word, tail) = (
            &text[..typed.start],
            &text[typed.clone()],
            &text[typed.end..],
        );
        let left = self.field.byte(self.field.cursor);
        let walk = [1, 1, 1, 1, -1, -1, -1, -1, 1];
        let mut at = 0_usize;
        for by in &walk[..walk.len() - usize::from(!ends_on)] {
            comp.step(&mut self.field, *by);
            // The typed word, then each candidate, round and round.
            at = (at + 3).wrapping_add_signed(*by) % 3;
            let shown = at.checked_sub(1).map_or(word, |i| cands[i]);
            let want = format!("{head}{shown}{tail}");
            assert_eq!(self.field.text(), want, "rule 12 {:?}", self.trail);
            let cursor = self.field.byte(self.field.cursor);
            let end = head.len() + shown.len();
            let after = match at {
                0 => Some(left),
                _ => self.rests().into_iter().find(|&e| e >= end),
            };
            assert_eq!(Some(cursor), after, "rule 12 cursor {:?}", self.trail);
        }
    }

    /// Checks every rule of the field as it is now.
    fn check(&self) {
        let field = &self.field;
        let trail = &self.trail;
        // Rule 1: the cursor rests at a cluster edge, at or after the
        // floor, not inside a read-only token: each place the field can
        // hand out, from the floor on, is such a rest, and each rest is
        // one.
        let text = field.text();
        let stops = field.floor.0..=field.pieces.len();
        let stops: Vec<usize> = stops.map(|s| field.byte(Stop(s))).collect();
        assert_eq!(stops, self.rests(), "rule 1 rests {trail:?}");
        assert!(field.cursor >= field.floor, "rule 1 floor {trail:?}");
        assert!(field.cursor <= field.end(), "rule 1 end {trail:?}");
        // The status line counts the clusters before the cursor, and all.
        let edges = cluster_edges(text);
        let at = edges.iter().filter(|&&e| e < field.byte(field.cursor));
        let count = (at.count(), edges.len() - 1);
        assert_eq!(field.count(), count, "count {trail:?}");
        self.tokens_hold();
        // Rule 8: opening the field again gives the same field.
        let cursor = field.byte(field.cursor);
        let again = Field::locked(text, &tokens(field), self.floor, cursor);
        assert_eq!(
            (&again.pieces, again.cursor, again.floor),
            (&field.pieces, field.cursor, field.floor),
            "rule 8 {trail:?}"
        );
        let layout = field.layout(self.w);
        let all = clusters(field, &layout);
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
        let text = field.text();
        let ro = tokens(field);
        let now: Vec<&str> = ro.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(now, self.tokens, "rule 2 {trail:?}");
        let mut end = 0;
        for r in &ro {
            assert!(end <= r.start && r.end <= text.len(), "rule 2 {trail:?}");
            end = r.end;
            let spaced = |c: Option<char>| c.is_none_or(is_sep);
            let ends_in_space = spaced(text[..r.end].chars().last());
            let before = spaced(text[..r.start].chars().last());
            assert!(
                ends_in_space
                    || before && spaced(text[r.end..].chars().next()),
                "rule 3 {r:?} {trail:?}"
            );
        }
    }

    /// The text, and the bytes of the separators right before each
    /// read-only token.
    fn gaps(&self) -> (String, Vec<Range<usize>>) {
        let text = self.field.text();
        let gap = |r: Range<usize>| {
            r.start - run(&text.as_bytes()[..r.start])..r.start
        };
        let gaps = tokens(&self.field).into_iter().map(gap);
        (text.to_owned(), gaps.collect())
    }

    /// Rule 13: no step, one that puts text or takes it, makes the run
    /// of separators right before a read-only token longer than the
    /// larger of its length `before` the step, one, and how much of it
    /// lies before the first byte where the text differs from `before`
    /// (the person's own gaps, that the step brought to the token).
    fn gaps_hold(&self, (old, was): &(String, Vec<Range<usize>>)) {
        let (text, now) = self.gaps();
        let same = old.bytes().zip(text.bytes()).take_while(|(a, b)| a == b);
        let same = same.count();
        for (now, was) in now.into_iter().zip(was) {
            let kept = now.end.min(same).saturating_sub(now.start);
            let most = was.len().max(1).max(kept);
            assert!(now.len() <= most, "rule 13 {:?}", self.trail);
        }
    }

    /// Rule 4: the field lays out the clusters of its text; the cursor
    /// stands as `cursor_holds` says; a row is no wider than the width
    /// unless it holds one cluster that is; the rows as drawn give the
    /// text: each row the clusters after those of the row above, none
    /// left out and no row blank between.
    fn rows_hold(&self, layout: &Layout, all: &[Cluster<'_>]) {
        let field = &self.field;
        let trail = &self.trail;
        let text = field.text();
        let laid: Vec<&str> = all.iter().map(|c| c.text).collect();
        let whole: Vec<&str> = text.graphemes(true).collect();
        assert_eq!(laid, whole, "rule 4 clusters {trail:?}");
        self.cursor_holds(layout, all);
        let shown_rows = field.lines(self.w, Parts::default());
        assert_eq!(shown_rows.len(), layout.rows, "rule 4 rows {trail:?}");
        let mut on_rows = all.chunk_by(|a, b| a.row == b.row);
        for (row, spans) in shown_rows.iter().enumerate() {
            let on = on_rows.next().unwrap_or_default();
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
        assert!(on_rows.next().is_none(), "rule 4 undrawn {trail:?}");
    }

    /// Rule 4 for the cursor: it stands after the cells drawn before it
    /// on its row and never at or past the width; in a prompt, drawn on
    /// one line, after all those before it.
    fn cursor_holds(&self, layout: &Layout, all: &[Cluster<'_>]) {
        let field = &self.field;
        let trail = &self.trail;
        let cursor = layout.cell(field.cursor);
        let at = field.byte(field.cursor);
        let before = all
            .iter()
            .filter(|c| c.row == cursor.row && c.bytes.end <= at);
        let cells: usize = before.map(|c| c.cells).sum();
        assert_eq!(cursor.col, cells, "rule 4 cursor {trail:?}");
        assert!(cursor.col < self.w, "rule 4 inside {trail:?}");
        if self.kind != Kind::Insert {
            let drawn_before =
                drawn(&field.slice(Field::start()..field.cursor));
            assert_eq!(field.cells(), drawn_before, "rule 4 prompt {trail:?}");
        }
    }

    /// Rule 11: rows break only between words, inside a word wider than
    /// a row, or after a full row (a zero-width cluster); and no break is
    /// early or late: what starts a row did not fit at the end of the row
    /// above, and a word after a space on a row fits there, the last cell
    /// of a row kept free for a word.
    fn breaks_hold(&self, all: &[Cluster<'_>]) {
        let trail = &self.trail;
        let word = |k: usize| word_cells(all, k);
        // Whether this word is wider than a row and starts one.
        let mut long = word(0) > self.w;
        let pairs = all.iter().zip(all.iter().skip(1));
        for (k, (prev, c)) in pairs.enumerate() {
            if prev.space {
                long = word(k + 1) > self.w && c.col == 0;
            }
            if c.row == prev.row {
                let late =
                    prev.space && !c.space && c.col + word(k + 1) >= self.w;
                assert!(!late, "rule 11 late break before {k} {trail:?}");
                continue;
            }
            let fits = self.fits(all, k, long);
            assert!(!fits, "rule 11 early break before {k} {trail:?}");
        }
    }

    /// Whether cluster `k + 1`, which starts a row, would have fitted at
    /// the end of the row above.
    fn fits(&self, all: &[Cluster<'_>], k: usize, long: bool) -> bool {
        let (prev, c) = (&all[k], &all[k + 1]);
        let end = prev.col + prev.cells;
        match (prev.space, c.space) {
            (_, true) => end < self.w,
            (true, false) => end + word_cells(all, k + 1) < self.w,
            (false, false) if end >= self.w => false,
            (false, false) => {
                let trail = &self.trail;
                assert!(long, "rule 11 inside a word {k} {trail:?}");
                end + c.cells <= self.w
            }
        }
    }
}

/// The cells of the word that starts at cluster `k`.
fn word_cells(all: &[Cluster<'_>], k: usize) -> usize {
    let rest = all[k..].iter().take_while(|c| !c.space);
    rest.map(|c| c.cells).sum()
}

/// A grapheme cluster of the text and where it is.
#[derive(Debug)]
struct Cluster<'a> {
    text: &'a str,
    /// Its bytes.
    bytes: Range<usize>,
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

/// The clusters the field lays out and where `layout` puts them.
fn clusters<'a>(field: &'a Field, layout: &Layout) -> Vec<Cluster<'a>> {
    let mut at = 0;
    let units = field.units().into_iter().zip(&layout.at);
    units
        .map(|(u, cell)| {
            let (g, bytes) = (u.text, at..at + u.text.len());
            at = bytes.end;
            Cluster {
                text: g,
                bytes,
                row: cell.row,
                col: cell.col,
                cells: drawn(g),
                space: g.starts_with(' '),
            }
        })
        .collect()
}

/// The read-only tokens of `field`, as ranges of bytes.
pub(super) fn tokens(field: &Field) -> Vec<Range<usize>> {
    let n = field.pieces.len();
    let locked = (0..n).filter(|&o| field.pieces[o].locked());
    locked.map(|o| field.token(o)).collect()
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
/// of whole clusters of its input, no wider than `w` (so none at all
/// when the first is wider), and the longest such run; an ellipsis takes
/// a cell of it.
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

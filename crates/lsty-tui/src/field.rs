//! A line of text with a cursor, for the prompt and for INSERT mode.
//!
//! Characters in a read-only range cannot be changed, and the cursor
//! never rests inside one or before the floor. A field without ranges is
//! a plain line of text.

use std::ops::Range;

use lsty_core::{
    keys::{Action, Fed, Key, Mods, Named, Outcome, Stroke},
    todotxt::is_gap,
};

use crate::text::{edges, snap, width_of};

/// Feeds `fed` to the prompt of a filter while it is open: the typed text,
/// then the action. `Execute` closes the prompt and makes its text the
/// `filter`, `Cancel` closes it, and an editing action edits it.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "the filter takes only the editing actions"
)]
pub(crate) fn filter_keys(
    field: &mut Option<Field>,
    filter: &mut String,
    fed: &Fed,
) {
    if let Some(open) = field {
        for stroke in &fed.text {
            open.typed(*stroke);
        }
    }
    let Outcome::Matched { action, .. } = fed.outcome else {
        return;
    };
    match action {
        Action::Execute => {
            if let Some(done) = field.take() {
                *filter = done.text();
            }
        }
        Action::Cancel => *field = None,
        _ => {
            if let Some(open) = field {
                open.act(action);
            }
        }
    }
}

/// The text of a field and where the cursor is in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Field {
    pub(crate) text: Vec<char>,
    pub(crate) cursor: usize,
    /// The ranges that cannot be changed.
    ro: Vec<Range<usize>>,
    /// The cursor never goes before this position.
    floor: usize,
    /// The column that vertical moves aim at, once they began.
    pub(crate) col: Option<usize>,
}

/// Whether `c` separates words: the separators of a task.
pub(crate) fn is_sep(c: char) -> bool {
    u8::try_from(c).is_ok_and(is_gap)
}

impl Field {
    /// A field that holds `text`, with the cursor after it.
    pub(crate) fn new(text: &str) -> Self {
        let text: Vec<char> = text.chars().collect();
        let cursor = text.len();
        Self {
            text,
            cursor,
            ..Self::default()
        }
    }

    /// A field that holds `text` with the read-only `ro` and the
    /// cursor at `cursor`, or where it may rest after it.
    pub(crate) fn locked(
        text: &str,
        ro: Vec<Range<usize>>,
        floor: usize,
        cursor: usize,
    ) -> Self {
        let mut field = Self {
            ro,
            floor,
            ..Self::new(text)
        };
        field.cursor = field.rest(cursor);
        field
    }

    /// The text.
    pub(crate) fn text(&self) -> String {
        self.text.iter().collect()
    }

    /// The width in cells of the text before the cursor, as drawn.
    pub(crate) fn cells(&self) -> usize {
        width_of(&self.slice(0, self.cursor))
    }

    /// Whether the character at `at` is a space.
    fn space(&self, at: usize) -> bool {
        self.text.get(at).is_some_and(|&c| is_sep(c))
    }

    /// Whether the character before `at` is a space.
    fn space_before(&self, at: usize) -> bool {
        at.checked_sub(1).is_some_and(|i| self.space(i))
    }

    /// Whether the character at `at` can be neither changed nor split.
    pub(crate) fn is_locked(&self, at: usize) -> bool {
        self.ro.iter().any(|r| r.contains(&at))
    }

    /// The read-only range that `at` lies strictly inside.
    fn within(&self, at: usize) -> Option<Range<usize>> {
        self.ro.iter().find(|r| r.start < at && at < r.end).cloned()
    }

    /// The places where the cursor may rest: the edges of the grapheme
    /// clusters, not before the floor and not inside a read-only range.
    pub(crate) fn rests(&self) -> Vec<usize> {
        let mut at = edges(&self.text());
        at.retain(|&e| e >= self.floor && self.within(e).is_none());
        at
    }

    /// The nearest place at or after `at` where the cursor may rest.
    fn rest(&self, at: usize) -> usize {
        let end = self.text.len();
        self.rests().into_iter().find(|&e| e >= at).unwrap_or(end)
    }

    /// The position where the cursor can rest that is nearest to the
    /// cell at `col` of the wrapped row `row`, in rows `w` cells wide.
    pub(crate) fn place_at(&self, w: usize, row: usize, col: usize) -> usize {
        let layout = self.layout(w);
        let raw = (0..=self.text.len())
            .rev()
            .find(|&p| {
                let cell = layout.cell(p);
                cell.row == row && cell.col <= col
            })
            .unwrap_or(0);
        self.rests()
            .into_iter()
            .min_by_key(|p| p.abs_diff(raw))
            .unwrap_or(self.text.len())
    }

    /// Where the editable text around the cursor begins.
    fn edit_start(&self) -> usize {
        self.ro
            .iter()
            .filter(|r| r.end <= self.cursor)
            .map(|r| r.end)
            .max()
            .unwrap_or(0)
    }

    /// Where the editable text around the cursor ends.
    fn edit_end(&self) -> usize {
        self.ro
            .iter()
            .filter(|r| r.start >= self.cursor)
            .map(|r| r.start)
            .min()
            .unwrap_or(self.text.len())
    }

    /// Moves the ranges that start at `from` or later by `added` places
    /// forward and `removed` back; a range never starts before the
    /// removed text.
    fn shift(&mut self, from: usize, added: usize, removed: usize) {
        for r in &mut self.ro {
            if r.start >= from {
                r.start = r.start + added - removed;
                r.end = r.end + added - removed;
            }
        }
    }

    fn put(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.shift(self.cursor, 1, 0);
        self.cursor += 1;
    }

    /// Whether a read-only token starts at `at` and ends in text.
    fn joins(&self, at: usize) -> bool {
        self.ro
            .iter()
            .any(|r| r.start == at && !self.space_before(r.end))
    }

    /// Puts `c` at the cursor, with a space between it and a read-only
    /// token that it would otherwise join. The cursor may be left inside
    /// a cluster that `c` joined; the caller rests it.
    fn insert(&mut self, c: char) {
        if is_sep(c) {
            self.put(c);
            return;
        }
        let after_token = self.cursor > 0
            && self.is_locked(self.cursor - 1)
            && !self.space_before(self.cursor);
        if after_token {
            self.put(' ');
        }
        let glued = self.joins(self.cursor);
        self.put(c);
        if glued {
            self.put(' ');
            self.cursor -= 1;
        }
    }

    /// Whether the text next to `at` has met the edge of a read-only
    /// token without a space between them.
    fn glued_at(&self, at: usize) -> bool {
        if at > 0 && !self.space_before(at) && self.joins(at) {
            return true;
        }
        at < self.text.len()
            && !self.space(at)
            && self
                .ro
                .iter()
                .any(|r| r.end == at && !self.space_before(at))
    }

    /// Deletes the characters from `from` up to `to`, keeping one space
    /// where the removal would join text to a read-only token.
    pub(crate) fn cut(&mut self, from: usize, to: usize) {
        let from = from.max(self.edit_start());
        let to = to.min(self.edit_end());
        if from >= to {
            return;
        }
        self.replace(from, to, "");
        // Where the text met, which may now be inside a cluster.
        if self.glued_at(from) {
            self.text.insert(from, ' ');
            self.shift(from, 1, 0);
            self.cursor = self.rest(from);
        }
    }

    /// The place of the cluster before `at`, which is past the start.
    fn before(&self, at: usize) -> usize {
        snap(&self.text(), at - 1)
    }

    /// The place after the cluster at `at`, which is the end at the end.
    fn after(&self, at: usize) -> usize {
        let end = self.text.len();
        edges(&self.text())
            .into_iter()
            .find(|&e| e > at)
            .unwrap_or(end)
    }

    /// Puts the cursor at the start of the cluster `at` is in, or where
    /// it may rest after that.
    pub(crate) fn put_cursor(&mut self, at: usize) {
        self.cursor = self.rest(snap(&self.text(), at));
    }

    fn backspace(&mut self) {
        let at = self.cursor;
        if at == 0 {
            return;
        }
        let before = self.text.len();
        self.cut(self.before(at), at);
        if self.text.len() == before && self.joins(at) {
            self.cursor = at;
        }
    }

    fn delete(&mut self) {
        self.cut(self.cursor, self.after(self.cursor));
    }

    /// The cursor one place to the left, over a read-only token as over
    /// one character.
    fn left(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let mut to = self.before(self.cursor);
        if let Some(r) = self.within(to) {
            to = r.start;
        }
        self.cursor = to;
    }

    /// The cursor one place to the right, likewise.
    fn right(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let mut to = self.after(self.cursor);
        if let Some(r) = self.within(to) {
            to = r.end;
        }
        self.cursor = to;
    }

    /// Where the word before the cursor starts, not before `limit`.
    fn word_back(&self, limit: usize) -> usize {
        let mut at = self.cursor;
        while at > limit && self.space_before(at) {
            at -= 1;
        }
        while at > limit && !self.space_before(at) {
            at -= 1;
        }
        snap(&self.text(), at).max(limit)
    }

    /// Where the word after the cursor ends, not after `limit`.
    fn word_forward(&self, limit: usize) -> usize {
        let mut at = self.cursor;
        while at < limit && self.space(at) {
            at += 1;
        }
        while at < limit && !self.space(at) {
            at += 1;
        }
        at
    }

    /// Applies a key that no binding took: a printable character,
    /// `<BS>`, `<C-h>` or `<Del>`. Other keys change nothing.
    pub(crate) fn typed(&mut self, stroke: Stroke) {
        self.col = None;
        let plain = stroke.mods.without(Mods::SHIFT) == Mods::NONE;
        match stroke.key {
            Key::Char(c) if plain && !c.is_control() => self.insert(c),
            Key::Named(Named::Bs) => self.backspace(),
            Key::Char('h') if stroke.mods == Mods::CTRL => self.backspace(),
            Key::Named(Named::Del) => self.delete(),
            Key::Char(_) | Key::Named(_) => {}
        }
        self.cursor = self.rest(self.cursor);
    }

    /// Puts pasted text in, with every line break and tab as a space.
    pub(crate) fn paste(&mut self, text: &str) {
        self.col = None;
        let text = text.replace("\r\n", "\n");
        for c in text.chars() {
            if matches!(c, '\n' | '\r' | '\t') {
                self.insert(' ');
            } else if !c.is_control() {
                self.insert(c);
            }
        }
        self.cursor = self.rest(self.cursor);
    }

    /// Does an editing action of the command table. Others change
    /// nothing.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "only the editing actions reach the field"
    )]
    pub(crate) fn act(&mut self, action: Action) {
        self.col = None;
        match action {
            Action::CursorLeft => self.left(),
            Action::CursorRight => self.right(),
            Action::WordBack => self.cursor = self.word_back(0),
            Action::WordForward => {
                self.cursor = self.word_forward(self.text.len());
            }
            Action::LineStart => self.cursor = 0,
            Action::LineEnd => self.cursor = self.text.len(),
            Action::DeleteChar => self.delete(),
            Action::DeleteWordBack => {
                self.cut(self.word_back(self.edit_start()), self.cursor);
            }
            Action::DeleteWordForward => {
                self.cut(self.cursor, self.word_forward(self.edit_end()));
            }
            Action::DeleteToStart => self.cut(self.edit_start(), self.cursor),
            Action::DeleteToEnd => self.cut(self.cursor, self.edit_end()),
            _ => {}
        }
        self.cursor = self.rest(self.cursor);
    }

    /// Whether `action` would change the text or move the cursor.
    pub(crate) fn acts(&self, action: Action) -> bool {
        let mut after = self.clone();
        after.act(action);
        after.text != self.text || after.cursor != self.cursor
    }

    /// The characters of the word under the cursor, as a range of
    /// positions: from where the word starts to where it ends.
    pub(crate) fn word_span(&self) -> Range<usize> {
        let rest = self.text.get(self.cursor..).unwrap_or_default();
        let len = rest.iter().position(|&c| is_sep(c)).unwrap_or(rest.len());
        self.word_start(self.cursor)..self.cursor + len
    }

    /// The span of the word under the cursor, cut to what is after the
    /// character `skip`.
    pub(crate) fn word_span_after(&self, skip: usize) -> Range<usize> {
        let Range { start, end } = self.word_span();
        start.max(skip)..end.max(skip)
    }

    /// The part of the word before the cursor and where the word starts;
    /// `None` when the cursor is after a space.
    pub(crate) fn word_before(&self) -> Option<(usize, String)> {
        let at = self.cursor;
        let before = at.checked_sub(1).and_then(|i| self.text.get(i))?;
        if is_sep(*before) {
            return None;
        }
        let from = self.word_start(at);
        Some((from, self.slice(from, at)))
    }

    /// Puts `to` in place of every word that reads `from`, keeping the
    /// cursor on what it was on.
    pub(crate) fn swap_token(&mut self, from: &str, to: &str) {
        let from: Vec<char> = from.chars().collect();
        let mut cursor = self.cursor;
        let mut end = self.text.len();
        loop {
            let start = self.word_start(end);
            cursor = self.swap_word(start..end, &from, to, cursor);
            if start == 0 {
                break;
            }
            end = start - 1;
        }
        self.cursor = self.rest(cursor.min(self.text.len()));
    }

    /// Puts `to` in place of the word from `start` to `end` when it
    /// reads `from`, and returns where `cursor` is then.
    fn swap_word(
        &mut self,
        word: Range<usize>,
        from: &[char],
        to: &str,
        cursor: usize,
    ) -> usize {
        if self.text.get(word.clone()) != Some(from) {
            return cursor;
        }
        self.replace(word.start, word.end, to);
        if cursor >= word.end {
            return cursor + to.chars().count() - from.len();
        }
        cursor
    }

    /// Where the word that ends at `end` starts; words are separated by
    /// spaces and tabs.
    fn word_start(&self, end: usize) -> usize {
        let before = self.text.get(..end).unwrap_or_default();
        before.iter().rposition(|&c| is_sep(c)).map_or(0, |i| i + 1)
    }

    /// The characters from position `from` up to `to`.
    pub(crate) fn slice(&self, from: usize, to: usize) -> String {
        self.text.get(from..to).unwrap_or_default().iter().collect()
    }

    /// Puts `word` in place of the characters from `from` up to `to`,
    /// with the cursor after it.
    pub(crate) fn replace(&mut self, from: usize, to: usize, word: &str) {
        let to = to.min(self.text.len());
        let from = from.min(to);
        let word: Vec<char> = word.chars().collect();
        let end = from + word.len();
        self.text.splice(from..to, word);
        self.shift(to, end - from, to - from);
        self.cursor = self.rest(end);
    }
}

#[cfg(test)]
mod field_tests;
#[cfg(any(test, feature = "fuzzing"))]
pub(crate) mod fuzz;

//! A line of text with a cursor, for the prompt and for INSERT mode.
//!
//! The text is cut into pieces: each grapheme cluster that can be
//! edited is one, and each read-only token is one, whole. The cursor and
//! every place handed out is a [`Stop`] between two pieces, so none falls
//! inside a cluster or a token. A field without tokens is a plain line of
//! text.

use std::ops::Range;

use lsty_core::{
    keys::{Action, Fed, Key, Mods, Named, Outcome, Stroke},
    todotxt::{BREAKS, Line, is_gap, one_line},
};
use unicode_segmentation::UnicodeSegmentation;

use crate::text::width_of;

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
                done.text().clone_into(filter);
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

/// A place between two pieces of a field, counted in pieces. Only a
/// field makes one, so none falls inside a cluster or a read-only token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Stop(usize);

/// Where a piece of the text ends: a grapheme cluster that can be
/// edited, or a read-only token whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    /// The byte after it in the text.
    end: usize,
    /// How many bytes at its start are a read-only token, none in free
    /// text. A token's piece goes on with the free text that joined its
    /// last cluster: that can be changed, never split from it.
    token: usize,
}

impl Piece {
    const fn locked(&self) -> bool {
        self.token > 0
    }
}

/// The text of a field, cut into pieces, and where the cursor is in it.
#[derive(Clone, Debug)]
pub(crate) struct Field {
    text: String,
    pieces: Vec<Piece>,
    cursor: Stop,
    /// The cursor never goes before this place; only tokens are before.
    floor: Stop,
    /// The column that vertical moves aim at, once they began.
    col: Option<usize>,
}

/// Whether `c` separates words: the separators of a task.
pub(crate) fn is_sep(c: char) -> bool {
    u8::try_from(c).is_ok_and(is_gap)
}

/// The piece, and the place in it, of the first separator in `chars`
/// after a run of other characters.
fn word_end(
    mut chars: impl Iterator<Item = (usize, usize, char)>,
) -> Option<(usize, usize)> {
    let mut word = false;
    let found = chars.find(|&(_, _, c)| {
        let end = word && is_sep(c);
        word |= !is_sep(c);
        end
    });
    found.map(|(at, k, _)| (at, k))
}

/// Whether `free`, put right after `token`, would run into it: it starts
/// with no separator, and the token ends in none or its last cluster
/// would take what `free` starts with.
fn glued(token: &str, free: &str) -> bool {
    runs_on(free.chars().next())
        && (runs_on(token.chars().last()) || joins(token, free))
}

/// Whether the last cluster of `before` would take what `after` starts
/// with.
fn joins(before: &str, after: &str) -> bool {
    cut(before, after).first().is_none_or(|c| c.start > 0)
}

/// How many separators end `text`.
fn run_len(text: &str) -> usize {
    text.chars().rev().take_while(|&c| is_sep(c)).count()
}

/// Puts a space in front of `free` when it would run into the token
/// `lead` before it, and one at its end when it `closes` on a token and
/// ends in no separator (an empty `free` ends where `lead` does). How
/// many bytes went in front of what `with` put comes back.
fn space_out(
    lead: Option<&str>,
    free: &mut String,
    with: &str,
    closes: bool,
) -> usize {
    let mut ahead = 0;
    if lead.is_some_and(|token| glued(token, free)) {
        free.insert(0, ' ');
        ahead = usize::from(!with.is_empty());
    }
    let last = free.chars().last();
    if closes && runs_on(last.or_else(|| lead?.chars().last())) {
        free.push(' ');
    }
    ahead
}

/// Cuts `free`, put after `token`, into clusters: where each is in
/// `free`, but for what joins the token's last cluster.
fn cut(token: &str, free: &str) -> Vec<Range<usize>> {
    let n = token.len();
    let whole = format!("{token}{free}");
    let after = whole.grapheme_indices(true).filter(|&(i, _)| i >= n);
    after.map(|(i, g)| i - n..i - n + g.len()).collect()
}

/// Whether `c` is there and is no separator.
fn runs_on(c: Option<char>) -> bool {
    c.is_some_and(|c| !is_sep(c))
}

/// Whether a typed character goes in the field: not a control, not a line
/// break.
fn typable(c: char) -> bool {
    !c.is_control() && !BREAKS.contains(&c)
}

impl Field {
    /// A field that holds `text`, with the cursor after it.
    pub(crate) fn new(text: &str) -> Self {
        Self::locked(text, &[], 0, text.len())
    }

    /// A field that holds `text` with the read-only byte ranges `ro`, the
    /// floor and the cursor at the first places at or after the bytes
    /// `floor` and `cursor`. The clusters that share a byte with a range of
    /// `ro` are one token.
    pub(crate) fn locked(
        text: &str,
        ro: &[Range<usize>],
        floor: usize,
        cursor: usize,
    ) -> Self {
        let mut pieces: Vec<Piece> = Vec::new();
        // Where the last piece starts, when it is a token.
        let mut held = None;
        for (at, g) in text.grapheme_indices(true) {
            let end = at + g.len();
            let hit = ro
                .iter()
                .filter(|r| r.start.max(at) < r.end.min(end))
                .max_by_key(|r| r.end);
            let token = match (hit, held, pieces.last_mut()) {
                (None, ..) => {
                    held = None;
                    0
                }
                (Some(r), Some(from), Some(last))
                    if at < from + last.token =>
                {
                    last.end = end;
                    last.token = last.token.max(r.end - from);
                    continue;
                }
                (Some(r), ..) => {
                    held = Some(at);
                    r.end - at
                }
            };
            pieces.push(Piece { end, token });
        }
        let mut start = 0;
        for p in &mut pieces {
            let end = text.ceil_char_boundary(start + p.token);
            p.token = end.min(p.end) - start;
            start = p.end;
        }
        let lead = pieces.iter().take_while(|p| p.locked()).count();
        let mut field = Self {
            text: text.to_owned(),
            pieces,
            cursor: Self::start(),
            floor: Self::start(),
            col: None,
        };
        field.floor = field.byte_stop(floor).min(Stop(lead));
        field.cursor = field.byte_stop(cursor);
        field
    }

    /// The first place at or after byte `at`, not before the floor.
    fn byte_stop(&self, at: usize) -> Stop {
        let before = self.pieces.partition_point(|p| p.end < at);
        Stop(before + usize::from(at > 0)).clamp(self.floor, self.end())
    }

    /// The byte of the text at `at`.
    fn byte(&self, at: Stop) -> usize {
        self.pieces[..at.0].last().map_or(0, |p| p.end)
    }

    /// The text of the piece `i`.
    fn piece(&self, i: usize) -> &str {
        &self.text[self.byte(Stop(i))..self.pieces[i].end]
    }

    /// Whether the piece `i` holds a separator, so no word goes on over
    /// it.
    fn parts(&self, i: usize) -> bool {
        self.piece(i).chars().any(is_sep)
    }

    /// The text.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// The text from `span.start` up to `span.end`.
    pub(crate) fn slice(&self, span: Range<Stop>) -> String {
        self.text[self.byte(span.start)..self.byte(span.end)].to_owned()
    }

    /// The text without what is from `span.start` up to `span.end`.
    pub(crate) fn without(&self, span: Range<Stop>) -> String {
        self.slice(Self::start()..span.start)
            + &self.slice(span.end..self.end())
    }

    /// Each piece from `span.start` up to `span.end`, and its place.
    pub(crate) fn pieces_in(
        &self,
        span: Range<Stop>,
    ) -> impl Iterator<Item = (Range<Stop>, &str)> + Clone {
        (span.start.0..span.end.0)
            .map(|i| (Stop(i)..Stop(i + 1), self.piece(i)))
    }

    /// The place before all the text.
    pub(crate) const fn start() -> Stop {
        Stop(0)
    }

    /// The place after all the text.
    fn end(&self) -> Stop {
        Stop(self.pieces.len())
    }

    /// The first place at or after the end of `prefix`, when the text
    /// from `from` begins with it.
    pub(crate) fn after(&self, from: Stop, prefix: &str) -> Option<Stop> {
        let rest = self.text[self.byte(from)..].strip_prefix(prefix)?;
        Some(self.byte_stop(self.text.len() - rest.len()))
    }

    /// Where the cursor is.
    pub(crate) const fn cursor(&self) -> Stop {
        self.cursor
    }

    /// Puts the cursor at `at`, or the nearest place it may take.
    pub(crate) fn place(&mut self, at: Stop) {
        self.cursor = at.clamp(self.floor, self.end());
        self.col = None;
    }

    /// The width in cells of the text before the cursor, as drawn.
    pub(crate) fn cells(&self) -> usize {
        width_of(&self.text[..self.byte(self.cursor)])
    }

    /// How many clusters are before the cursor, and in all, a token
    /// counting as its clusters.
    pub(crate) fn count(&self) -> (usize, usize) {
        let n = |to: usize| -> usize {
            (0..to).map(|i| self.piece(i).graphemes(true).count()).sum()
        };
        (n(self.cursor.0), n(self.pieces.len()))
    }

    /// Whether a word goes on at `at`: what is there is no separator.
    pub(crate) fn word_after(&self, at: Stop) -> bool {
        runs_on(self.text[self.byte(at)..].chars().next())
    }

    /// Where the editable text before the cursor begins: at the last
    /// token, whose free text that joined it can go.
    fn edit_start(&self) -> Stop {
        Stop(self.token_before(self.cursor.0).unwrap_or(0))
    }

    /// Where the editable text after the cursor ends: at the next token.
    fn edit_end(&self) -> Stop {
        Stop(self.run_end(self.cursor.0))
    }

    /// Where the free text from the piece `at` on ends: at the next
    /// token, or the end.
    fn run_end(&self, at: usize) -> usize {
        let next = self.pieces[at..].iter().position(Piece::locked);
        next.map_or(self.pieces.len(), |i| at + i)
    }

    /// The last token before the piece `at`.
    fn token_before(&self, at: usize) -> Option<usize> {
        self.pieces[..at].iter().rposition(Piece::locked)
    }

    /// The bytes of the read-only text of the token `o`.
    fn token(&self, o: usize) -> Range<usize> {
        let start = self.byte(Stop(o));
        start..start + self.pieces[o].token
    }

    /// The piece an edit of `span` starts at: not before the floor, but
    /// one before it when `span` reaches it, for the free text that
    /// joined the token there.
    fn edit_from(&self, span: &Range<Stop>) -> usize {
        let reach =
            usize::from(span.start < span.end && span.end >= self.floor);
        span.start.0.max(self.floor.0.saturating_sub(reach))
    }

    /// Whether the last cluster of `before` would take what the token at
    /// the piece `end` starts with, if there is one.
    fn joins_next(&self, before: &str, end: usize) -> bool {
        let next = self.pieces.get(end).map(|_| &self.text[self.token(end)]);
        next.is_some_and(|next| joins(before, next))
    }

    /// Puts `with` in place of the pieces from `span.start` up to
    /// `span.end`, with the cursor after it. A token stays whole: what is
    /// replaced ends at the next one, and from a token only the free text
    /// that joined it goes. A space keeps free text from running into a
    /// token, and no edit makes the separators right before a token more
    /// than there were, one, or those of the text before the edit that
    /// it brings there: what is put loses the separators at its end
    /// first, then the free text after it, and when what is put lost some
    /// the cursor goes after the gap. The free text around is cut
    /// into clusters again, as what is put may join them. When that would
    /// join the first cluster of the token after it, nothing changes.
    pub(crate) fn splice(&mut self, span: Range<Stop>, with: &str) {
        let len = self.pieces.len();
        let lo = self.edit_from(&span);
        let joined = lo < span.end.0 && self.pieces[lo].locked();
        let owner = self.token_before(lo + usize::from(joined));
        let run = owner.map_or(0, |o| o + 1);
        let token = owner.map_or(0..0, |o| self.token(o));
        let end = self.run_end(run);
        let lo = lo.max(run);
        let hi = span.end.0.clamp(lo, end);
        let from = if joined {
            token.end
        } else {
            self.byte(Stop(lo))
        };
        let mut free = self.text[token.end..from].to_owned();
        let lead = free.is_empty().then_some(&self.text[token.clone()]);
        let stop = self.byte(Stop(end));
        let tail = &self.text[self.byte(Stop(hi))..stop];
        let ends = end < len;
        let now = run_len(&format!("{}{with}{tail}", &self.text[..from]));
        let fresh = run_len(&format!("{with}{tail}"));
        let was = run_len(&self.text[..stop]).max(1);
        let over = usize::from(ends) * now.saturating_sub(was).min(fresh);
        let lost = over.min(run_len(with));
        let put = &with[..with.len() - lost];
        let tail = &tail[..tail.len() - (over - lost)];
        free.push_str(put);
        let mut at = free.len();
        free.push_str(tail);
        at += space_out(lead, &mut free, put, hi == end && ends);
        if lost > 0 {
            at = free.len();
        }
        if self
            .joins_next(&format!("{}{free}", &self.text[token.clone()]), end)
        {
            return;
        }
        let clusters = cut(&self.text[token.clone()], &free);
        let base = token.end;
        if let Some(o) = owner {
            let tail = clusters.first().map_or(free.len(), |c| c.start);
            self.pieces[o].end = base + tail;
        }
        for p in &mut self.pieces[end..] {
            p.end = p.end - stop + base + free.len();
        }
        let ahead = clusters.iter().filter(|c| c.start < at).count();
        let new = clusters.iter().map(|c| Piece {
            end: base + c.end,
            token: 0,
        });
        self.pieces.splice(run..end, new);
        self.text.replace_range(base..stop, &free);
        self.cursor = Stop(run + ahead);
        self.col = None;
    }

    /// Takes the piece before the cursor.
    fn backspace(&mut self) {
        if let Some(at) = self.cursor.0.checked_sub(1) {
            self.erase(Stop(at)..self.cursor);
        }
    }

    /// Takes the piece after the cursor, unless it is a token.
    fn delete(&mut self) {
        let at = self.cursor.0;
        if self.pieces.get(at).is_some_and(|p| !p.locked()) {
            self.erase(self.cursor..Stop(at + 1));
        }
    }

    /// Takes what `splice` takes from `span.start` up to `span.end`, but
    /// the gap before a token at its end that holds the text before
    /// apart from it: taking that would put another gap back. When it
    /// takes nothing else, a cursor after that gap goes before it.
    fn erase(&mut self, span: Range<Stop>) {
        let at = span.start.0;
        let joined = self.pieces.get(at).is_some_and(Piece::locked);
        let from = if joined {
            self.token(at).end
        } else {
            self.byte(span.start)
        };
        let kept = usize::from(self.holds_apart(from, span.end));
        let end = Stop(span.end.0 - kept);
        if from < self.byte(end) {
            self.splice(span.start..end, "");
        } else {
            self.cursor = self.cursor.min(end).max(span.start);
        }
    }

    /// Whether the piece before `end` is a gap before a token at `end`,
    /// with text that runs on before byte `from`.
    fn holds_apart(&self, from: usize, end: Stop) -> bool {
        let Some(gap) = end.0.checked_sub(1) else {
            return false;
        };
        self.piece(gap).chars().all(is_sep)
            && self.pieces.get(end.0).is_some_and(Piece::locked)
            && runs_on(self.text[..from].chars().last())
    }

    /// Where the word before the cursor starts, not before `limit`: after
    /// the last separator that ends a run of other characters, or the
    /// start of the piece that holds it if it is not the last.
    fn word_back(&self, limit: Stop) -> Stop {
        let pieces = (limit.0..self.cursor.0).rev();
        let chars = pieces.flat_map(|at| {
            let chars = self.piece(at).chars().rev().enumerate();
            chars.map(move |(k, c)| (at, k, c))
        });
        word_end(chars).map_or(limit, |(at, k)| Stop(at + usize::from(k == 0)))
    }

    /// Where the word after the cursor ends, not after `limit`: at the
    /// first separator after a run of other characters, or after the
    /// piece that holds it if it is not the first.
    fn word_forward(&self, limit: Stop) -> Stop {
        let chars = (self.cursor.0..limit.0).flat_map(|at| {
            let chars = self.piece(at).chars().enumerate();
            chars.map(move |(k, c)| (at, k, c))
        });
        word_end(chars).map_or(limit, |(at, k)| Stop(at + usize::from(k > 0)))
    }

    /// Applies a key that no binding took: a printable character,
    /// `<BS>`, `<C-h>` or `<Del>`. Other keys change nothing.
    pub(crate) fn typed(&mut self, stroke: Stroke) {
        self.col = None;
        let plain = stroke.mods.without(Mods::SHIFT) == Mods::NONE;
        match stroke.key {
            Key::Char(c) if plain && typable(c) => {
                self.splice(
                    self.cursor..self.cursor,
                    c.encode_utf8(&mut [0; 4]),
                );
            }
            Key::Named(Named::Bs) => self.backspace(),
            Key::Char('h') if stroke.mods == Mods::CTRL => self.backspace(),
            Key::Named(Named::Del) => self.delete(),
            Key::Char(_) | Key::Named(_) => {}
        }
    }

    /// Types `stroke` at the cursor, and gives the place `at` after it: one
    /// before the cursor stays, any other keeps the text after it.
    pub(crate) fn typed_past(&mut self, stroke: Stroke, at: Stop) -> Stop {
        let was = self.cursor;
        let left = self.text.len() - self.byte(at);
        self.typed(stroke);
        if at < was {
            return at;
        }
        let byte = self.text.len().saturating_sub(left);
        // The key may have taken text after the place.
        self.byte_stop(byte).max(was.min(self.cursor))
    }

    /// Puts pasted text in, with every line break, Unicode's too, and tab
    /// as a space.
    pub(crate) fn paste(&mut self, text: &str) {
        let kept = one_line(text).0.replace(char::is_control, "");
        self.splice(self.cursor..self.cursor, &kept);
    }

    /// Does an editing action of the command table. Others change
    /// nothing.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "only the editing actions reach the field"
    )]
    pub(crate) fn act(&mut self, action: Action) {
        self.col = None;
        let here = self.cursor;
        match action {
            Action::CursorLeft if here > self.floor => {
                self.cursor = Stop(here.0 - 1);
            }
            Action::CursorRight => {
                self.cursor = Stop(here.0 + 1).min(self.end());
            }
            Action::WordBack => {
                self.cursor = self.word_back(Self::start()).max(self.floor);
            }
            Action::WordForward => self.cursor = self.word_forward(self.end()),
            Action::LineStart => self.cursor = self.floor,
            Action::LineEnd => self.cursor = self.end(),
            Action::DeleteChar => self.delete(),
            Action::DeleteWordBack => {
                self.erase(self.word_back(self.edit_start())..here);
            }
            Action::DeleteWordForward => {
                self.erase(here..self.word_forward(self.edit_end()));
            }
            Action::DeleteToStart => self.erase(self.edit_start()..here),
            Action::DeleteToEnd => self.erase(here..self.edit_end()),
            _ => {}
        }
    }

    /// Whether `action` would change the text or move the cursor.
    pub(crate) fn acts(&self, action: Action) -> bool {
        let mut after = self.clone();
        after.act(action);
        (after.cursor, &after.pieces, &after.text)
            != (self.cursor, &self.pieces, &self.text)
    }

    /// Where the word that ends at the piece `end` starts: after the last
    /// piece before it that holds a separator.
    fn word_start(&self, end: usize) -> usize {
        let parts = (0..end).rev().find(|&i| self.parts(i));
        parts.map_or(0, |i| i + 1)
    }

    /// The word under the cursor: the pieces around it that hold no
    /// separator.
    pub(crate) fn word_span(&self) -> Range<Stop> {
        let (at, n) = (self.cursor.0, self.pieces.len());
        let end = (at..n).find(|&i| self.parts(i)).unwrap_or(n);
        Stop(self.word_start(at))..Stop(end)
    }

    /// The span of the word under the cursor, cut to what is after
    /// `skip`.
    pub(crate) fn word_span_after(&self, skip: Stop) -> Range<Stop> {
        let Range { start, end } = self.word_span();
        start.max(skip)..end.max(skip)
    }

    /// The part of the word before the cursor: from where the word
    /// starts up to the cursor, none after a separator.
    pub(crate) fn word_before(&self) -> Range<Stop> {
        Stop(self.word_start(self.cursor.0))..self.cursor
    }

    /// Puts `to` in place of every word of the line that reads `from`,
    /// keeping the cursor on what it was on, or after `to` when it was in
    /// a word that went. A word taken away takes the gap after it too, so
    /// the gap before it is the one that stays.
    pub(crate) fn swap_token(&mut self, from: &str, to: &str) {
        let line = Line::parse(&self.text);
        let starts: Vec<_> = line
            .tokens()
            .filter(|t| t.text == from.as_bytes())
            .map(|t| t.start)
            .collect();
        let mut cursor = self.cursor;
        for start in starts.into_iter().rev() {
            let mut end = start + from.len();
            if to.is_empty() {
                // The gap after a word that goes goes with it, to a
                // cluster edge: a mark on the space stays.
                end += self.text[end..].len()
                    - self.text[end..].trim_start_matches(is_sep).len();
            }
            let stop = self.byte_stop(end);
            let stop = if self.byte(stop) > end {
                Stop(stop.0 - 1)
            } else {
                stop
            };
            let word = self.byte_stop(start)..stop;
            let left = self.text.len() - self.byte(cursor);
            self.splice(word.clone(), to);
            cursor = self.swapped(cursor, word.start.0..word.end.0, left);
        }
        self.cursor = cursor;
    }

    /// Where a cursor at `was` rests after a word at `word` was replaced,
    /// `left` bytes of text being after the cursor; one in the gaps the
    /// edit took goes to where it ended.
    fn swapped(&self, was: Stop, word: Range<usize>, left: usize) -> Stop {
        match was.0 {
            c if c <= word.start => was,
            c if c <= word.end => self.cursor,
            _ => self.byte_stop(self.text.len() - left).max(self.cursor),
        }
    }

    /// The characters before `at`.
    #[cfg(test)]
    pub(crate) fn chars(&self, at: Stop) -> usize {
        self.text[..self.byte(at)].chars().count()
    }
}

mod layout;

#[cfg(test)]
mod field_tests;
#[cfg(any(test, feature = "fuzzing"))]
pub(crate) mod fuzz;

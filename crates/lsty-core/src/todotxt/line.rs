use std::{ops::Range, sync::Arc};

use super::{
    Parts, is_gap,
    name::{name_has_prefix, trim_name},
    parse, share,
    tokens::{Token, Tokens},
};
pub use crate::priority::Priority;

/// What a token is: a plain word, a project, a context or a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Anything that is none of the others.
    Word,
    /// `+name`.
    Project,
    /// `@name`.
    Context,
    /// `key:value`.
    Tag,
}

/// What a description holds, least to most. A write may not lower it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Holds {
    /// No token, or white space of any kind alone.
    Nothing,
    /// Projects, contexts and tags, no word.
    Tags,
    /// At least one word that is not white space alone.
    Text,
}

impl Holds {
    /// What a description of these tokens, kind and text, holds: a word is
    /// text, unless it is white space alone, else any other token is tags.
    pub(super) fn of<'a>(
        tokens: impl IntoIterator<Item = (Kind, &'a [u8])>,
    ) -> Self {
        let mut held = Self::Nothing;
        for (kind, text) in tokens {
            if kind != Kind::Word {
                held = Self::Tags;
            } else if text.first().is_some_and(u8::is_ascii_graphic)
                || !str::from_utf8(text)
                    .is_ok_and(|t| t.chars().all(char::is_whitespace))
            {
                return Self::Text;
            }
        }
        held
    }
}

/// The line ending of a line, as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Eol {
    /// The last line of a file that does not end with a newline, or a line
    /// not written yet. A write that has to end it chooses its line end.
    None,
    /// `\n`.
    Lf,
    /// `\r\n`.
    CrLf,
}

impl Eol {
    /// The ending's bytes.
    pub(crate) const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::None => b"",
            Self::Lf => b"\n",
            Self::CrLf => b"\r\n",
        }
    }
}

/// The day a done line records: its completion date, or none written. A
/// line that is not done records none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Day(pub(super) Option<Stamp>);

/// A calendar date as written, `YYYY-MM-DD`; always ten ASCII bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Stamp(pub(super) [u8; 10]);

impl Stamp {
    /// The stamp `text` is, when it is a real date `YYYY-MM-DD`.
    pub(crate) fn parse(text: &[u8]) -> Option<Self> {
        let text: [u8; 10] = text.try_into().ok()?;
        parse::is_date(&text).then_some(Self(text))
    }

    pub(super) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// The date as a number: its digits, so that its order is the dates'.
    const fn number(self) -> u64 {
        let Self([y1, y2, y3, y4, _, m1, m2, _, d1, d2]) = self;
        u64::from_be_bytes([y1, y2, y3, y4, m1, m2, d1, d2])
    }
}

/// One word of a description, borrowed from its [`Line`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenView<'a> {
    /// What the word is.
    pub kind: Kind,
    /// The word as written.
    pub text: &'a [u8],
    /// A tag's key; empty for other kinds.
    pub key: &'a [u8],
    /// A tag's value, or a project's or context's name; empty for words.
    pub value: &'a [u8],
    /// Byte offset of the word in the line's raw bytes.
    pub start: usize,
    /// Whether backticks quote the word; it is then a plain word.
    pub quoted: bool,
}

/// Who holds a claim: an `owner:` value, which shares the bytes of the
/// line it is on.
#[derive(Clone)]
pub struct Holder {
    line: Arc<[u8]>,
    at: Range<usize>,
}

impl std::ops::Deref for Holder {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.line.get(self.at.clone()).unwrap_or_default()
    }
}

impl AsRef<[u8]> for Holder {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl From<&[u8]> for Holder {
    fn from(name: &[u8]) -> Self {
        Self {
            line: name.into(),
            at: 0..name.len(),
        }
    }
}

impl PartialEq for Holder {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for Holder {}

impl std::fmt::Debug for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

/// The `owner:` value of a line, borrowed from it.
pub struct Owner<'a> {
    line: &'a Line,
    at: Range<usize>,
}

impl std::ops::Deref for Owner<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.line.raw.get(self.at.clone()).unwrap_or_default()
    }
}

impl Owner<'_> {
    /// The holder, sharing the line's bytes.
    pub fn keep(&self) -> Holder {
        Holder {
            line: self.line.shared(),
            at: self.at.clone(),
        }
    }
}

/// Whether the word is the tag `wontdo:true`.
pub(crate) fn is_wontdo(tok: &TokenView<'_>) -> bool {
    tok.is_tag(b"wontdo") && tok.value == b"true"
}

/// Whether `word`, the first of a text, reads as a stamp at the start of a
/// line.
pub(crate) fn is_stamp(word: &[u8]) -> bool {
    matches!(word, b"x" | [b'(', b'A'..=b'Z', b')']) || parse::is_date(word)
}

impl<'a> TokenView<'a> {
    /// Whether the tag is one of the `repeats` of its line, which do not
    /// count and which `show` and the detail panel list apart.
    pub fn ignored(&self, repeats: &[Self]) -> bool {
        repeats
            .binary_search_by_key(&self.start, |e| e.start)
            .is_ok()
    }

    /// Whether the word is a tag with `key`.
    pub fn is_tag(&self, key: &[u8]) -> bool {
        self.kind == Kind::Tag && self.key == key
    }

    /// The word up to the end of its name when it is a project or a
    /// context (the sigil and the name), else all of it.
    pub fn name_text(&self) -> &'a [u8] {
        match self.kind {
            Kind::Project | Kind::Context => {
                self.text.get(..=self.value.len()).unwrap_or(self.text)
            }
            Kind::Word | Kind::Tag => self.text,
        }
    }
}

/// Whether the marks that end `name` may end `word` instead: not when it
/// ends in one, when a `:` in either could make it another tag or URL, or
/// when a `)` could make it a priority.
fn takes_marks(word: &[u8], name: &[u8]) -> bool {
    let colon = |w: &[u8]| w.contains(&b':');
    let ends =
        matches!(word, [b'(', _] | [.., b'.' | b',' | b';' | b'!' | b'?']);
    !ends && !colon(word) && !colon(name)
}

/// Takes the gap a removed name leaves, from `raw` or from the line after
/// it (the count of bytes it takes there): the one before it, but a tab
/// stays and takes the space after instead, and the first word has none.
fn shed_gap(raw: &mut Vec<u8>, first: usize, more: bool) -> usize {
    let before = raw.get(first..).and_then(|r| r.last()).copied();
    if before == Some(b'\t') && more {
        return 1;
    }
    if before.is_some_and(is_gap) {
        raw.pop();
    }
    0
}

/// Takes the gap that stands at `first` once the first word is gone.
fn shed_first_gap(raw: &mut Vec<u8>, first: usize) {
    if raw.get(first).copied().is_some_and(is_gap) {
        raw.remove(first);
    }
}

/// The fields a change must keep: done mark, priority and both dates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamps {
    done: bool,
    priority: Option<Priority>,
    completed: Option<Stamp>,
    created: Option<Stamp>,
}

/// Why a change to a line was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EditError {
    /// The line has no token at that index.
    NoToken,
    /// The new line would parse with another done mark, priority or date.
    /// It holds that new line.
    Refused(Line),
}

/// One parsed todo.txt line. It keeps its exact bytes; the fields are
/// views of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub(super) raw: Arc<[u8]>,
    pub(crate) eol: Eol,
    pub(crate) blank: bool,
    pub(super) done: bool,
    pub(super) priority: Option<Priority>,
    pub(super) completed: Option<Stamp>,
    pub(super) created: Option<Stamp>,
    pub(super) desc_start: usize,
    pub(super) tokens: Tokens,
}

impl Line {
    /// Parses one line, given without its line ending. The line has no
    /// ending until a file it is read into gives it one.
    pub fn parse(raw: impl AsRef<[u8]>) -> Self {
        parse::parse_line(&share(raw.as_ref()))
    }

    /// Parses one line held in shared bytes, which the line keeps
    /// without copying them.
    pub(crate) fn parse_shared(raw: &Arc<[u8]>) -> Self {
        parse::parse_line(raw)
    }

    /// The line without its line ending, as stored.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// The line without its line ending, as a handle that shares the
    /// stored bytes instead of copying them.
    pub fn shared(&self) -> Arc<[u8]> {
        Arc::clone(&self.raw)
    }

    /// Whether `raw` is empty or holds only spaces and tabs.
    pub(crate) fn is_blank_text(raw: &[u8]) -> bool {
        raw.iter().copied().all(is_gap)
    }

    /// The fields it is written from.
    pub(crate) fn parts(&self) -> Parts<'_> {
        Parts {
            done: self.done,
            priority: self.priority,
            completed: self.completed,
            created: self.created,
            description: self.description(),
        }
    }

    /// Whether the line starts with the completion mark.
    pub const fn is_done(&self) -> bool {
        self.done
    }

    /// Whether the line is a done record of another day than `day`: its
    /// own record, never a copy of a line of that day.
    #[inline]
    pub(crate) fn of_other_day(&self, day: Option<Day>) -> bool {
        self.done && day.is_some_and(|day| day.0 != self.completed)
    }

    /// The day it records, when it is done.
    pub(crate) const fn day(&self) -> Option<Day> {
        if self.done {
            Some(Day(self.completed))
        } else {
            None
        }
    }

    /// The priority, if the line has one. A done line may have one.
    pub const fn priority(&self) -> Option<Priority> {
        self.priority
    }

    /// The completion date as written, `YYYY-MM-DD`.
    pub fn completed(&self) -> Option<&str> {
        self.completed.as_ref().map(Stamp::as_str)
    }

    /// The creation date as written, `YYYY-MM-DD`.
    pub fn created(&self) -> Option<&str> {
        self.created.as_ref().map(Stamp::as_str)
    }

    /// The creation date as a stamp.
    pub(crate) const fn created_stamp(&self) -> Option<Stamp> {
        self.created
    }

    /// The creation date as a number, 0 for none.
    pub(crate) fn created_day(&self) -> u64 {
        self.created.map_or(0, Stamp::number)
    }

    /// The completion date as a number, 0 for none: its order is theirs.
    pub(crate) fn completed_day(&self) -> u64 {
        self.completed.map_or(0, Stamp::number)
    }

    /// Everything before the description: the done mark, priority and
    /// dates, as stored.
    pub fn head(&self) -> &[u8] {
        self.raw.get(..self.desc_start).unwrap_or_default()
    }

    /// Everything after the priority and dates, as stored.
    pub fn description(&self) -> &[u8] {
        self.raw.get(self.desc_start..).unwrap_or_default()
    }

    /// What the description holds.
    pub(crate) fn holds(&self) -> Holds {
        Holds::of(self.texts())
    }

    /// The byte offset where text is appended: before the spaces and the
    /// `id:` that end the line, or at its end when no id ends it. A line
    /// that is only an id keeps what stands before it.
    pub fn append_at(&self) -> usize {
        let id = self.tokens().last().filter(|t| t.is_tag(b"id"));
        let Some(t) = id else { return self.raw.len() };
        let head = self.raw.get(..t.start).unwrap_or_default();
        let end = head.iter().rposition(|b| !is_gap(*b)).map_or(0, |i| i + 1);
        end.max(self.tokens.get(0).map_or(0, |t| t.start))
    }

    /// Whether the first `wontdo:` tag of the line is `wontdo:true`, which
    /// means won't do on a task in the done state.
    pub fn has_wontdo(&self) -> bool {
        self.tokens()
            .find(|t| t.is_tag(b"wontdo"))
            .is_some_and(|t| is_wontdo(&t))
    }

    /// The `i`-th token of the description.
    pub(crate) fn token(&self, i: usize) -> Option<TokenView<'_>> {
        self.tokens.get(i).map(|t| self.view(t))
    }

    /// The first `owner:` value.
    pub fn holder(&self) -> Option<Owner<'_>> {
        let key = |t: &Token| self.raw.get(t.start..t.colon);
        let tag = (self.tokens.iter())
            .find(|t| t.kind == Kind::Tag && key(t) == Some(b"owner"))?;
        Some(Owner {
            line: self,
            at: tag.colon + 1..tag.end,
        })
    }

    /// Whether a project or context of `kind` is `name` or below it, or,
    /// when `name` is empty, whether there is one. The text is compared
    /// before the name in it is cut out: most tasks end there.
    pub(crate) fn carries(&self, kind: Kind, name: &[u8]) -> bool {
        self.tokens.iter().filter(|t| t.kind == kind).any(|t| {
            let text = self.raw.get(t.start + 1..t.end).unwrap_or_default();
            text.starts_with(name)
                && (name.is_empty() || name_has_prefix(trim_name(text), name))
        })
    }

    /// Whether a tag that counts is `want`, a `key:value` whose key ends
    /// at `colon`; with no value, whether one has the key. `first`: only
    /// the first tag of the key counts.
    pub(crate) fn has_tag(
        &self,
        want: &[u8],
        colon: usize,
        first: bool,
    ) -> bool {
        let mut tags = self.tokens.iter().filter(|t| t.kind == Kind::Tag);
        // The length first: most tags are told apart without a read.
        let is = |t: &Token| {
            t.end - t.start == want.len()
                && self.raw.get(t.start..t.end) == Some(want)
        };
        let key = want.get(..=colon);
        let keyed = |t: &Token| self.raw.get(t.start..=t.colon) == key;
        if want.len() == colon + 1 {
            tags.any(|t| keyed(&t))
        } else if first {
            tags.find(keyed).is_some_and(|t| is(&t))
        } else {
            tags.any(|t| is(&t))
        }
    }

    /// The tokens of the description, in order.
    pub fn tokens(&self) -> impl ExactSizeIterator<Item = TokenView<'_>> {
        self.tokens.iter().map(|t| self.view(t))
    }

    pub(super) fn view(&self, t: Token) -> TokenView<'_> {
        TokenView::of(&self.raw, t)
    }
}

impl<'a> TokenView<'a> {
    /// The token `t` of the line `raw`.
    pub(super) fn of(raw: &'a [u8], t: Token) -> Self {
        let slice = |from: usize, to: usize| -> &'a [u8] {
            raw.get(from..to).unwrap_or_default()
        };
        let (key, value) = match t.kind {
            Kind::Word => (slice(0, 0), slice(0, 0)),
            Kind::Project | Kind::Context => {
                (slice(0, 0), trim_name(slice(t.start + 1, t.end)))
            }
            Kind::Tag => (slice(t.start, t.colon), slice(t.colon + 1, t.end)),
        };
        TokenView {
            kind: t.kind,
            text: slice(t.start, t.end),
            key,
            value,
            start: t.start,
            quoted: t.kind == Kind::Word && t.colon != 0,
        }
    }
}

impl Line {
    /// The tokens of `kind`, in order; no other is looked at past its kind.
    pub fn of_kind(
        &self,
        kind: Kind,
    ) -> impl DoubleEndedIterator<Item = TokenView<'_>> + Clone {
        let tokens = self.tokens.iter().filter(move |t| t.kind == kind);
        tokens.map(|t| self.view(t))
    }

    /// The description's plain words, without projects, contexts or tags,
    /// joined by single spaces.
    pub fn text(&self) -> Vec<u8> {
        let words = || self.tokens.iter().filter(|t| t.kind == Kind::Word);
        // Exactly as long as it gets: a list of blockers keeps the texts.
        let len = words().map(|t| t.end - t.start + 1).sum();
        let mut out = Vec::with_capacity(usize::saturating_sub(len, 1));
        // Words that follow each other, one space between, go in as one.
        let mut words = words().peekable();
        while let Some(Token { start, mut end, .. }) = words.next() {
            let follows = |t: &Token, end| {
                t.start == end + 1 && self.raw.get(end) == Some(&b' ')
            };
            while let Some(next) = words.next_if(|t| follows(t, end)) {
                end = next.end;
            }
            if !out.is_empty() {
                out.push(b' ');
            }
            let run = self.raw.get(start..end);
            out.extend_from_slice(run.unwrap_or_default());
        }
        out
    }

    /// Whether `other` has this line's done mark, priority and dates.
    pub(crate) fn same_stamps(&self, other: &Self) -> bool {
        self.stamps() == other.stamps()
    }

    /// Whether `other` is a copy of this task, as a move leaves it: the same
    /// words, projects and contexts, whatever its marks, priority, dates
    /// and tags. A leading `(B)` of a done line is text, as `do` and
    /// `reopen` keep it; a move once wrote it as the priority of a line
    /// without one, which then counts as that word.
    pub fn copy_of(&self, other: &Self) -> bool {
        let as_word = |line: &Self, of: &Self| {
            let head = line.priority().filter(|_| of.priority().is_none());
            head.is_some_and(|p| {
                let mut words = of.words();
                words.next() == Some(&[b'(', p.letter(), b')'])
                    && words.eq(line.words())
            })
        };
        self.words().eq(other.words())
            || as_word(self, other)
            || as_word(other, self)
    }

    /// The kind and text of each token, in order.
    pub(crate) fn texts(
        &self,
    ) -> impl DoubleEndedIterator<Item = (Kind, &[u8])> {
        let text = |t: Token| self.raw.get(t.start..t.end);
        let tokens = self.tokens.iter();
        tokens.map(move |t| (t.kind, text(t).unwrap_or_default()))
    }

    /// The first token's text, when it is a word.
    pub(crate) fn first_word(&self) -> Option<&[u8]> {
        let first = self.texts().next();
        first.filter(|t| t.0 == Kind::Word).map(|t| t.1)
    }

    /// The text of each token that is no tag.
    pub(crate) fn words(&self) -> impl Iterator<Item = &[u8]> {
        let words = self.texts().filter(|(kind, _)| *kind != Kind::Tag);
        words.map(|(_, text)| text)
    }

    /// The `(X)` field, or else the first valid `pri:`.
    pub(crate) fn restored_priority(&self) -> Option<Priority> {
        self.priority().or_else(|| {
            self.of_kind(Kind::Tag).find_map(|t| match t.value {
                [letter] if t.key == b"pri" => Priority::new(*letter),
                _ => None,
            })
        })
    }

    fn stamps(&self) -> Stamps {
        Stamps {
            done: self.done,
            priority: self.priority,
            completed: self.completed,
            created: self.created,
        }
    }

    /// Parses `raw` as this line's replacement, with this line's ending.
    fn rebuilt(&self, raw: Vec<u8>) -> Self {
        let mut line = Self::parse(raw);
        line.eol = self.eol;
        line
    }

    /// Whether a byte that is not a space or a tab is at `at`.
    fn touches(&self, at: usize) -> bool {
        self.raw.get(at).is_some_and(|b| !is_gap(*b))
    }

    fn checked(&self, line: Self) -> Result<Self, EditError> {
        if line.stamps() == self.stamps() {
            Ok(line)
        } else {
            Err(EditError::Refused(line))
        }
    }

    /// The line without every token `matches` accepts, whatever stamps
    /// that makes it read as: the bytes that taking them one by one from
    /// the last ([`Line::without`]) leaves, but the marks that end a
    /// project or context stay, in place of the gap, on the word before it
    /// when nothing touches them and [`takes_marks`] allows.
    pub(crate) fn cut(
        &self,
        matches: impl Fn(&TokenView<'_>) -> bool,
    ) -> Self {
        let slice = |from, to| self.raw.get(from..to).unwrap_or_default();
        let first = self.tokens.get(0).map_or(0, |t| t.start);
        let (mut raw, mut from) = (Vec::new(), 0);
        // The last word kept, until marks are offered to it: asked once,
        // it costs one reading however many names follow it.
        let mut word = None;
        for tok in self.tokens() {
            if !matches(&tok) {
                word = Some(tok.text);
                continue;
            }
            if from == 0 {
                #[cfg(test)]
                super::build::CUT.with(|n| n.set(n.get() + 1));
                raw.reserve_exact(self.raw.len());
            }
            raw.extend_from_slice(slice(from, tok.start));
            let name = tok.start + tok.name_text().len();
            from = tok.start + tok.text.len();
            let next = self.raw.get(from).copied();
            if !next.is_none_or(is_gap) {
                continue;
            }
            if name < from
                && word.take().is_some_and(|w| takes_marks(w, tok.text))
            {
                from = name;
                let gap = raw.iter().rev().take_while(|b| is_gap(**b));
                raw.truncate(raw.len() - gap.count());
            } else {
                from += shed_gap(&mut raw, first, next.is_some());
            }
        }
        if from == 0 {
            return self.clone();
        }
        raw.extend_from_slice(slice(from, self.raw.len()));
        // The first word, when cut, takes the gap after it.
        shed_first_gap(&mut raw, first);
        self.rebuilt(raw)
    }

    /// [`Line::cut`], refused as [`Line::remove_token`] is.
    pub(crate) fn cut_checked(
        &self,
        matches: impl Fn(&TokenView<'_>) -> bool,
    ) -> Result<Self, EditError> {
        self.checked(self.cut(matches))
    }

    /// Drops the `i`-th token and one adjoining space (the one before it,
    /// or the one after it for the first word, or after a tab), keeping
    /// other spacing: a tab before a token stays, so the words it parts
    /// do not become a priority or a date. A token that touches the next
    /// one takes no space with it.
    ///
    /// # Errors
    ///
    /// [`EditError::Refused`] when a word that follows the token would
    /// become a done mark, priority or date.
    pub(crate) fn remove_token(&self, i: usize) -> Result<Self, EditError> {
        self.checked(self.without(i)?)
    }

    /// [`Line::remove_token`] without the check: the line may read as
    /// other stamps.
    pub(super) fn without(&self, i: usize) -> Result<Self, EditError> {
        let tok = self.tokens.get(i).ok_or(EditError::NoToken)?;
        let (mut start, mut end) = (tok.start, tok.end);
        let gap = |at: usize| self.raw.get(at).copied().is_some_and(is_gap);
        let after = gap(end);
        // The first word, or one after a tab, takes the gap after it.
        let first = i == 0 || after && self.raw.get(start - 1) == Some(&b'\t');
        if first {
            end += usize::from(after);
        } else {
            start -= usize::from(!self.touches(end) && gap(start - 1));
        }
        let mut raw = self.raw.get(..start).unwrap_or_default().to_vec();
        raw.extend_from_slice(self.raw.get(end..).unwrap_or_default());
        Ok(self.rebuilt(raw))
    }

    /// The raw line with `text` spliced in at its end, or before the
    /// spaces and `id:` that end it when `before_id` (the id then stays
    /// last and keeps the gap the line has before it), after one space
    /// when `spaced` and something precedes it.
    pub(crate) fn splice(
        &self,
        text: &[u8],
        spaced: bool,
        before_id: bool,
    ) -> Vec<u8> {
        let first = self.tokens.get(0).map_or(0, |t| t.start);
        let at = if before_id {
            self.append_at()
        } else {
            self.raw.len()
        };
        let (head, tail) = self.raw.split_at(at);
        let mut raw = head.to_vec();
        if spaced && at > first {
            raw.push(b' ');
        }
        raw.extend_from_slice(text);
        if tail.first().is_some_and(|b| !is_gap(*b)) {
            raw.push(b' ');
        }
        raw.extend_from_slice(tail);
        raw
    }

    /// Appends `token` after one space, or without the space when the
    /// description has no tokens; before an `id:` that ends the line,
    /// which then stays last, unless `token` is an `id:` itself. When
    /// `token` is a single token, [`Line::remove_token`] of the new token
    /// restores the line; a word that splits into names adds more than
    /// one. An empty `token` changes nothing.
    ///
    /// # Errors
    ///
    /// [`EditError::Refused`] when `token` would become a done mark,
    /// priority or date.
    pub(crate) fn append_token(
        &self,
        token: &[u8],
    ) -> Result<Self, EditError> {
        self.checked(self.with_token(token))
    }

    /// [`Line::append_token`] without the check: the line may read as
    /// other stamps.
    pub(crate) fn with_token(&self, token: &[u8]) -> Self {
        if token.is_empty() {
            return self.clone();
        }
        let before_id = !token.starts_with(b"id:");
        let raw = self.splice(token, !self.tokens.is_empty(), before_id);
        self.rebuilt(raw)
    }

    /// Sets the text of the `i`-th token to `text`; `None` when there is
    /// no such token. A token that touched the old one is set apart by a
    /// space, so that it does not fuse with `text`.
    pub(crate) fn replace_token(&self, i: usize, text: &[u8]) -> Option<Self> {
        let tok = self.tokens.get(i)?;
        let mut raw = self.raw.get(..tok.start)?.to_vec();
        raw.extend((i > 0 && self.touches(tok.start - 1)).then_some(b' '));
        raw.extend_from_slice(text);
        raw.extend(self.touches(tok.end).then_some(b' '));
        raw.extend_from_slice(self.raw.get(tok.end..)?);
        Some(self.rebuilt(raw))
    }
}

impl AsRef<[u8]> for Line {
    /// The line without its line ending, as [`Line::raw`].
    fn as_ref(&self) -> &[u8] {
        self.raw()
    }
}

/// Whether `word` can open a `key:value` tag: its first byte is an ASCII
/// letter or any byte of a non-ASCII char, so `10:30` is text and `é:1`
/// a tag.
pub fn starts_key(word: &[u8]) -> bool {
    matches!(word.first(), Some(b'a'..=b'z' | b'A'..=b'Z' | 0x80..))
}

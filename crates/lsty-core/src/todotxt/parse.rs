use std::sync::Arc;

use super::{
    build::{Parts, build, same_head},
    file::File,
    line::{
        Day, Eol, Kind, Line, Priority, Stamp, TokenView, is_stamp, starts_key,
    },
    name::trim_name,
    share,
    tokens::{Builder, Token, Tokens},
};

/// The UTF-8 byte order mark.
pub(crate) const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

pub(super) fn parse_file(data: &[u8]) -> File {
    let (bom, data) = match data.strip_prefix(&BOM) {
        Some(rest) => (true, rest),
        None => (false, data),
    };
    let quoting = data.contains(&b'`');
    let mut tokens = Builder::default();
    let mut scanned = Vec::new();
    for chunk in data.split_inclusive(|b| *b == b'\n') {
        let (raw, eol) = match chunk.strip_suffix(b"\n") {
            Some(raw) => match raw.strip_suffix(b"\r") {
                Some(raw) => (raw, Eol::CrLf),
                None => (raw, Eol::Lf),
            },
            None => (chunk, Eol::None),
        };
        let raw = share(raw);
        let head = Head::of(&raw);
        let first = tokens.len();
        if quoting {
            quoting_words(&raw, head.desc_start).for_each(|t| tokens.push(t));
        } else {
            words(&raw, head.desc_start).for_each(|t| tokens.push(t));
        }
        let len = tokens.len() - first;
        scanned.push((raw, eol, head, first, len));
    }
    let store = tokens.finish();
    let lines = scanned
        .into_iter()
        .map(|(raw, eol, head, first, len)| {
            head.line(raw, eol, store.tokens(first, len))
        })
        .collect();
    File { lines, bom }
}

pub(super) fn parse_line(raw: &Arc<[u8]>) -> Line {
    let head = Head::of(raw);
    let tokens = Tokens::alone(quoting_words(raw, head.desc_start));
    head.line(Arc::clone(raw), Eol::None, tokens)
}

/// How many bytes of `raw` are its done mark, priority and dates, as
/// [`Line::head`], without its tokens.
pub(crate) fn head_len<T: AsRef<[u8]> + ?Sized>(raw: &T) -> usize {
    Head::of(raw.as_ref()).desc_start
}

/// The day `raw`, a done line, records, as [`Line::day`], from its head
/// alone.
pub(crate) fn day_of(raw: &Arc<[u8]>) -> Day {
    Day(Head::of(raw).completed)
}

/// The own id of `raw`, its first `id:` tag, read as [`parse_line`] reads
/// it, without keeping its tokens.
pub(crate) fn raw_id<T: AsRef<[u8]> + ?Sized>(raw: &T) -> Option<&[u8]> {
    let raw = raw.as_ref();
    let mut words = quoting_words(raw, Head::of(raw).desc_start);
    let id = words.find(|t| {
        t.kind == Kind::Tag && raw.get(t.start..t.colon) == Some(b"id")
    })?;
    raw.get(id.colon + 1..id.end)
}

/// The ids that the `dep:` tags of `raw` name, as [`Line::deps`], without
/// keeping its tokens. Where nothing is quoted, only a word that starts with
/// `dep:` is looked into.
pub fn raw_deps<T: AsRef<[u8]> + ?Sized>(
    raw: &T,
) -> impl Iterator<Item = &[u8]> {
    let raw = raw.as_ref();
    let quoted = raw.contains(&b'`');
    let parts = raw.split(move |b| !quoted && is_gap(*b));
    let parts = parts.filter(move |p| quoted || p.starts_with(b"dep:"));
    parts.flat_map(|part| {
        // `classify` called here too is no longer inlined in the reader
        let tags = quoting_words(part, 0).filter(|t| t.kind == Kind::Tag);
        tags.filter_map(|t| part.get(t.start..t.end)?.strip_prefix(b"dep:"))
    })
}

/// The tokens of the description of `raw`, read as [`Line::parse`] reads
/// them, without keeping them.
pub fn raw_tokens<T: AsRef<[u8]> + ?Sized>(
    raw: &T,
) -> impl Iterator<Item = TokenView<'_>> {
    let raw = raw.as_ref();
    let words = quoting_words(raw, Head::of(raw).desc_start);
    words.map(|t| TokenView::of(raw, t))
}

/// The done mark, priority and dates at the start of a line.
pub(super) struct Head {
    blank: bool,
    done: bool,
    priority: Option<Priority>,
    completed: Option<Stamp>,
    created: Option<Stamp>,
    pub(super) desc_start: usize,
}

impl Head {
    /// The line of `raw`, with this head, its ending and its tokens.
    const fn line(self, raw: Arc<[u8]>, eol: Eol, tokens: Tokens) -> Line {
        Line {
            blank: self.blank,
            desc_start: self.desc_start,
            eol,
            done: self.done,
            priority: self.priority,
            completed: self.completed,
            created: self.created,
            tokens,
            raw,
        }
    }

    /// The head of `raw`; a blank line has none, and its description
    /// starts at its end.
    pub(super) fn of(raw: &[u8]) -> Self {
        let blank = Line::is_blank_text(raw);
        let rest = |pos: usize| raw.get(pos..).unwrap_or_default();
        let done = raw.starts_with(b"x ");
        let mut pos = if done { 2 } else { 0 };
        let priority = cut_priority(rest(pos));
        pos += priority.map_or(0, |_| 4);
        // A done line's first date is its completion date, and only then
        // can a creation date follow.
        let first = cut_date(rest(pos));
        pos += first.map_or(0, |_| 11);
        let (completed, created) = if done {
            let second = first.and_then(|_| cut_date(rest(pos)));
            pos += second.map_or(0, |_| 11);
            (first, second)
        } else {
            (None, first)
        };
        Self {
            blank,
            done,
            priority,
            completed,
            created,
            desc_start: if blank { raw.len() } else { pos },
        }
    }
}

/// The line `parts` build, when its head reads back with them.
pub(crate) fn exact(parts: &Parts<'_>) -> Option<Vec<u8>> {
    let raw = build(parts);
    let head = Head::of(&raw);
    let read = Parts {
        done: head.done,
        priority: head.priority,
        completed: head.completed,
        created: head.created,
        description: raw.get(head.desc_start..).unwrap_or_default(),
    };
    same_head(&read, parts).then_some(raw)
}

/// Whether the text of `open`, the parts of an open line, would read as
/// stamps without the creation date in front of it.
pub(crate) fn needs_date(open: &Parts<'_>) -> bool {
    let text = open.description;
    let end = text.iter().position(|b| *b == b' ');
    let word = end.and_then(|end| text.get(..end));
    word.is_some_and(|w| {
        is_date(w) || (open.priority.is_none() && is_stamp(w))
    })
}

/// The stamps a typed text starts with, in the grammar of a line's head,
/// and the text after them. A stamp may also end the text, a priority
/// letter may be lower case, and blanks before a stamp after the first
/// are skipped; the description starts after the space of the last
/// stamp. `text` is trimmed.
pub(crate) fn typed_parts(text: &[u8]) -> Parts<'_> {
    let mut at = 0;
    let done = typed_stamp(text, &mut at, 1, |w| (w == b"x").then_some(()));
    let priority = typed_stamp(text, &mut at, 3, |w| match *w {
        [b'(', letter, b')'] => Priority::new(letter.to_ascii_uppercase()),
        _ => None,
    });
    let first = typed_stamp(text, &mut at, 10, Stamp::parse);
    let (completed, created) = if done.is_some() {
        (first, typed_stamp(text, &mut at, 10, Stamp::parse))
    } else {
        (None, first)
    };
    Parts {
        done: done.is_some(),
        priority,
        completed,
        created,
        description: text.get(at..).unwrap_or_default(),
    }
}

/// The stamp `read` finds in the `len` bytes of `text` after `*at` and
/// the blanks there, when a space or the end of `text` follows them;
/// `*at` then moves past that space.
fn typed_stamp<T>(
    text: &[u8],
    at: &mut usize,
    len: usize,
    read: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    let rest = text.get(*at..).unwrap_or_default();
    let from = *at + rest.iter().take_while(|b| is_gap(**b)).count();
    let end = from + len;
    let found = read(text.get(from..end)?)?;
    if !matches!(text.get(end), None | Some(b' ')) {
        return None;
    }
    *at = (end + 1).min(text.len());
    Some(found)
}

fn cut_priority(s: &[u8]) -> Option<Priority> {
    match s {
        [b'(', letter, b')', b' ', ..] => Priority::new(*letter),
        _ => None,
    }
}

/// A date and the space after it, at the start of `s`.
fn cut_date(s: &[u8]) -> Option<Stamp> {
    (s.get(10) == Some(&b' '))
        .then(|| Stamp::parse(s.get(..10)?))
        .flatten()
}

/// Whether `s` is `YYYY-MM-DD` and a real calendar date.
pub(crate) fn is_date(s: &[u8]) -> bool {
    let [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] = *s else {
        return false;
    };
    let digits = [y1, y2, y3, y4, m1, m2, d1, d2];
    if !digits.iter().all(u8::is_ascii_digit) {
        return false;
    }
    let num = |a: u8, b: u8| u32::from(a - b'0') * 10 + u32::from(b - b'0');
    let year = num(y1, y2) * 100 + num(y3, y4);
    let (month, day) = (num(m1, m2), num(d1, d2));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// Whether `b` separates tokens: a space or a tab.
pub const fn is_gap(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// The tokens of `raw` from byte `from` on: runs of bytes that are not
/// spaces or tabs.
fn words(raw: &[u8], from: usize) -> Words<'_> {
    Words { raw, at: from }
}

#[derive(Clone)]
struct Words<'a> {
    raw: &'a [u8],
    /// Where the search for the next token starts.
    at: usize,
}

impl Iterator for Words<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        let rest = self.raw.get(self.at..)?;
        let start = self.at + rest.iter().position(|b| !is_gap(*b))?;
        let rest = self.raw.get(start..).unwrap_or_default();
        let len = word_len(rest);
        self.at = start + len;
        Some(classify(rest.get(..len).unwrap_or_default(), start))
    }
}

/// The length of the token at the start of `rest`: up to the next gap or,
/// in a word that starts with `+` or `@`, up to where a new name starts.
fn word_len(rest: &[u8]) -> usize {
    let starts = is_sigil(rest.first());
    let ends = |(i, b): (usize, &u8)| {
        is_gap(*b) || (starts && i > 0 && opens_name(rest, i, Some(b)))
    };
    rest.iter().enumerate().position(ends).unwrap_or(rest.len())
}

fn is_sigil(b: Option<&u8>) -> bool {
    matches!(b, Some(b'+' | b'@'))
}

/// Whether a new name starts at `b`, byte `i` of a name or of a word that
/// starts with `+` or `@`: at a later `+` or `@` followed by a letter, a
/// digit or a non-ASCII byte.
pub(super) fn opens_name(word: &[u8], i: usize, b: Option<&u8>) -> bool {
    let letter = |b: Option<&u8>| {
        b.is_some_and(|b| !b.is_ascii() || b.is_ascii_alphanumeric())
    };
    is_sigil(b) && letter(word.get(i + 1))
}

/// `words`, but a word that lies in or touches a quoted span is a plain
/// word with its `colon` set to 1.
pub(super) fn quoting_words(
    raw: &[u8],
    from: usize,
) -> impl Iterator<Item = Token> + Clone + '_ {
    let mut span = next_span(raw, from);
    words(raw, from).map(move |token| {
        #[cfg(test)]
        super::build::WORDS.with(|n| n.set(n.get() + 1));
        while let Some((_, end)) = span.filter(|&(_, end)| end <= token.start)
        {
            span = next_span(raw, end);
        }
        match span {
            Some((open, _)) if (..token.end).contains(&open) => Token {
                kind: Kind::Word,
                colon: 1,
                ..token
            },
            _ => token,
        }
    })
}

/// Whether a cut of `desc` just before byte `at` falls inside a quoted
/// span, so that it would split the span.
pub fn inside_span(desc: &[u8], at: usize) -> bool {
    std::iter::successors(next_span(desc, 0), |&(_, end)| next_span(desc, end))
        .any(|(open, close)| open < at && at < close)
}

/// The first span of `raw` from byte `from` on that backticks quote, as
/// a byte range that includes the backticks. A backtick opens a span and
/// the next one closes it; two in a row quote nothing, and a backtick
/// with no later one is plain.
pub(super) fn next_span(raw: &[u8], from: usize) -> Option<(usize, usize)> {
    let tick = |from: usize| {
        Some(from + raw.get(from..)?.iter().position(|b| *b == b'`')?)
    };
    let mut open = tick(from)?;
    loop {
        let close = tick(open + 1)?;
        if close > open + 1 {
            return Some((open, close + 1));
        }
        open = tick(close + 1)?;
    }
}

/// The first matching row of the token table wins.
fn classify(word: &[u8], start: usize) -> Token {
    let end = start + word.len();
    let mut token = Token {
        kind: Kind::Word,
        start,
        end,
        colon: 0,
    };
    let colon = word.iter().position(|b| *b == b':');
    let one_colon =
        |c: usize| !word.get(c + 1..).unwrap_or_default().contains(&b':');
    // A value that starts with `//` is a URL, which is text; only
    // `file:` keeps the form.
    let url = |c: usize| {
        word.get(c + 1..c + 3) == Some(b"//") && word.get(..c) != Some(b"file")
    };
    let named = || !trim_name(word.get(1..).unwrap_or_default()).is_empty();
    match (word.first(), colon) {
        (Some(b'+'), _) if named() => token.kind = Kind::Project,
        (Some(b'@'), _) if named() => token.kind = Kind::Context,
        (_, Some(c))
            if starts_key(word)
                && c + 1 < word.len()
                && one_colon(c)
                && !url(c) =>
        {
            token.kind = Kind::Tag;
            token.colon = start + c;
        }
        _ => {}
    }
    token
}

use std::{borrow::Cow, collections::HashSet, hash::Hash};

use jiff::{Timestamp, civil::DateTime, tz::Offset};

use super::{
    line::{Kind, Line, Priority, TokenView},
    parse::is_date,
};

/// The unit of a recurrence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecUnit {
    /// `d`.
    Day,
    /// `w`.
    Week,
    /// `m`.
    Month,
    /// `y`.
    Year,
    /// `b`: business days.
    Business,
}

impl RecUnit {
    /// The unit's letter as written: `d`, `w`, `m`, `y` or `b`.
    pub(crate) const fn letter(self) -> u8 {
        match self {
            Self::Day => b'd',
            Self::Week => b'w',
            Self::Month => b'm',
            Self::Year => b'y',
            Self::Business => b'b',
        }
    }

    pub(crate) const fn from_letter(letter: u8) -> Option<Self> {
        match letter {
            b'd' => Some(Self::Day),
            b'w' => Some(Self::Week),
            b'm' => Some(Self::Month),
            b'y' => Some(Self::Year),
            b'b' => Some(Self::Business),
            _ => None,
        }
    }
}

/// A recurrence, `[+]N<unit>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rec {
    /// Whether the value had a leading `+`.
    pub(crate) strict: bool,
    /// How many units, 1 to 9999.
    pub(crate) n: u16,
    /// The unit.
    pub(crate) unit: RecUnit,
}

impl Rec {
    /// Parses `[+]N<unit>`; `None` for anything else.
    pub(crate) fn parse(v: &[u8]) -> Option<Self> {
        let (strict, v) = match v.strip_prefix(b"+") {
            Some(rest) => (true, rest),
            None => (false, v),
        };
        let (&unit, digits) = v.split_last()?;
        let unit = RecUnit::from_letter(unit)?;
        if digits.first() == Some(&b'0')
            || digits.is_empty()
            || digits.len() > 4
            || !digits.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        let n = digits
            .iter()
            .fold(0u16, |acc, d| acc * 10 + u16::from(d - b'0'));
        Some(Self { strict, n, unit })
    }
}

/// The typed view of a line's first-class tags. It borrows the line.
///
/// The first token of a single-valued key counts, and a bad value leaves
/// the field unset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags<'a> {
    /// The `due:` date, `YYYY-MM-DD`.
    pub due: Option<&'a str>,
    /// The `t:` date, `YYYY-MM-DD`.
    pub threshold: Option<&'a str>,
    /// The `rec:` value.
    pub rec: Option<Rec>,
    /// The `pri:` letter.
    pub pri: Option<Priority>,
    /// The `started:` time, in UTC.
    pub started: Option<Timestamp>,
    /// The `ended:` time, in UTC.
    pub ended: Option<Timestamp>,
    /// Whether a `started:` token is present, whatever its value.
    pub underway: bool,
    /// The `owner:` value.
    pub owner: Option<&'a [u8]>,
    /// The `id:` value, as written by whichever tool wrote it.
    pub id: Option<&'a [u8]>,
    /// The `dep:` values, in order of first appearance up to `FEW` of them,
    /// as read past that: a line with more may name one twice, and the list
    /// build keeps each once.
    pub deps: Vec<&'a [u8]>,
    /// The values of the `id:` tags after the first.
    pub extra_ids: Vec<&'a [u8]>,
    /// First-class tags with a bad value.
    pub invalid: Vec<TokenView<'a>>,
}

/// A key lsty does something with. Any other key is the person's own.
/// `Wontdo` stays the last of those with a single value: `SINGLE` follows
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Due,
    Threshold,
    Rec,
    Pri,
    Started,
    Ended,
    Owner,
    Id,
    Wontdo,
    Dep,
    File,
}

const _: () = assert!(Key::Dep as usize == Key::SINGLE);

impl Key {
    /// How many keys have a single value.
    pub(crate) const SINGLE: usize = Self::Wontdo as usize + 1;
    /// As many flags, rounded up: one store clears them for each line.
    const FLAGS: usize = Self::SINGLE.next_power_of_two();

    pub(crate) fn of(key: &[u8]) -> Option<Self> {
        match key {
            b"due" => Some(Self::Due),
            b"t" => Some(Self::Threshold),
            b"rec" => Some(Self::Rec),
            b"pri" => Some(Self::Pri),
            b"started" => Some(Self::Started),
            b"ended" => Some(Self::Ended),
            b"owner" => Some(Self::Owner),
            b"id" => Some(Self::Id),
            b"wontdo" => Some(Self::Wontdo),
            b"dep" => Some(Self::Dep),
            b"file" => Some(Self::File),
            _ => None,
        }
    }

    /// The key when only the first tag with it counts.
    pub(crate) fn single(key: &[u8]) -> Option<Self> {
        Self::of(key).filter(|k| k.index() < Self::SINGLE)
    }

    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// The text of the tag that counts for each key with a single value, as a
/// line is read.
#[derive(Clone, Default)]
pub(crate) struct Firsts<'a>(pub(crate) [Option<&'a [u8]>; Key::SINGLE]);

impl<'a> Firsts<'a> {
    /// Reads the next tag of the line: whether one before it counts.
    pub(crate) fn ignores(&mut self, tag: TokenView<'a>) -> bool {
        let Some(key) = Key::single(tag.key) else {
            return false;
        };
        let first = &mut self.0[key.index()];
        first.is_some() || {
            *first = Some(tag.text);
            false
        }
    }
}

/// The keys of the claim tags: when a claim started and ended, and who
/// holds it.
pub(crate) const CLAIM_KEYS: [&str; 3] = ["started", "ended", "owner"];

/// Whether `key` is one of the `CLAIM_KEYS`.
#[must_use]
pub fn is_claim_key(key: &[u8]) -> bool {
    CLAIM_KEYS.iter().any(|k| k.as_bytes() == key)
}

/// Whether a tag has no line of its own in `show` and the detail panel:
/// a key with a field of its own, `dep` or `file`, and `pri` on a done
/// task.
pub fn is_structural(key: &[u8], done: bool) -> bool {
    match Key::of(key) {
        Some(Key::Pri) => done,
        Some(Key::Wontdo) | None => false,
        Some(_) => true,
    }
}

fn date(v: &[u8]) -> Option<&str> {
    std::str::from_utf8(v).ok().filter(|_| is_date(v))
}

/// `YYYY-MM-DDTHHMMZ` as an instant, when it is a real one.
fn instant(v: &[u8]) -> Option<Timestamp> {
    parse_stamp(v).and_then(|at| Offset::UTC.to_timestamp(at).ok())
}

/// `YYYY-MM-DDTHHMMZ` as a civil date and time, when it is a real one.
pub(crate) fn parse_stamp(v: &[u8]) -> Option<DateTime> {
    let [
        y1,
        y2,
        y3,
        y4,
        b'-',
        m1,
        m2,
        b'-',
        d1,
        d2,
        b'T',
        h1,
        h2,
        i1,
        i2,
        b'Z',
    ] = *v
    else {
        return None;
    };
    let num = |a: u8, b: u8| -> Option<i8> {
        (a.is_ascii_digit() && b.is_ascii_digit())
            .then(|| i8::try_from((a - b'0') * 10 + (b - b'0')).ok())?
    };
    let year = i16::from(num(y1, y2)?) * 100 + i16::from(num(y3, y4)?);
    DateTime::new(
        year,
        num(m1, m2)?,
        num(d1, d2)?,
        num(h1, h2)?,
        num(i1, i2)?,
        0,
        0,
    )
    .ok()
}

impl<'a> Tags<'a> {
    /// The `dep:` values of the line, each once, in order of first
    /// appearance: what a reader that lists them wants.
    pub fn distinct_deps(&self) -> Cow<'_, [&'a [u8]]> {
        if self.deps.len() <= FEW {
            return Cow::Borrowed(&self.deps);
        }
        let mut deps = self.deps.clone();
        first_of_each(&mut deps);
        Cow::Owned(deps)
    }

    /// Adds a prerequisite as the line reads it: a repeat among the first
    /// `FEW` is dropped, past them it is kept (the list build drops it
    /// once, where it is built).
    fn add_dep(&mut self, value: &'a [u8]) {
        match self.deps.len() {
            0 => self.deps.push(value),
            n if n < FEW => {
                if !scan(self.deps.iter().copied(), value) {
                    self.deps.push(value);
                }
            }
            _ => self.push_many(value),
        }
    }

    #[cold]
    #[inline(never)]
    fn push_many(&mut self, value: &'a [u8]) {
        self.deps.push(value);
    }

    fn add(&mut self, tok: TokenView<'a>, seen: &mut [bool; Key::FLAGS]) {
        if tok.key == b"dep" {
            self.add_dep(tok.value);
            return;
        }
        let Some(key) = Key::single(tok.key) else {
            return;
        };
        let flag = &mut seen[key.index()];
        if *flag {
            let id = key == Key::Id;
            self.extra_ids.extend(id.then_some(tok.value));
            return;
        }
        *flag = true;
        if !self.set(key, tok.value) {
            self.invalid.push(tok);
        }
    }

    /// Stores a value; false when it is a bad one.
    fn set(&mut self, key: Key, v: &'a [u8]) -> bool {
        match key {
            Key::Due => {
                self.due = date(v);
                self.due.is_some()
            }
            Key::Threshold => {
                self.threshold = date(v);
                self.threshold.is_some()
            }
            Key::Rec => {
                self.rec = Rec::parse(v);
                self.rec.is_some()
            }
            Key::Pri => {
                self.pri = match v {
                    [letter] => Priority::new(*letter),
                    _ => None,
                };
                self.pri.is_some()
            }
            Key::Started => {
                self.underway = true;
                self.started = instant(v);
                self.started.is_some()
            }
            Key::Ended => {
                self.ended = instant(v);
                self.ended.is_some()
            }
            Key::Owner => {
                self.owner = Some(v);
                true
            }
            Key::Id => {
                self.id = Some(v);
                true
            }
            Key::Wontdo | Key::Dep | Key::File => true,
        }
    }
}

/// How many values are compared one by one; more go through a set.
pub(crate) const FEW: usize = 8;

/// Counts `values` compared or hashed by a question about links
/// (`WORDS`).
pub(crate) fn compared(
    #[cfg_attr(
        not(test),
        expect(unused_variables, reason = "counted in tests")
    )]
    values: usize,
) {
    #[cfg(test)]
    super::build::WORDS.with(|n| n.set(n.get() + values));
}

/// Whether `few` has `value`, counting each item compared.
pub(crate) fn scan<T: PartialEq + Copy>(
    few: impl IntoIterator<Item = T>,
    value: T,
) -> bool {
    few.into_iter().any(|have| {
        compared(1);
        have == value
    })
}

/// `values` without the repeats after a value's first: few compared one
/// by one, many each found in a set.
pub(crate) fn first_of_each<T: Copy + Eq + Hash>(values: &mut Vec<T>) {
    if values.len() > FEW {
        compared(values.len());
        let mut seen = HashSet::with_capacity(values.len());
        values.retain(|&value| seen.insert(value));
        return;
    }
    let mut kept = 0;
    for at in 0..values.len() {
        let value = values[at];
        if !scan(values[..kept].iter().copied(), value) {
            values[kept] = value;
            kept += 1;
        }
    }
    values.truncate(kept);
}

impl Line {
    /// The typed view of the line's first-class tags.
    pub fn tags(&self) -> Tags<'_> {
        let mut tags = Tags::default();
        let mut seen = [false; Key::FLAGS];
        for tok in self.tokens().filter(|t| t.kind == Kind::Tag) {
            tags.add(tok, &mut seen);
        }
        tags
    }

    /// The values of the line's `dep:` tags in order, repeats included,
    /// read without a copy.
    pub fn deps(&self) -> impl Iterator<Item = &[u8]> {
        self.tokens().filter(|t| t.is_tag(b"dep")).map(|t| t.value)
    }

    /// The tags that do not count: every tag of a key with a single value,
    /// after the first.
    pub fn repeats(&self) -> Vec<TokenView<'_>> {
        let mut firsts = Firsts::default();
        self.of_kind(Kind::Tag)
            .filter(|tag| firsts.ignores(*tag))
            .collect()
    }

    /// The priority of the task whatever its state: the `(A)` field, or
    /// for a done line without one the `pri:` tag.
    pub fn effective_priority(&self) -> Option<Priority> {
        if self.priority.is_some() || !self.done {
            self.priority
        } else {
            self.tags().pri
        }
    }
}

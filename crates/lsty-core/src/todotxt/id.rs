use std::{fmt, str};

use super::raw_id;

/// The characters of a generated id: lowercase Crockford base32, which has
/// no `i`, `l`, `o` or `u`.
pub(crate) const ID_ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

const MAX_CHOSEN_LEN: usize = 64;

/// An id that lsty may write: 1 to 64 ASCII letters, digits, `-`, `_` and
/// `.`, starting with a letter or digit.
///
/// An id written by another tool may break the rule; it stays a plain
/// byte string in the tags of its line and cannot become an `Id`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(Box<str>);

impl Id {
    /// Whether lsty may write `s` as an id. Does not allocate.
    pub(crate) fn is_valid(s: impl AsRef<[u8]>) -> bool {
        let s = s.as_ref();
        s.split_first().is_some_and(|(first, rest)| {
            s.len() <= MAX_CHOSEN_LEN
                && first.is_ascii_alphanumeric()
                && rest
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(b))
        })
    }

    /// The id for `s`, or `None` when lsty may not write it.
    pub fn new(s: impl AsRef<[u8]>) -> Option<Self> {
        let bytes = s.as_ref();
        if Self::is_valid(bytes) {
            str::from_utf8(bytes).ok().map(|s| Self(s.into()))
        } else {
            None
        }
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The own id of `raw`, read only when a word `id:` of the line is of an id
/// that is `wanted`; its own may be another.
pub fn wanted_id(raw: &[u8], wanted: impl Fn(&[u8]) -> bool) -> Option<&[u8]> {
    let words = raw.split(|&b| b == b' ' || b == b'\t');
    let mut ids = words.filter_map(|w| w.strip_prefix(b"id:"));
    let first = ids.next()?;
    if !wanted(first) && !ids.any(wanted) {
        return None;
    }
    // the first is surely its own where nothing is quoted: no more is read
    let plain =
        !first.is_empty() && first.iter().all(u8::is_ascii_alphanumeric);
    if plain && !raw.contains(&b'`') {
        return Some(first);
    }
    raw_id(raw)
}

/// An id that finds its task: lsty may write it and no other line has it
/// (see `finds`). An id lsty links or names a task by is one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FoundId(Id);

impl FoundId {
    /// Only `Snapshot::found_id` makes one, of a line as read or as a
    /// write leaves it, and a write of an id it stages on a new line or one
    /// that has none: typed, chosen or drawn where no line has it
    /// (`NewId::found`, `fresh_id`, `with_id`), which the id rules hold to
    /// finding the line once written.
    pub(crate) const fn new(id: Id) -> Self {
        Self(id)
    }

    /// The id's bytes.
    pub fn bytes(&self) -> &[u8] {
        self.as_str().as_bytes()
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The id.
    pub const fn id(&self) -> &Id {
        &self.0
    }

    /// The `dep:` word that makes a line wait for the task this id finds:
    /// the one place a `dep:` is spelled, so that only an id that finds a
    /// task can be written as one.
    pub fn dep_word(&self) -> String {
        format!("dep:{}", self.0)
    }

    /// The id as owned text.
    pub fn text(self) -> String {
        self.0.0.into()
    }
}

impl fmt::Display for FoundId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

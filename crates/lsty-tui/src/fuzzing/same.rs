//! How a line a press wrote may differ from the line it was.

use lsty_core::{dates::Date, todotxt::Line};

use super::{but_tags, claims::claim_cut};

/// Whether a written line, now and before, differs only as the press says.
#[derive(Clone)]
pub(super) enum Same {
    /// Only its tags of this key differ: `dep` for a dependent unblocked or
    /// relinked.
    But(&'static [u8]),
    /// It was given the id of this `id:` tag on this day (see `given_id`).
    Id(String, Date),
    /// It is its line before without its claim tags, and its clause names
    /// the owner of that line (see `claim_cut`): a dependent stopped.
    Cut(Option<String>),
}

impl Same {
    pub(super) fn holds(&self, now: &[u8], was: &[u8]) -> bool {
        match self {
            Self::But(key) => {
                let but = |l| but_tags(l, |t| t.is_tag(key));
                but(now) == but(was)
            }
            Self::Cut(holder) => claim_cut(holder.as_deref(), now, was),
            Self::Id(tag, today) => given_id(now, was, tag, *today),
        }
    }
}

/// A line a press says it wrote, with how it may differ.
pub(super) type Written = ((usize, usize), Same);

/// Whether `now` is `was` given the `id:` tag `tag` on `today`: its first
/// `id:` tag replaced by `tag`, or `tag` appended when it has none. A line
/// with no creation date may gain one, its done date or else `today`: a
/// drawn id that leaves the text starting like a date puts it there.
fn given_id(now: &[u8], was: &[u8], tag: &str, today: Date) -> bool {
    let (now, was) = (Line::parse(now), Line::parse(was));
    let words = |d: &[u8]| -> Vec<Vec<u8>> {
        let words = d.split(|b| *b == b' ').filter(|w| !w.is_empty());
        words.map(<[u8]>::to_vec).collect()
    };
    let (mut want, tag) = (words(was.description()), tag.as_bytes().to_vec());
    let id =
        |w: &&mut Vec<u8>| Line::parse(w).tokens().any(|t| t.is_tag(b"id"));
    match want.iter_mut().find(id) {
        Some(first) => *first = tag,
        None => want.push(tag),
    }
    let (head, today) =
        (String::from_utf8_lossy(now.head()), today.to_string());
    let date = now.created().filter(|_| was.created().is_none());
    let dated = date == Some(was.completed().unwrap_or(&today));
    let head = match date.and_then(|d| head.rsplit_once(d)) {
        Some((front, back)) if dated => [front, back.trim_start()].concat(),
        _ => head.into_owned(),
    };
    words(now.description()) == want
        && head.trim_end() == String::from_utf8_lossy(was.head()).trim_end()
}

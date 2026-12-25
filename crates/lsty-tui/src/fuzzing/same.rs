//! How a line a press wrote may differ from the line it was.

use lsty_core::{
    dates::Date,
    errs::lossy,
    todotxt::{Kind as Token, Line, is_claim_key},
};

use super::{but_deps, but_tags};

/// Whether a written line, now and before, differs only as the press says.
#[derive(Clone)]
pub(super) enum Same {
    /// Only its `dep:` tags differ: it lost one or more and gained none
    /// (core `cascade.rs`, which cuts the `dep:` of a lost id).
    Unblocked,
    /// Only its `dep:` tags differ, and it has more of them: a paste put back
    /// the ones a cut took (core `relink.rs`).
    Relinked,
    /// Only its `dep:` tags differ: a `dep:` followed a renewed task to its
    /// new id ([`follows`]).
    Followed,
    /// It was given this id, in place of the one it says if it does, on
    /// this day (see `given_id`).
    Id(String, Option<String>, Date),
    /// It is its line before without its claim tags (see `but_claim`): a
    /// dependent stopped.
    Cut,
}

impl Same {
    pub(super) fn holds(&self, now: &[u8], was: &[u8]) -> bool {
        match self {
            Self::Unblocked | Self::Relinked | Self::Followed
                if but_deps(now) != but_deps(was) =>
            {
                false
            }
            Self::Unblocked => {
                let (now, was) = (Line::parse(now), Line::parse(was));
                let was: Vec<_> = was.deps().collect();
                now.deps().count() < was.len()
                    && now.deps().all(|d| was.contains(&d))
            }
            Self::Relinked => {
                Line::parse(now).deps().count()
                    > Line::parse(was).deps().count()
            }
            Self::Followed => true,
            Self::Cut => {
                now.split(|b| *b == b' ').collect::<Vec<_>>() == but_claim(was)
            }
            Self::Id(id, old, today) => {
                given_id(now, was, id, *today)
                    && old
                        .as_ref()
                        .is_none_or(|old| first_id(was).as_ref() == Some(old))
            }
        }
    }
}

/// Whether the line `now` waits for the id `id` once, as a dependent that
/// followed a renewed task to it does: a `dep:` followed to a new id that
/// the line named already is dropped (no line here starts with one that
/// holds its text off a stamp, which stays). It holds of a line the key
/// wrote as well, whose words no [`Same`] reads.
pub(super) fn follows(now: &[u8], id: &str) -> bool {
    let line = Line::parse(now);
    line.deps().filter(|d| *d == id.as_bytes()).count() == 1
}

/// Whether the line `now` differs from `was` by what all of `said` say of
/// it, together, and by nothing else: of a line stopped and named by
/// another clause too, the claim tags, which it had, are off before the
/// other is judged.
pub(super) fn all_hold(
    said: &[&Same],
    now: &[u8],
    was: &[u8],
    today: Date,
) -> bool {
    let (now, was) = (Line::parse(now), Line::parse(was));
    let (now, was) = (
        &undated(&now, &was, today)[..],
        &undated(&was, &now, today)[..],
    );
    let (cut, rest): (Vec<&Same>, Vec<_>) =
        said.iter().partition(|s| matches!(s, Same::Cut));
    if cut.is_empty() || rest.is_empty() {
        return said.iter().all(|s| s.holds(now, was));
    }
    let left = but_claim(was).join(&b' ');
    left != was && rest.iter().all(|s| s.holds(now, &left))
}

/// The line `now` less the creation date the press put in front of its
/// text, which without one would read as a stamp: `today`, on a line that
/// was `was` and had none.
fn undated(now: &Line, was: &Line, today: Date) -> Vec<u8> {
    let today = today.to_string();
    let put = now.created() == Some(&today) && was.created().is_none();
    let head = lossy(now.head());
    let bare = match head.rsplit_once(&today) {
        Some((front, _)) if put => {
            [front.as_bytes(), now.description()].concat()
        }
        _ => return now.raw().to_vec(),
    };
    let stamp = Line::parse(&bare).description() != now.description();
    if stamp { bare } else { now.raw().to_vec() }
}

/// The words of a line but its claim tags.
fn but_claim(line: &[u8]) -> Vec<&[u8]> {
    but_tags(line, |t| t.kind == Token::Tag && is_claim_key(t.key))
}

/// A line a press says it wrote, with how it may differ.
pub(super) type Written = ((usize, usize), Same);

/// The value of the first `id:` tag of `line`, if it has one.
fn first_id(line: &[u8]) -> Option<String> {
    let line = Line::parse(line);
    let id = line.tokens().find(|t| t.is_tag(b"id"))?;
    Some(lossy(id.value))
}

/// Whether `now` is `was` given the id `id` on `today`: its first `id:`
/// tag replaced by one of `id`, or that appended when it has none. A line
/// with no creation date may gain one, its done date or else `today`: a
/// drawn id that leaves the text starting like a date puts it there.
fn given_id(now: &[u8], was: &[u8], id: &str, today: Date) -> bool {
    fn words(d: &[u8]) -> Vec<&[u8]> {
        d.split(|b| *b == b' ').filter(|w| !w.is_empty()).collect()
    }
    let (now, was) = (Line::parse(now), Line::parse(was));
    let id_of = |w: &[u8]| {
        let line = Line::parse(w);
        let id = line.tokens().find(|t| t.is_tag(b"id"));
        id.map(|t| t.value.to_vec())
    };
    let (got, want) = (words(now.description()), words(was.description()));
    let at = want.iter().position(|w| id_of(w).is_some());
    let at = at.unwrap_or(want.len());
    let given = got.get(at).and_then(|w| id_of(w)) == Some(id.into())
        && got[..at] == want[..at]
        && got[at + 1..] == *want.get(at + 1..).unwrap_or_default();
    let (head, today) = (lossy(now.head()), today.to_string());
    let date = now.created().filter(|_| was.created().is_none());
    let dated = date == Some(was.completed().unwrap_or(&today));
    let head = match date.and_then(|d| head.rsplit_once(d)) {
        Some((front, back)) if dated => [front, back.trim_start()].concat(),
        _ => head,
    };
    given && head.trim_end() == lossy(was.head()).trim_end()
}

//! The notes of a claim a message says, read against the lines the write
//! touched.

use std::{collections::HashMap, iter::Peekable};

use lsty_core::{
    keys::Action,
    todotxt::{Kind, Line, TokenView, is_claim_key},
};

use super::{
    Files, Press, but_tags, line_of,
    name::Name,
    said::{archived, deleted},
};

/// What a message says of a dependent a reopening stopped.
const STOPPED: &str = " stopped: waits for ";

/// The words of a note of a claim: kept, ended or taken over.
pub(super) const CLAIMS: [&str; 3] =
    [" is claimed by ", " was claimed by ", " taken over from "];

/// Which note of a claim a clause is.
#[derive(Clone, Copy)]
pub(super) enum Note {
    /// `N is claimed by X`: the line after the write holds X's claim.
    Is,
    /// `N was claimed by X`: the line before held X's claim, the line after
    /// does not.
    Was,
    /// `N taken over from X`: the line before held X's claim, the line
    /// after has `started:` and another owner first.
    TakenOver,
}

/// The clause after a `was claimed by` that says the owner went and the
/// start stayed.
pub(super) const NOW_YOURS: &str = "now yours";

/// What a line holds of a claim, as the core reads it: whether it is done,
/// has `started:`, and who its first `owner:` names, if anyone. A deleted
/// task holds none.
#[derive(Default)]
pub(super) struct Held {
    done: bool,
    started: bool,
    owner: Option<String>,
}

impl Held {
    pub(super) fn of(line: &[u8]) -> Self {
        let line = Line::parse(line);
        let tags = line.tags();
        Self {
            done: line.is_done(),
            started: tags.underway,
            owner: tags.owner.map(|o| String::from_utf8_lossy(o).into_owned()),
        }
    }

    /// The line `(file, at)` of `files`.
    pub(super) fn at(files: &Files, (file, at): (usize, usize)) -> Self {
        let line = files[file].split(|b| *b == b'\n').nth(at);
        Self::of(line.unwrap_or_default())
    }

    /// The line as it is once reopened.
    pub(super) fn reopened(self) -> Self {
        Self {
            done: false,
            ..self
        }
    }

    /// Whether the line holds the claim of `holder`: `started:` and the
    /// holder as its first `owner:`.
    fn held_by(&self, holder: &str) -> bool {
        self.started && self.owner.as_deref() == Some(holder)
    }

    /// Whether the line is the person's own start: open, with `started:`
    /// and no owner.
    fn yours(&self) -> bool {
        self.started && self.owner.is_none() && !self.done
    }
}

/// A note of a claim in a message: the task it names, the owner, and
/// whether the product names the task by its row before the key.
pub(super) struct Claim<'a> {
    pub(super) holder: &'a str,
    pub(super) row: Option<usize>,
    /// The line of the task in the list shown now, if it is one.
    pub(super) at: Option<(usize, usize)>,
    pub(super) note: Note,
    /// The note is followed by `now yours`.
    pub(super) yours: bool,
    /// The key deleted or cut the task, and so wrote its note by the row it
    /// had in the list it read: the list shown before a plain key or a
    /// redo, which runs the key again. An undo names it as the earlier key
    /// did, so it is not this.
    pub(super) gone: bool,
    /// The body says the task left its line, as a key or as an undo or redo.
    pub(super) left: bool,
}

impl<'a> Claim<'a> {
    pub(super) fn of(
        press: &Press<'_>,
        now: &HashMap<usize, (usize, usize)>,
        body: &str,
        note: &'a str,
    ) -> Option<Self> {
        let (how, (n, holder)) = CLAIMS
            .iter()
            .zip([Note::Is, Note::Was, Note::TakenOver])
            .find_map(|(w, how)| note.split_once(w).map(|p| (how, p)))?;
        let name = Name::parse(n.trim());
        let row = name.row();
        // A count in place of `N deleted` leaves the notes.
        let deleted = deleted(Some(body)).contains(&name);
        let left =
            row.is_some() && (deleted || archived(body).contains(&name));
        let gone = press.way != Some(Action::Undo)
            && (press.cut || deleted)
            && row.is_some();
        Some(Self {
            holder,
            row,
            at: line_of(&name, now),
            note: how,
            yours: false,
            gone,
            left,
        })
    }

    /// Whether the note is true of a line, as it stood before the write and
    /// as it stands after (a deleted task holds none): `is` when the line
    /// after holds the claim, `was` when the line before did and the line
    /// after does not, taken over when the line before did and the line
    /// after has `started:` and another owner first. `now yours` follows a
    /// `was` exactly when the line after is the person's own start.
    pub(super) fn true_of(&self, before: &Held, after: &Held) -> bool {
        let (was, now) =
            (before.held_by(self.holder), after.held_by(self.holder));
        let other = after.started
            && after.owner.as_deref().is_some_and(|o| o != self.holder);
        let said = match self.note {
            Note::Is => now,
            Note::Was => was && !now,
            Note::TakenOver => was && other,
        };
        let yours = matches!(self.note, Note::Was) && after.yours();
        said && self.yours == yours
    }
}

/// How a clause links its task to the tasks it names: it stopped waiting
/// for them (and lost its claim), now waits for them, or no longer does.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Link {
    Stopped,
    Now,
    No,
}

/// A clause that says a task waits for others or not: the task, the tasks
/// it names, how, and, for a stop, whose claim it ended when it says
/// (`(was claimed by X)`).
pub(super) struct Waits {
    pub(super) task: Name,
    pub(super) names: Vec<Name>,
    pub(super) link: Link,
    pub(super) holder: Option<String>,
}

impl Waits {
    pub(super) fn of(note: &str) -> Option<Self> {
        let words = [
            (STOPPED, Link::Stopped),
            (" now waits for ", Link::Now),
            (" no longer waits for ", Link::No),
        ];
        let (task, rest, link) = words.iter().find_map(|(w, link)| {
            let (task, rest) = note.split_once(w)?;
            Some((task, rest, *link))
        })?;
        let (names, by) = match rest.split_once(" (was claimed by ") {
            Some((names, by)) => (names, Some(by)),
            None => (rest, None),
        };
        let holder = by.and_then(|b| b.strip_suffix(')')).map(str::to_owned);
        Some(Self {
            task: Name::parse(task),
            names: names.split(", ").map(Name::parse).collect(),
            link,
            holder,
        })
    }
}

/// A dependent stopped is its line before without its claim tags, and the
/// clause names the owner of that line when it was started, none when it
/// was not.
pub(super) fn claim_cut(holder: Option<&str>, now: &[u8], was: &[u8]) -> bool {
    let held = Held::of(was);
    let claim = |t: &TokenView<'_>| t.kind == Kind::Tag && is_claim_key(t.key);
    now.split(|b| *b == b' ').collect::<Vec<_>>() == but_tags(was, claim)
        && held.owner.filter(|_| held.started).as_deref() == holder
}

/// Whose claim a reopened task says it is back to.
#[derive(Debug, PartialEq)]
pub(super) enum Back<'a> {
    To(&'a str),
    YoursAgain,
}

impl<'a> Back<'a> {
    fn of(note: &'a str) -> Option<Self> {
        match note.strip_prefix("back to ") {
            Some(owner) => Some(Self::To(owner)),
            None => (note == "yours again").then_some(Self::YoursAgain),
        }
    }
}

/// What a reopened task says of its claim, by the line after the write:
/// back to its first owner, or the person's own start, when it is open and
/// started; nothing when it is not.
pub(super) fn back_to(after: &Held) -> Option<Back<'_>> {
    let open = after.started && !after.done;
    let back = after.owner.as_deref().map_or(Back::YoursAgain, Back::To);
    open.then_some(back)
}

/// A clause `N reopened` (or `N reopened as M`) and the clauses that follow
/// it for the same task: whose claim it is back to, and a stop.
pub(super) struct Reopen<'a> {
    /// The place of the task now.
    pub(super) now: Name,
    /// The place of the task before the key, when a clause then stopped it.
    pub(super) stopped: Option<Name>,
    pub(super) back: Option<Back<'a>>,
}

impl<'a> Reopen<'a> {
    /// Reads the clause `note`, and takes the clause after it that says
    /// whose claim the task is back to from `notes`.
    pub(super) fn of(
        note: &'a str,
        notes: &mut Peekable<impl Iterator<Item = &'a str>>,
    ) -> Option<Self> {
        let (from, rest) = note.split_once(" reopened")?;
        let now = Name::parse(rest.strip_prefix(" as ").unwrap_or(from));
        let back = notes.peek().and_then(|n| Back::of(n));
        notes.next_if(|_| back.is_some());
        let stop = notes.peek().and_then(|n| Waits::of(n));
        let stop = stop.filter(|s| s.link == Link::Stopped && s.task == now);
        let stopped = stop.map(|_| Name::parse(from));
        Some(Self { now, stopped, back })
    }
}

#[cfg(test)]
#[path = "claims_tests.rs"]
mod tests;

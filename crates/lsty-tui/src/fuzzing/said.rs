//! What a message says: the names its clauses give.

use super::name::Name;
use crate::messages::STICKY;

/// The clauses of a message before its sticky note, trimmed.
pub(super) fn clauses(message: &str) -> impl Iterator<Item = &str> {
    let said = message.split(STICKY).next().unwrap_or(message);
    said.split(';').map(str::trim)
}

/// The names a message gives after `word`, up to the next `;` or what
/// follows the row of a task that came back still done.
pub(super) fn after<'a>(message: Option<&'a str>, word: &str) -> Vec<String> {
    let said = message.unwrap_or_default().split(word).skip(1);
    let clause = |s: &'a str| {
        let s = s.split(';').next().unwrap_or_default();
        s.trim_end_matches(STILL_DONE).split(", ")
    };
    let names = said.flat_map(clause);
    names.map(|n| n.trim().to_owned()).collect()
}

/// The words of the clauses that name a row before and a row after the
/// write: a task moved to a row, moved back from one, or reopened as one.
pub(super) const MOVES: [&str; 4] =
    [MOVED_TO, MOVED_BACK, REOPENED_AS[0], REOPENED_AS[1]];

pub(super) const MOVED_TO: &str = " moved to ";
pub(super) const MOVED_BACK: &str = " moved back from ";
/// What says a task left the done file: reopened, or back still done.
pub(super) const REOPENED_AS: [&str; 2] = [" reopened as ", " is back as "];
/// What follows the row of a task that came back still done.
const STILL_DONE: &str = ", still done";
/// The clause of a task a write archived: the task is named by its place
/// before the key, and is a row of the list no more.
pub(super) const ARCHIVED_TO: &str = "archived to ";

/// The names `archived to done.txt as N` gives.
pub(super) fn archived_to(said: &str) -> Vec<Name> {
    let archived = clauses(said).filter(|c| c.contains(ARCHIVED_TO));
    let names = archived.flat_map(|c| after(Some(c), " as "));
    names.map(|n| Name::parse(&n)).collect()
}

/// How a task a message names went to its place.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Went {
    Moved,
    /// Out of the done file, open.
    Reopened,
    /// Out of the done file as it stood there: its own text reads as done.
    StillDone,
}

/// The place a task of a message went from and to, as it names them:
/// `2 moved to 4`, `4 moved back from 2` (from 2 to 4), `line 1 moved to 1`;
/// `2 moved` and `2 moved back` leave it on its row. `3 reopened as 1` and
/// `3 is back as 1, still done` are from 3 to 1. Each with how it went.
pub(super) struct Move {
    pub(super) from: Name,
    pub(super) to: Name,
    pub(super) how: Went,
}

impl Move {
    /// Reads the clause `part`; `2 tasks moved` is a count.
    fn of(part: &str) -> Option<Self> {
        let go = |from, to, how| Some(Self { from, to, how });
        let part = part.replace("line ", "line:");
        let first = |t: &str| t.split_whitespace().next().map(Name::parse);
        let last = |t: &str| t.split_whitespace().last().map(Name::parse);
        let left = REOPENED_AS.iter().find_map(|w| part.split_once(w));
        if let Some((n, to)) = left {
            let (to, how) = match to.strip_suffix(STILL_DONE) {
                Some(to) => (to, Went::StillDone),
                None => (to, Went::Reopened),
            };
            return go(last(n)?, first(to)?, how);
        }
        let (n, rest) = part.split_once(" moved")?;
        let counted =
            |n: &Name| matches!(n, Name::Other(w) if w.starts_with("task"));
        let n = last(n).filter(|n| !counted(n))?;
        match (
            rest,
            rest.strip_prefix(" to "),
            rest.strip_prefix(" back from "),
        ) {
            ("" | " back", ..) => go(n.clone(), n, Went::Moved),
            (_, Some(to), _) => go(n, first(to)?, Went::Moved),
            (_, _, from) => go(first(from?)?, n, Went::Moved),
        }
    }
}

impl Move {
    /// The places of a move of a task to another row.
    pub(super) fn shifted(self) -> Option<[Name; 2]> {
        (self.how == Went::Moved && self.from != self.to)
            .then_some([self.from, self.to])
    }
}

/// The places each task of a message says it moved from and to.
pub(super) fn moves(message: &str) -> Vec<Move> {
    clauses(message).filter_map(Move::of).collect()
}

/// Each clause of a message before its sticky note, with whether the clause
/// after it says where the task it names was archived to.
pub(super) fn archiving(message: &str) -> impl Iterator<Item = (&str, bool)> {
    let next = clauses(message).skip(1).map(|c| c.contains(ARCHIVED_TO));
    clauses(message).zip(next.chain([false]))
}

/// The names of the tasks a message says it archived: the clause that says
/// `N done: ` or `N won't do: ` and is followed by one that says where it
/// went.
pub(super) fn archived(message: &str) -> Vec<Name> {
    let said = |(c, _): (&str, bool)| {
        let ends = [" done: ", " won't do: "];
        let (n, _) = ends.iter().find_map(|e| c.split_once(e))?;
        Some(Name::parse(n))
    };
    archiving(message)
        .filter(|c| c.1)
        .filter_map(said)
        .collect()
}

/// The names of the clauses of a message that say `N deleted`.
pub(super) fn deleted(message: Option<&str>) -> Vec<Name> {
    let parts = clauses(message.unwrap_or_default());
    parts
        .filter_map(|p| Some(Name::parse(p.strip_suffix(" deleted")?)))
        .collect()
}

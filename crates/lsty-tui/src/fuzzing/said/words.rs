//! What a clause says the line of its task holds, and counts.

use lsty_core::{
    errs::{self, TaskWords, Tasks, lossy},
    ops::Pass,
    todotxt::{Line, Priority},
};

use super::Kind;
use crate::press::Command::{self, Do, Due, Start, Stop, Wontdo};

/// Each reason a key passes a task over, with the commands that give it,
/// read off the core's `tx.pass` calls, the first the one that leaves a
/// task in that state; none leaves one archived, so that row comes last.
pub(in crate::fuzzing) const PASSES: [(Pass, &[Command]); 6] = [
    (Pass::AlreadyDone, &[Do, Wontdo, Due]),
    (Pass::AlreadyWontdo, &[Wontdo, Do, Due]),
    (Pass::Underway, &[Start]),
    (Pass::NotUnderway, &[Stop]),
    (Pass::AlreadyDue, &[Due]),
    (Pass::Archived, &[Do, Wontdo]),
];

/// The state the command `c` leaves a task in, as the reason it passes
/// over one already so ([`PASSES`]), if it says what it did.
pub(in crate::fuzzing) fn left_by(c: Command) -> Option<Pass> {
    PASSES.iter().find(|(_, cs)| cs[0] == c).map(|&(p, _)| p)
}

/// The tag a clause names.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::fuzzing) enum Tagged {
    /// The due date of this day.
    Due(String),
    /// The id, and the one it replaced when the message says so
    /// (`(was id:X)`).
    Id(String, Option<String>),
    /// The id another task's line holds (`id:I is taken by N`), which the
    /// key did not act on.
    Taken(String),
    /// Any other word, as the line holds it.
    Word(Vec<u8>),
}

impl Tagged {
    /// Whether the line holds the tag.
    pub(in crate::fuzzing) fn on(&self, line: &Line) -> bool {
        let [key, value] = match self {
            Self::Due(day) => [&b"due"[..], day.as_bytes()],
            Self::Id(id, _) | Self::Taken(id) => [&b"id"[..], id.as_bytes()],
            Self::Word(w) => return line.tokens().any(|t| t.text == *w),
        };
        line.tokens().any(|t| t.is_tag(key) && t.value == value)
    }

    /// Whether `line` holds the tag (`has`), or not, and `was`, the line
    /// before the key, did as well when `already`, else not; and held as its
    /// first `id:` the id this one replaced, when the message says which
    /// (`(was id:X)`).
    pub(in crate::fuzzing) fn held(
        &self,
        has: bool,
        already: bool,
        [line, was]: [&Line; 2],
    ) -> bool {
        let holds = |l: &Line| self.on(l) == has;
        let replaced = match self {
            Self::Id(_, Some(old)) => {
                let first = was.tokens().find(|t| t.is_tag(b"id"));
                first.is_some_and(|t| lossy(t.value) == *old)
            }
            Self::Id(_, None)
            | Self::Taken(_)
            | Self::Due(_)
            | Self::Word(_) => true,
        };
        holds(line) && holds(was) == already && replaced
    }
}

/// What a clause says the line of its task holds once the key wrote it.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::fuzzing) enum Echo {
    /// ` started` (` by X`), or (`false`) ` stopped`: whether it is
    /// underway (started, not done), and was not before the key; and the
    /// `owner:` it then holds, X or none.
    Underway(bool, Option<String>),
    /// ` is <why>`, as [`errs::pass_words`] says it: the line is in that
    /// state, and was before the key; ` is already due D` is due `D`.
    Passed { why: Pass, due: Option<String> },
    /// ` done: text` or ` won't do: text`: the state the line is in (a
    /// [`Pass`] of a task already so), and the task's words; `archived` when
    /// the clause after tells where it was archived to.
    Done {
        state: Pass,
        text: TaskWords,
        archived: bool,
    },
    /// ` tagged X`, ` due D` and ` is id:I` (a task given an id), or (`has`
    /// false) ` untagged X`: whether it holds the tag; ` already has X`,
    /// ` has no X` (`already`): and did before the key.
    Tag {
        tag: Tagged,
        has: bool,
        already: bool,
    },
    /// ` already has X; the first one counts` (or `; Y comes first and
    /// counts`): the line the key wrote has each tag's key more than once,
    /// the first time as the tag, and later as the one that counted before
    /// when the write put the tag before it.
    First(Vec<errs::First>),
    /// ` deprioritized`, or ` has no priority` (`already`): it has no
    /// priority, and did before the key.
    Deprioritized { already: bool },
    /// ` due date cleared`, or ` has no due date` (`already`): it has no due
    /// date, and did before the key.
    NoDue { already: bool },
    /// ` prioritized (A)` (from none), ` re-prioritized from (B) to (A)` or
    /// ` already has priority (A)` (from the same): the priority it had and
    /// has.
    Prioritized(Option<Priority>, Priority),
}

/// What a count says it counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::fuzzing) enum Count {
    /// `N task(s) <word>`: tasks the key did, as [`Command::did`] says.
    Did(Command),
    /// `N task(s) changed` (`true`) or `unchanged`: tasks a prompt changed.
    Changed(bool),
    /// `N task(s) moved`: tasks a prompt moved and left as they were.
    Moved,
    /// `N task(s) <word>`: tasks the key passed over, as
    /// [`errs::pass_words`] says why.
    Passed(Pass),
    /// `pasted N task(s)`, with a tail: ` (M tasks moved)`, M from 1 to
    /// N - 1, or ` (joined from K lines)` of one task, K at least 2; `moved
    /// N task(s)`: lines a paste wrote, `moved` of them tasks it moved, and
    /// the lines of foreign text it `joined` into one task, or 0.
    Pasted { moved: usize, joined: usize },
    /// `yanked N task(s)`: lines on the clipboard.
    Yanked,
}

impl Count {
    /// Whether it counts the tasks a key acted on.
    pub(in crate::fuzzing) const fn of_tasks(&self) -> bool {
        !matches!(self, Self::Pasted { .. } | Self::Yanked)
    }

    /// What the count `count` says: a count the checks read, or words that
    /// only tell.
    pub(super) fn of(count: &errs::Count) -> Kind {
        let (n, count) = match count {
            errs::Count::Tasks(n, Tasks::Did(did)) => {
                // the commands that say what they did are those that pass
                let all = PASSES.iter().flat_map(|(_, commands)| *commands);
                let by = all.copied().find(|c| c.did() == Some(*did));
                let by =
                    by.unwrap_or_else(|| panic!("no command did {did:?}"));
                (n, Self::Did(by))
            }
            errs::Count::Tasks(n, Tasks::Passed(why)) => {
                (n, Self::Passed(*why))
            }
            errs::Count::Tasks(n, Tasks::Changed(c)) => (n, Self::Changed(*c)),
            errs::Count::Tasks(n, Tasks::Moved) => (n, Self::Moved),
            errs::Count::Pasted(n, moved, joined) => {
                // the words say the lines joined only of a paste that moved
                // none, and only of one task from more than one line
                let joined = if *moved == 0 { *joined } else { 0 };
                assert!(*moved <= *n, "{moved} of {n} pasted moved");
                assert!(joined == 0 || *n == 1 && joined > 1, "{count:?}");
                (
                    n,
                    Self::Pasted {
                        moved: *moved,
                        joined,
                    },
                )
            }
            errs::Count::Yanked(n) => (n, Self::Yanked),
            errs::Count::Dropped => return Kind::Owes,
            errs::Count::Tasks(_, Tasks::NotDone | Tasks::AlreadyArchived)
            | errs::Count::Archived(..)
            | errs::Count::Blanks(_)
            | errs::Count::Duplicates(_)
            | errs::Count::Stale(_) => return Kind::Told,
        };
        Kind::Count(*n, count)
    }
}

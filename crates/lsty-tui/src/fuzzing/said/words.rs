//! The words of a clause past the task it names: words that only tell,
//! what the line of its task holds, and counts.

use lsty_core::{
    ops::{LIST_CHANGED, Pass},
    todotxt::Priority,
};

use super::Name;
use crate::{
    messages,
    press::Command::{self, Do, Due, Start, Stop, Wontdo},
};

/// Clauses that name no task, each whole (the part before ` — `): a
/// refusal, a note of a key, an undo that could not run, a twin id, and
/// the forms a date takes after the first. The product's own constant
/// where it has one; [`messages::REFUSED`] is two clauses.
const ALONE: [&str; 20] = [
    LIST_CHANGED,
    messages::REFUSED,
    messages::NO_PASTE,
    messages::PUT_BACK,
    messages::ALREADY_DUE_TODAY,
    messages::CLOSED_TASKS,
    messages::SOME_ARCHIVED,
    messages::SOME_DONE,
    messages::NO_LINK,
    "nothing to undo",
    "nothing to redo",
    "no filters to clear",
    "filters cleared",
    "a new task can't start as done",
    "can't undo: the list changed",
    "can't redo: the list changed",
    "using the todo.txt copy",
    "a weekday: monday … sunday, mon … sun",
    "an offset: 3d, +2w, -1m, 1y, 5b",
    "a date: YYYY-MM-DD",
];

/// The same after a task: what it is, or why the key left it.
const OF_TASK: [&str; 6] = [
    " would be empty",
    " is already there",
    " is in todo.txt and done.txt",
    " has no due date",
    " is done",
    " is archived",
];

/// The words a clause starts with whose rest is the person's own data: a
/// date they typed, the field the list is sorted by. (A command they typed
/// comes quoted after `unknown command `.)
const DATA: [&str; 2] = ["not a date: ", "sorted by "];

/// The words a refusal ends with, the hint after ` — ` aside, whose front
/// is what the person typed (quoted, or one word, after `id ` for an id)
/// or names a task.
const REFUSED: [&str; 5] = [
    " is not a date",
    " is not a valid id",
    " is not a reference",
    " is not a tag",
    ": a text edit can't change a stamp",
];

/// The words of a clause, or those after the task it names, and their
/// part before the hint ` — `, if any.
pub(super) struct Words<'a> {
    pub(super) text: &'a str,
    whole: &'a str,
}

impl<'a> Words<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        let whole = text.split(" — ").next().unwrap_or(text);
        Self { text, whole }
    }

    /// Whether the words of a clause that starts with a word only tell:
    /// fixed words, or words around a name or what the person typed.
    pub(super) fn told(&self) -> bool {
        let after = |w: &str| self.whole.strip_prefix(w);
        let reopen =
            after("use :reopen ").and_then(|n| n.strip_suffix(" first"));
        let whole = |w: &str| w.split(" — ").next() == Some(self.whole);
        ALONE.iter().flat_map(|w| w.split("; ")).any(whole)
            || DATA.iter().any(|w| self.text.starts_with(w))
            || after("unknown command ").is_some_and(quoted)
            || after("no task ").or(reopen).is_some_and(Name::whole)
            || self.landed_dependent(" changed since").is_some()
            || self.refused()
    }

    /// The id of a dependent a paste could not put back they say: `dep:ID
    /// not restored`, the end of a task's `changed since`, or `a dependent
    /// of ID is gone`.
    pub(super) fn unrestored(&self) -> Option<&'a str> {
        let id = self.whole.strip_prefix("dep:");
        let id = id.and_then(|t| t.strip_suffix(" not restored"));
        id.and_then(word)
            .or_else(|| self.landed_dependent(" is gone"))
    }

    /// The id of `a dependent of ID` and `end` they are: a dependent no row
    /// shows.
    fn landed_dependent(&self, end: &str) -> Option<&'a str> {
        let id = self.whole.strip_prefix("a dependent of ")?;
        id.strip_suffix(end).and_then(word)
    }

    /// Whether they are a refusal (see [`REFUSED`]) of what the person
    /// typed, quoted or one word (after `id ` for an id), or of a task.
    fn refused(&self) -> bool {
        let typed = |front: &str| {
            let one = word(front.strip_prefix("id ").unwrap_or(front));
            quoted(front) || one.is_some() || Name::whole(front)
        };
        let typed = |w: &&str| self.whole.strip_suffix(*w).is_some_and(typed);
        REFUSED.iter().any(typed)
    }

    /// Whether the words after a task only tell: see [`OF_TASK`]; the
    /// tasks it is blocked by.
    pub(super) fn told_of(&self) -> bool {
        OF_TASK.contains(&self.whole)
            || self.whole.starts_with(" is blocked by ")
    }
}

/// Whether `text` is in double quotes.
fn quoted(text: &str) -> bool {
    text.len() > 1 && text.starts_with('"') && text.ends_with('"')
}

/// `text`, when it is one word.
fn word(text: &str) -> Option<&str> {
    (!text.is_empty() && !text.contains(' ')).then_some(text)
}

/// Each reason a key passes a task over, with the commands that give it,
/// read off the core's `tx.pass` calls, the first the one that leaves a
/// task in that state. A new [`Pass`] is an `unknown clause` until it is
/// added here.
pub(in crate::fuzzing) const PASSES: [(Pass, &[Command]); 5] = [
    (Pass::AlreadyDone, &[Do, Wontdo, Due]),
    (Pass::AlreadyWontdo, &[Wontdo, Do, Due]),
    (Pass::Underway, &[Start]),
    (Pass::NotUnderway, &[Stop]),
    (Pass::AlreadyDue, &[Due]),
];

/// The state the command `c` leaves a task in, as the reason it passes
/// over one already so ([`PASSES`]), if it says what it did.
pub(in crate::fuzzing) fn left_by(c: Command) -> Option<Pass> {
    PASSES.iter().find(|(_, cs)| cs[0] == c).map(|&(p, _)| p)
}

/// What a clause says the line of its task holds once the key wrote it.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::fuzzing) enum Echo {
    /// ` started`, or (`false`) ` stopped`: whether it is underway (started,
    /// not done), and was not before the key.
    Underway(bool),
    /// ` is <why>`, as [`Pass::short`] says it: the line is in that state,
    /// and was before the key; ` is already due D` is due `D`.
    Passed { why: Pass, due: Option<String> },
    /// ` done: text` or ` won't do: text`: the state the line is in (a
    /// [`Pass`] of a task already so), and the task's words; `archived` when
    /// the clause after tells where it was archived to.
    Done {
        state: Pass,
        text: String,
        archived: bool,
    },
    /// ` tagged X`, ` due D` (the tag `due:D`) and ` is id:I` (a task given
    /// an id), or (`has` false)
    /// ` untagged X`: whether it holds the tag; ` already has X`, ` has no X`
    /// (`already`): and did before the key.
    Tag {
        tag: String,
        has: bool,
        already: bool,
    },
    /// ` deprioritized` (none): the priority it has; ` already has priority
    /// (A)`, ` has no priority` (`already`): and had before the key.
    Priority { to: Option<Priority>, already: bool },
    /// ` prioritized (A)` (from none) or ` re-prioritized from (B) to (A)`:
    /// the priority it had and has.
    Prioritized {
        from: Option<Priority>,
        to: Priority,
    },
}

impl Echo {
    /// The echo the words after a task say, if they do.
    pub(super) fn of(words: &Words<'_>, archived: bool) -> Option<Self> {
        let rest = words.text;
        let after = |w: &str| rest.strip_prefix(w);
        let underway = match rest {
            " started" => Some(Self::Underway(true)),
            " stopped" => Some(Self::Underway(false)),
            _ => None,
        };
        let passed = || {
            let rest = after(" is ")?;
            PASSES.iter().find_map(|&(why, _)| {
                let tail = rest.strip_prefix(why.short())?;
                let due = match (why, tail.strip_prefix(' ')) {
                    (Pass::AlreadyDue, Some(d)) => Some(d.to_owned()),
                    (Pass::AlreadyDue, None) | (_, Some(_)) => return None,
                    (_, None) => tail.is_empty().then_some(None)?,
                };
                Some(Self::Passed { why, due })
            })
        };
        let done = [
            (" done: ", Pass::AlreadyDone),
            (" won't do: ", Pass::AlreadyWontdo),
        ];
        let done = done.into_iter().find_map(|(w, state)| {
            let text = after(w)?.to_owned();
            Some(Self::Done {
                state,
                text,
                archived,
            })
        });
        let tags = [
            (" due ", "due:", true, false),
            (" tagged ", "", true, false),
            (" is id:", "id:", true, false),
            (" already has ", "", true, true),
            (" untagged ", "", false, false),
            (" has no ", "", false, true),
        ];
        let tag = || {
            tags.into_iter().find_map(|(w, key, has, already)| {
                let tag = format!("{key}{}", after(w)?);
                Some(Self::Tag { tag, has, already })
            })
        };
        underway
            .or_else(passed)
            .or(done)
            .or_else(|| Self::priority(words))
            .or_else(tag)
    }

    /// The echo of a priority the words after a task say, if they do.
    fn priority(words: &Words<'_>) -> Option<Self> {
        let rest = words.text;
        let after = |w: &str| rest.strip_prefix(w);
        let letter = |p: &str| {
            let p = p.strip_prefix('(')?.strip_suffix(')')?;
            let &[p] = p.as_bytes() else { return None };
            Priority::new(p)
        };
        let priority = |to, already| Some(Self::Priority { to, already });
        let none = " has no priority";
        if rest == " deprioritized" || rest == none {
            priority(None, rest == none)
        } else if let Some(to) = after(" already has priority ") {
            priority(Some(letter(to)?), true)
        } else if let Some(to) = after(" prioritized ") {
            let to = letter(to)?;
            Some(Self::Prioritized { from: None, to })
        } else {
            let r = after(" re-prioritized from ")?;
            let (from, to) = r.split_once(" to ")?;
            let (from, to) = (Some(letter(from)?), letter(to)?);
            Some(Self::Prioritized { from, to })
        }
    }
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
    /// `N task(s) <word>`: tasks the key passed over, as [`Pass::short`]
    /// says why.
    Passed(Pass),
    /// `pasted N task(s)`, with a tail: ` (M tasks moved)`, ` (joined from
    /// K lines)`; `moved N task(s)`: lines a paste wrote, `moved` of them
    /// tasks it moved.
    Pasted { moved: usize },
    /// `yanked N task(s)`: lines on the clipboard.
    Yanked,
}

impl Count {
    /// `N task` or `N tasks` at the start of `text`, and what follows.
    fn lead(text: &str) -> Option<(usize, &str)> {
        let (n, rest) = text.split_once(' ')?;
        let n = n.parse().ok()?;
        let rest = rest.strip_prefix(if n == 1 { "task" } else { "tasks" })?;
        Some((n, rest))
    }

    /// Whether it counts the tasks a key acted on.
    pub(in crate::fuzzing) const fn of_tasks(&self) -> bool {
        !matches!(self, Self::Pasted { .. } | Self::Yanked)
    }

    /// The count the words of a clause say, if they are one.
    pub(super) fn of(words: &Words<'_>) -> Option<(usize, Self)> {
        let text = words.text;
        if let Some((n, rest)) = Self::lead(text) {
            let tasks = Self::tasks(rest.strip_prefix(' ')?);
            let tasks =
                tasks.unwrap_or_else(|| panic!("unknown clause: {text:?}"));
            return Some((n, tasks));
        }
        let alone = |w| match Self::lead(text.strip_prefix(w)?)? {
            (n, "") => Some(n),
            _ => None,
        };
        if let Some(n) = alone("yanked ") {
            return Some((n, Self::Yanked));
        }
        if let Some(n) = alone("moved ") {
            return Some((n, Self::Pasted { moved: n }));
        }
        let (n, tail) = Self::lead(text.strip_prefix("pasted ")?)?;
        Some((
            n,
            Self::Pasted {
                moved: Self::moved(tail)?,
            },
        ))
    }

    /// What a count of tasks says by the `word` after it, if a known one:
    /// a prompt's, the [`Command`] whose [`Command::did`] it is, or the
    /// [`Pass`] of [`PASSES`] whose [`Pass::short`] it is.
    fn tasks(word: &str) -> Option<Self> {
        // The commands that say what they did are those that pass tasks.
        let did = PASSES.iter().flat_map(|(_, commands)| *commands);
        let did = did.copied().find(|c| c.did() == Some(word));
        let pass = PASSES.iter().map(|&(p, _)| p).find(|p| p.short() == word);
        match word {
            "changed" | "unchanged" => Some(Self::Changed(word == "changed")),
            "moved" => Some(Self::Moved),
            _ => did.map(Self::Did).or_else(|| pass.map(Self::Passed)),
        }
    }

    /// How many tasks a paste moved, as the words `tail` after its count
    /// say: none, ` (M tasks moved)`, ` (joined from K lines)`.
    fn moved(tail: &str) -> Option<usize> {
        if tail.is_empty() {
            return Some(0);
        }
        let t = tail.strip_prefix(" (")?.strip_suffix(')')?;
        if let Some((m, " moved")) = Self::lead(t) {
            return Some(m);
        }
        let k = t.strip_prefix("joined from ")?.strip_suffix(" lines")?;
        k.parse::<usize>().ok().map(|_| 0)
    }
}

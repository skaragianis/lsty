//! What a message says: its clauses, each read once into what it says of the
//! tasks it names.

use std::iter;

use lsty_core::{
    config::Hidden,
    errs::Phrase,
    ops::{
        BLOCKED_BY, CHANGED_SINCE, CLOSES_CYCLE, DELETED, ON_CYCLE, Pass,
        REOPENED, REOPENED_AS, WAS_CLAIMED, WOULD_CYCLE,
    },
};

use crate::{
    history::Way,
    messages::{ARCHIVED_NO_ID, ARCHIVED_TASK, CLOSED_TASK, STICKY},
    press::Command::{Due, Start, Stop},
    sidebar::TOGGLES,
};

mod words;

use words::Words;
pub(super) use words::{Count, Echo, PASSES, left_by};

/// The task a message names.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Name {
    /// A row of the list, by its place: `3`.
    Row(usize),
    /// A task no row shows, by its line of the todo file: `line 3`.
    Line(usize),
    /// A task no row shows, by its line of the done file: `done:3`.
    Done(usize),
    /// A task by its `id:`: `id:a`.
    Id(String),
}

impl Name {
    /// The name `text` starts with, and what follows it; `task 3` is `3`.
    fn lead(text: &str) -> Option<(Self, &str)> {
        fn word(t: &str) -> (&str, &str) {
            t.split_at(t.find([' ', ',']).unwrap_or(t.len()))
        }
        let text = text.strip_prefix("task ").unwrap_or(text);
        let (head, rest) = word(text);
        let number = |n: &str| n.parse().ok();
        if head == "line" {
            let (n, rest) = word(rest.strip_prefix(' ')?);
            return Some((Self::Line(number(n)?), rest));
        }
        let name = if let Some(n) = head.strip_prefix("done:") {
            Self::Done(number(n)?)
        } else if let Some(id) = head.strip_prefix("id:") {
            Self::Id(id.to_owned())
        } else {
            Self::Row(number(head)?)
        };
        Some((name, rest))
    }

    /// Whether `text` is a name and nothing more.
    fn whole(text: &str) -> bool {
        Self::lead(text).is_some_and(|(_, rest)| rest.is_empty())
    }

    /// The name `text` is; a text that is no name fails.
    fn first(text: &str) -> Self {
        match Self::lead(text) {
            Some((name, "")) => name,
            _ => panic!("{text:?} names no task"),
        }
    }

    /// The tasks a list of names gives: `1, 3`.
    fn list(text: &str) -> Vec<Self> {
        text.split(", ").map(Self::first).collect()
    }

    /// The place of the row it names.
    pub(super) fn row(&self) -> Option<usize> {
        match self {
            Self::Row(row) => Some(*row),
            Self::Line(_) | Self::Done(_) | Self::Id(_) => None,
        }
    }

    /// The line it names, when it names one by its line.
    pub(super) fn line(&self) -> Option<(usize, usize)> {
        match self {
            Self::Line(n) => Some((0, n.saturating_sub(1))),
            Self::Done(n) => Some((1, n.saturating_sub(1))),
            Self::Row(_) | Self::Id(_) => None,
        }
    }
}

/// The words that tell where a task went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Via {
    /// `2 moved to 4`: from 2 to 4; `2 moved`: it stays on its row.
    To,
    /// `4 moved back from 2`: from 2 to 4; `2 moved back`: it stays.
    Back,
    /// `3 reopened as 1`: from 3 to 1.
    Reopened,
}

impl Via {
    /// The way an undo (`undo`) of the move says it: the other way.
    const fn turned(self, undo: bool) -> Self {
        match self {
            Self::To if undo => Self::Back,
            Self::Back if undo => Self::To,
            Self::To | Self::Back | Self::Reopened => self,
        }
    }
}

/// The place a task of a message went from and to, as it names them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Move {
    pub(super) from: Name,
    pub(super) to: Name,
    pub(super) via: Via,
}

impl Move {
    /// The move the words `rest` say of the task `name`, if they do.
    fn of(name: &Name, rest: &str) -> Option<Self> {
        let go = |from, to, via| Some(Self { from, to, via });
        let task = || name.clone();
        if let Some(to) = rest.strip_prefix(REOPENED_AS) {
            go(task(), Name::first(to), Via::Reopened)
        } else if let Some(to) = rest.strip_prefix(" moved to ") {
            go(task(), Name::first(to), Via::To)
        } else if let Some(from) = rest.strip_prefix(" moved back from ") {
            go(Name::first(from), task(), Via::Back)
        } else {
            let stays = [(" moved", Via::To), (" moved back", Via::Back)];
            let (_, via) = stays.into_iter().find(|(w, _)| *w == rest)?;
            go(task(), task(), via)
        }
    }

    /// Whether the move takes the task of the row `row` to another row, or
    /// a task of another row to it; a reopening is no such move.
    pub(super) fn shifts(&self, row: &Name) -> bool {
        self.via != Via::Reopened
            && self.from != self.to
            && [&self.from, &self.to].contains(&row)
    }

    /// The task its words name after them, if they do.
    pub(super) fn named(&self) -> Option<&Name> {
        let named = if self.via == Via::Back {
            &self.from
        } else {
            &self.to
        };
        (self.via == Via::Reopened || self.from != self.to).then_some(named)
    }
}

/// What a clause says of the task it names: changed, left as it was by the
/// key (already as asked, or a note or refusal of it), or left alone by a
/// paste (`changed since`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Said {
    Changed,
    Already,
    Left,
}

/// Which note of a claim a clause is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Note {
    /// `N is claimed by X`: the line after the write holds X's claim.
    Is,
    /// `N was claimed by X`: the line before held X's claim, the line after
    /// does not.
    Was,
}

/// How a clause links its task to the tasks it names.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Link {
    /// `stopped: waits for 1, 3`: it lost its claim, whose when it says
    /// (`(was claimed by X)`).
    Stopped(Option<String>),
    /// `now`, `already`, `no longer` or `does not` `wait(s) for 1, 3`:
    /// whether its line has the `dep:` after the key, and had it before.
    Waits { waits: bool, had: bool },
}

impl Link {
    /// The tasks and the link the words `rest` that follow a task say.
    fn of(rest: &str) -> Option<(Vec<Name>, Self)> {
        if let Some(rest) = rest.strip_prefix(" stopped: waits for ") {
            let (rest, holder) = match rest.split_once(WAS_CLAIMED) {
                Some((rest, by)) => {
                    let by = by.strip_suffix(')');
                    (rest, Some(by.unwrap_or_else(|| panic!("{rest:?} (was"))))
                }
                None => (rest, None),
            };
            let holder = holder.map(str::to_owned);
            return Some((Name::list(rest), Self::Stopped(holder)));
        }
        let words = [
            (" now waits for ", true, false),
            (" already waits for ", true, true),
            (" no longer waits for ", false, true),
            (" does not wait for ", false, false),
        ];
        let (rest, waits, had) =
            words.iter().find_map(|(w, waits, had)| {
                Some((rest.strip_prefix(w)?, *waits, *had))
            })?;
        Some((Name::list(rest), Self::Waits { waits, had }))
    }
}

/// What a message says of a task on N lines: ` is on N lines`, then of a
/// refusal the other lines of the id or what hides them, and the step that
/// gives one a new id.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Twins {
    pub(super) lines: usize,
    pub(super) left: Left,
    /// The twin the `:id` step names, when the hint has one.
    pub(super) step: Option<Name>,
}

/// What a refusal of a twin says of the other lines of the id.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Left {
    /// `, also on 2, 3`.
    Named(Vec<Name>),
    /// Nothing: the line count of the first file that has more than one,
    /// and the step; or ` of todo.txt` (the file 0, or 1 for done.txt),
    /// which only tells.
    Bare(Option<usize>),
    /// `, none shown`: the switch that shows them, or none for `gc`.
    Hidden(Option<Hidden>),
    /// `, also on line 2, none shown`: the lines no row shows, and the
    /// switch that shows them, or none for `gc`.
    Unshown(Vec<Name>, Option<Hidden>),
}

impl Twins {
    /// The clause the words `rest` that follow a task make, if they say it
    /// is on N lines.
    fn of(rest: &str) -> Option<Self> {
        let (n, tail) = rest.strip_prefix(" is on ")?.split_once(" lines")?;
        let lines = n.parse().ok()?;
        let (twins, hint) = tail.split_once(" — ").unwrap_or((tail, ""));
        let says = |name: &str| {
            hint == format!("the {name} switch in [5] Filters shows them")
        };
        let switch = TOGGLES.iter().find(|(_, name)| says(name));
        let hidden = (hint == "gc shows them")
            .then_some(None)
            .or_else(|| switch.map(|(what, _)| Some(*what)));
        let step = hint.strip_prefix(":id ");
        let step = step.and_then(|s| s.strip_suffix(" gives one a new id"));
        let unshown = twins.strip_suffix(", none shown");
        let unshown = unshown.and_then(|t| t.strip_prefix(", also on "));
        let left = match twins {
            ", none shown" => hidden.map(Left::Hidden),
            _ if unshown.is_some() => unshown
                .zip(hidden)
                .map(|(names, h)| Left::Unshown(Name::list(names), h)),
            // any other hint is the `:id` step, or none
            _ if !hint.is_empty() && step.is_none() => None,
            "" => Some(Left::Bare(None)),
            " of todo.txt" => Some(Left::Bare(Some(0))),
            " of done.txt" => Some(Left::Bare(Some(1))),
            _ => twins
                .strip_prefix(", also on ")
                .map(|names| Left::Named(Name::list(names))),
        };
        let left =
            left.unwrap_or_else(|| panic!("unknown twin refusal: {rest:?}"));
        let step = step.map(Name::first);
        Some(Self { lines, left, step })
    }
}

/// Whose claim a reopened task says it is back to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Back {
    To(String),
    YoursAgain,
}

/// Which names of a clause `Message::named` takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Of {
    /// `N deleted`.
    Deleted,
    /// `N done: text` of a task archived.
    Archived,
    /// `archived to done.txt as N`.
    ArchivedTo,
    /// `unblocked N`.
    Dependents,
    /// `relinked N`, a note a redo says again.
    Relinked,
}

/// What a clause is, past the task it starts with.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    /// A note of a claim: `1 is claimed by agent2`.
    Claim {
        how: Note,
        holder: String,
    },
    /// `now yours`, which follows a note that the claim ended.
    Yours,
    /// Whose claim a reopened task is back to.
    Back(Back),
    /// A task waits for the tasks named, or does not.
    Waits(Vec<Name>, Link),
    /// A task whose id another line holds: a key refused for it, or a
    /// warning.
    Twins(Twins),
    Moved(Move),
    /// `1 → 2 → 1 would be a dependency cycle`: the tasks of the path, the
    /// first again at the end.
    Cycle(Vec<Name>),
    /// `2 → 1 → 2 is now a dependency cycle`: a loop the key brought in,
    /// the tasks of its path.
    Loop(Vec<Name>),
    /// `1: dep:b would close a cycle; not restored`: a dependent a paste did
    /// not put back, by the id it waited for.
    Closes(String),
    /// `is blocked by` and the words after it: `1 (A), 3 (C)` and what
    /// follows them.
    Blocked(String),
    /// `4 reopened`.
    Reopened,
    /// `4 deleted`.
    Deleted,
    /// `4 changed since`: a paste left the task another writer changed.
    Left,
    /// What the line of the task holds after the key.
    Echo(Echo),
    /// The tasks a clause lists after the one it starts with.
    Names(Of, Vec<Name>),
    /// `4 added: text`, with an id or without.
    Added,
    /// `finished an interrupted move of id:b`, `of 2`, `of done:1`: the
    /// task.
    Finished(Name),
    /// A count, in place of a task (`2 tasks moved`) or of what a paste
    /// or a yank wrote.
    Count(usize, Count),
    /// `X is done — x reopens it`, `is archived` and `is archived and has
    /// no id`: the refusal of a key on the one closed task named `X`: its
    /// row, or its words when archived.
    Closed(String),
    /// Words that say nothing of the lines: see [`Words::told`] and
    /// [`Words::told_of`].
    Told,
    /// `sort takes no selected tasks`: a command refused a selection, which
    /// is still on.
    Unselectable,
    /// `2 would be empty`: the key left the task as it was, as the change
    /// would leave it with no words; a task the key acted on, or one that
    /// waits for it, whose `dep:` a delete would take.
    Emptied,
    /// A dependent a paste did not put back (`dep:b not restored`, `a
    /// dependent of b is gone`), by the id it waited for:
    /// [`Words::unrestored`].
    Unrestored(String),
    /// What follows a task and no clause above says: an edit, the task's
    /// line as written, which the checks find on the row it names.
    Edited(String),
}

impl Kind {
    /// A clause that starts with a word.
    fn unnamed(words: &Words<'_>) -> Option<Self> {
        let nameless =
            words.unrestored().map(|id| Self::Unrestored(id.into()));
        let nameless = nameless
            .or_else(|| words.told().then_some(Self::Told))
            .or_else(|| words.unselectable().then_some(Self::Unselectable));
        if nameless.is_some() {
            return nameless;
        }
        let text = words.text;
        let after = |w: &str| text.strip_prefix(w);
        let dependents =
            [("unblocked ", Of::Dependents), ("relinked ", Of::Relinked)];
        let dependents = dependents
            .into_iter()
            .find_map(|(w, of)| Some((after(w)?, of)));
        if let Some((list, of)) = dependents {
            Some(Self::Names(of, Name::list(list)))
        } else if let Some(n) = after("finished an interrupted move of ") {
            Some(Self::Finished(Name::first(n)))
        } else if let Some(tail) = after("archived to done.txt") {
            let to =
                tail.strip_prefix(" as ").map_or_else(Vec::new, Name::list);
            assert!(!to.is_empty() || tail.is_empty(), "archived to {tail:?}");
            Some(Self::Names(Of::ArchivedTo, to))
        } else {
            Self::back(words)
        }
    }

    /// The owner a reopened task is said to be back with.
    fn back(words: &Words<'_>) -> Option<Self> {
        let text = words.text;
        match text {
            "now yours" => Some(Self::Yours),
            "yours again" => Some(Self::Back(Back::YoursAgain)),
            _ => text
                .strip_prefix("back to ")
                .map(|owner| Self::Back(Back::To(owner.into()))),
        }
    }

    /// The note of a claim the words `rest` that follow a task say.
    fn claim(rest: &str) -> Option<Self> {
        let notes = [
            (Phrase::Is.words(), Note::Is),
            (Phrase::Was.words(), Note::Was),
        ];
        notes.into_iter().find_map(|(w, how)| {
            let holder = rest.strip_prefix(w)?.to_owned();
            Some(Self::Claim { how, holder })
        })
    }

    /// A clause that starts with the task `name`, then `rest`; `archived`
    /// says the clause after it tells where the task was archived to.
    fn named(name: &Name, rest: &str, archived: bool) -> Option<Self> {
        let said = Self::claim(rest)
            .or_else(|| Link::of(rest).map(|(n, link)| Self::Waits(n, link)))
            .or_else(|| {
                let by = rest.strip_prefix(BLOCKED_BY)?;
                Some(Self::Blocked(by.to_owned()))
            })
            .or_else(|| Twins::of(rest).map(Self::Twins))
            .or_else(|| Self::cycle(name, rest))
            .or_else(|| Move::of(name, rest).map(Self::Moved));
        if said.is_some() {
            return said;
        }
        let added = matches!(rest.split(' ').nth(1), Some("added" | "added:"));
        let words = Words::new(rest);
        match rest {
            REOPENED => Some(Self::Reopened),
            DELETED => Some(Self::Deleted),
            CHANGED_SINCE => Some(Self::Left),
            _ if added => Some(Self::Added),
            _ if words.told_of() => Some(Self::Told),
            _ if words.emptied() => Some(Self::Emptied),
            _ => Echo::of(&words, archived).map(Self::Echo),
        }
    }

    /// What the clause says of the task it names: words that only tell and
    /// echoes of a line already so leave it as it was.
    pub(super) const fn said(&self) -> Said {
        match self {
            Self::Left => Said::Left,
            Self::Told
            | Self::Unselectable
            | Self::Emptied
            | Self::Twins(_)
            | Self::Cycle(_)
            | Self::Closes(_)
            | Self::Blocked(_)
            | Self::Echo(
                Echo::Passed { .. } | Echo::Tag { already: true, .. },
            ) => Said::Already,
            Self::Waits(_, Link::Waits { waits, had }) if *waits == *had => {
                Said::Already
            }
            Self::Claim { .. }
            | Self::Yours
            | Self::Back(_)
            | Self::Waits(..)
            | Self::Moved(_)
            | Self::Reopened
            | Self::Deleted
            | Self::Echo(_)
            | Self::Names(..)
            | Self::Added
            | Self::Finished(_)
            | Self::Count(..)
            | Self::Closed(_)
            | Self::Unrestored(_)
            | Self::Loop(_)
            | Self::Edited(_) => Said::Changed,
        }
    }

    /// Whether the clause may be a note on a task its step names already,
    /// which a redo says again and an undo drops (`repeats` and `moved` in
    /// actions.rs, `undone` in history.rs; a claim only as `leads` says): a
    /// claim, a stop, a relink, a move finished, where a task was archived
    /// to, whose claim a reopened task is back to.
    pub(super) const fn redone_only(&self) -> bool {
        matches!(
            self,
            Self::Claim { .. }
                | Self::Yours
                | Self::Back(_)
                | Self::Finished(_)
                | Self::Names(Of::ArchivedTo | Of::Relinked, _)
                | Self::Waits(_, Link::Stopped(_))
        )
    }

    /// Whether the clause is a paste's word on a dependent it did not put
    /// back, which a step does not keep (`heard` in actions.rs keeps the
    /// notes `repeats` names): neither an undo nor a redo says it again.
    pub(super) const fn dropped(&self) -> bool {
        matches!(self, Self::Left | Self::Unrestored(_) | Self::Closes(_))
    }

    /// What the clause says past the tasks it names, as an undo (`undo`)
    /// or a redo of its key says it again: each part as the key said it,
    /// but on an undo a move the other way (`moved to` and `moved back
    /// from`), and a task done with no word of where it was archived to,
    /// which only the note after says.
    pub(super) fn key(&self, undo: bool) -> Self {
        let mut key = self.clone();
        if let Self::Names(_, names)
        | Self::Waits(names, _)
        | Self::Loop(names) = &mut key
        {
            names.clear();
        } else if let Self::Moved(m) = &mut key {
            (m.from, m.to) = (Name::Row(0), Name::Row(0));
            m.via = m.via.turned(undo);
        } else if let Self::Echo(Echo::Done { archived, .. }) = &mut key {
            *archived = false;
        }
        key
    }

    /// The state the clause says the key left its task in, as the reason
    /// a key passes over a task already so: what a count of the command
    /// that leaves it there says of each task ([`left_by`]).
    pub(super) fn left(&self) -> Option<Pass> {
        if let Self::Echo(Echo::Underway(on)) = self {
            left_by(if *on { Start } else { Stop })
        } else if let Self::Echo(Echo::Done { state, .. }) = self {
            Some(*state)
        } else if let Self::Echo(Echo::Tag {
            key,
            has: true,
            already: false,
            ..
        }) = self
            && key == "due"
        {
            left_by(Due)
        } else {
            None
        }
    }

    /// The tasks the clause links its task to, stops or says it unblocked
    /// or relinked.
    pub(super) fn linked(&self) -> &[Name] {
        if let Self::Names(Of::Dependents | Of::Relinked, names)
        | Self::Waits(names, _) = self
        {
            return names;
        }
        &[]
    }

    /// The path of a refusal that a `dep:` would close a cycle, or of a
    /// loop the key brought in.
    fn cycle(name: &Name, rest: &str) -> Option<Self> {
        let (rest, kind): (_, fn(_) -> _) =
            match rest.strip_suffix(WOULD_CYCLE) {
                Some(rest) => (rest, Self::Cycle),
                None => (rest.strip_suffix(ON_CYCLE)?, Self::Loop),
            };
        let path = rest.strip_prefix(" → ")?.split(" → ").map(Name::first);
        Some(kind(iter::once(name.clone()).chain(path).collect()))
    }

    /// Whether the clause names its task by the row it had before the key.
    pub(super) fn turned(&self) -> bool {
        matches!(
            self,
            Self::Deleted | Self::Echo(Echo::Done { archived: true, .. })
        ) || matches!(self, Self::Moved(m) if m.via != Via::Back)
    }
}

/// A clause of a message, read once.
#[derive(Debug)]
pub(super) struct Clause {
    /// The task it starts with: not a count, `N tasks`.
    pub(super) name: Option<Name>,
    pub(super) kind: Kind,
    /// Of a `changed since`, the id the clause after it says a dependent of
    /// was not restored (`X changed since; dep:ID not restored`).
    pub(super) of: Option<String>,
}

impl Clause {
    /// The task and the id of `N: dep:ID would close a cycle; not restored`.
    fn closes(text: &str) -> Option<(Name, &str)> {
        let (front, id) =
            text.strip_suffix(CLOSES_CYCLE)?.split_once(": dep:")?;
        let (name, rest) = Name::lead(front)?;
        (rest.is_empty() && !id.contains(' ')).then_some((name, id))
    }

    /// The clause `text`, which `archived` says an archive clause follows.
    fn of(text: &str, archived: bool) -> Self {
        let mut clause = Self {
            name: None,
            kind: Kind::Told,
            of: None,
        };
        let closed = [CLOSED_TASK, ARCHIVED_TASK, ARCHIVED_NO_ID];
        let closed = closed.iter().find_map(|w| text.strip_suffix(w));
        if let Some(name) = closed {
            clause.kind = Kind::Closed(name.to_owned());
            return clause;
        }
        if let Some((name, id)) = Self::closes(text) {
            clause.name = Some(name);
            clause.kind = Kind::Closes(id.to_owned());
            return clause;
        }
        let words = Words::new(text);
        if let Some((n, count)) = Count::of(&words) {
            clause.kind = Kind::Count(n, count);
            return clause;
        }
        let Some((name, rest)) = Name::lead(text) else {
            clause.kind = Kind::unnamed(&words)
                .unwrap_or_else(|| panic!("unknown clause: {text:?}"));
            return clause;
        };
        clause.kind =
            Kind::named(&name, rest, archived).unwrap_or_else(|| {
                Kind::Edited(rest.strip_prefix(' ').unwrap_or(rest).to_owned())
            });
        clause.name = Some(name);
        clause
    }
}

/// Where the clause `rest` starts with ends: at its `;`, past the `;` of a
/// dependent a cycle kept, or at the end when a hint (` — `) comes first:
/// its own `;` do not split it.
fn clause_end(rest: &str) -> usize {
    let Some(semi) = rest.find(';') else {
        return rest.len();
    };
    if rest.find(" — ").is_some_and(|dash| dash < semi) {
        return rest.len();
    }
    let from = semi.saturating_sub(CLOSES_CYCLE.find(';').unwrap_or(0));
    let kept = rest
        .get(from..)
        .is_some_and(|t| t.starts_with(CLOSES_CYCLE));
    if kept {
        from + CLOSES_CYCLE.len()
    } else {
        semi
    }
}

/// A message, read once: its clauses before its sticky note.
#[derive(Debug)]
pub(super) struct Message {
    /// It is an undo's or a redo's: the clauses are those of the key it
    /// undid or redid.
    pub(super) undone: bool,
    pub(super) clauses: Vec<Clause>,
}

impl Message {
    pub(super) fn of(text: &str) -> Self {
        let head = |w: Way| text.strip_prefix(w.past())?.strip_prefix(": ");
        let undone = head(Way::Undo).or_else(|| head(Way::Redo));
        let body = undone.unwrap_or(text);
        let said = body.split(STICKY).next().unwrap_or(body);
        // The clause after one tells whether it names a task archived, and
        // the id of a dependent a `changed since` did not restore.
        let (mut archived, mut unrestored) = (false, None);
        let mut texts = Vec::new();
        let mut rest = said;
        while !rest.is_empty() {
            let end = clause_end(rest);
            texts.push(rest[..end].trim_start());
            rest = rest.get(end + 1..).unwrap_or("");
        }
        let mut clauses: Vec<_> = texts
            .into_iter()
            .rev()
            .filter(|t| !t.is_empty())
            .map(|t| {
                let mut clause = Clause::of(t, archived);
                if clause.kind == Kind::Left {
                    clause.of = unrestored.take();
                }
                archived =
                    matches!(clause.kind, Kind::Names(Of::ArchivedTo, _));
                unrestored = if let Kind::Unrestored(id) = &clause.kind {
                    Some(id.clone())
                } else {
                    None
                };
                clause
            })
            .collect();
        clauses.reverse();
        Self {
            undone: undone.is_some(),
            clauses,
        }
    }

    /// The places each task of the message says it moved from and to.
    pub(super) fn moves(&self) -> impl Iterator<Item = &Move> {
        let kinds = self.clauses.iter().map(|c| &c.kind);
        kinds.filter_map(|k| {
            if let Kind::Moved(m) = k {
                Some(m)
            } else {
                None
            }
        })
    }

    /// The ids of the interrupted moves the message says it finished, once
    /// each is named by its id (`Side::name_finished`).
    pub(super) fn finished(&self) -> impl Iterator<Item = &str> {
        let kinds = self.clauses.iter().map(|c| &c.kind);
        kinds.filter_map(|k| {
            if let Kind::Finished(Name::Id(id)) = k {
                Some(id.as_str())
            } else {
                None
            }
        })
    }

    /// The names of the tasks the clauses of a kind give.
    pub(super) fn named(&self, of: Of) -> impl Iterator<Item = &Name> {
        self.clauses.iter().flat_map(move |c| match (&c.kind, of) {
            (Kind::Names(o, names), _) if *o == of => names.as_slice(),
            (Kind::Deleted, Of::Deleted) => c.name.as_slice(),
            (Kind::Echo(Echo::Done { archived: true, .. }), Of::Archived) => {
                c.name.as_slice()
            }
            _ => &[],
        })
    }
}

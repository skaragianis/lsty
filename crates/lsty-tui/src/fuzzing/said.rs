//! What a message says: its clauses, each read once into what it says of the
//! tasks it names.

use lsty_core::config::Hidden;

use crate::{
    messages::{PINNED, STICKY},
    sidebar::TOGGLES,
};

mod words;

use words::Words;
pub(super) use words::{Count, Echo, PASSES};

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

    /// The name `text` starts with; a text that names no task fails.
    fn first(text: &str) -> Self {
        Self::lead(text)
            .unwrap_or_else(|| panic!("{text:?} names no task"))
            .0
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
    /// `2 moved to 4`: from 2 to 4.
    To,
    /// `4 moved back from 2`: from 2 to 4.
    Back,
    /// `2 moved` and `2 moved back`: it stays on its row.
    Stayed,
    /// `3 reopened as 1`: from 3 to 1, out of the done file, open.
    Reopened,
    /// `3 is back as 1, still done`: from 3 to 1, out of the done file as
    /// it stood there: its own text reads as done.
    StillDone,
}

impl Via {
    /// Whether the task left the done file.
    pub(super) fn reopens(self) -> bool {
        matches!(self, Self::Reopened | Self::StillDone)
    }
}

/// The place a task of a message went from and to, as it names them.
#[derive(Debug)]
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
        let reopened = [" reopened as ", " is back as "];
        if let Some(to) = reopened.iter().find_map(|w| rest.strip_prefix(w)) {
            let still = to.ends_with(", still done");
            let via = if still { Via::StillDone } else { Via::Reopened };
            go(task(), Name::first(to), via)
        } else if let Some(to) = rest.strip_prefix(" moved to ") {
            go(task(), Name::first(to), Via::To)
        } else if let Some(from) = rest.strip_prefix(" moved back from ") {
            go(Name::first(from), task(), Via::Back)
        } else if matches!(rest, " moved" | " moved back") {
            go(task(), task(), Via::Stayed)
        } else {
            None
        }
    }

    /// Whether the move takes the task of the row `row` to another row, or
    /// a task of another row to it; a reopening is no such move.
    pub(super) fn shifts(&self, row: &Name) -> bool {
        !self.via.reopens()
            && self.from != self.to
            && [&self.from, &self.to].contains(&row)
    }

    /// Whether the move takes a task to the row `row`.
    pub(super) fn lands(&self, row: &Name) -> bool {
        !self.via.reopens() && self.to == *row
    }

    /// The task its words name after them, if they do.
    pub(super) fn named(&self) -> Option<&Name> {
        match self.via {
            Via::To | Via::Reopened | Via::StillDone => Some(&self.to),
            Via::Back => Some(&self.from),
            Via::Stayed => None,
        }
    }
}

/// What a clause says of the task it names: changed, already as asked, or
/// left alone by a paste (`changed since`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Said {
    Changed,
    Already,
    Left,
}

impl Said {
    /// Whether the clause says the key left its task's line as it was.
    pub(super) const fn leaves(self) -> bool {
        matches!(self, Self::Already | Self::Left)
    }
}

/// Which note of a claim a clause is.
#[derive(Clone, Copy, Debug)]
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

/// How a clause links its task to the tasks it names: it stopped waiting
/// for them (and lost its claim), now waits for them, or no longer does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Link {
    Stopped,
    Now,
    No,
}

/// A clause that says a task waits for others or not: the tasks it names,
/// how, and, for a stop, whose claim it ended when it says
/// (`(was claimed by X)`).
#[derive(Debug)]
pub(super) struct Waits {
    pub(super) names: Vec<Name>,
    pub(super) link: Link,
    pub(super) holder: Option<String>,
}

impl Waits {
    /// The clause the words `rest` that follow a task make, if they say it.
    fn of(rest: &str) -> Option<Self> {
        let words = [
            (" stopped: waits for ", Link::Stopped),
            (" now waits for ", Link::Now),
            (" no longer waits for ", Link::No),
        ];
        let (rest, link) = words
            .iter()
            .find_map(|(w, link)| Some((rest.strip_prefix(w)?, *link)))?;
        let (waits, by) = match rest.split_once(" (was claimed by ") {
            Some((waits, by)) => (waits, by.strip_suffix(')')),
            None => (rest, None),
        };
        Some(Self {
            names: Name::list(waits),
            link,
            holder: by.map(str::to_owned),
        })
    }
}

/// What a message says of a task on N lines: ` is on N lines`, then of a
/// refusal the other lines of the id or what hides them, and the step that
/// gives one a new id.
#[derive(Debug)]
pub(super) struct Twins {
    pub(super) lines: usize,
    pub(super) left: Left,
    /// The twin the `:id` step names, when the hint has one.
    pub(super) step: Option<Name>,
}

/// What a refusal of a twin says of the other lines of the id.
#[derive(Debug)]
pub(super) enum Left {
    /// `, also on 2, 3`.
    Named(Vec<Name>),
    /// Nothing: the line count and the step, or ` of todo.txt`, which only
    /// tells.
    Bare,
    /// `, none shown`: the switch that shows them, or none for `gc`.
    Hidden(Option<Hidden>),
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
        let left = match twins {
            "" | " of todo.txt" | " of done.txt" => Some(Left::Bare),
            ", none shown" => hidden.map(Left::Hidden),
            _ => twins
                .strip_prefix(", also on ")
                .map(|names| Left::Named(Name::list(names))),
        };
        let left =
            left.unwrap_or_else(|| panic!("unknown twin refusal: {rest:?}"));
        Some(Self {
            lines,
            left,
            step: hint.strip_prefix(":id ").map(Name::first),
        })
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
    /// `unblocked N` and `relinked N`.
    Dependents,
}

/// What a clause is, past the task it starts with.
#[derive(Debug)]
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
    /// A task waits for others, or does not.
    Waits(Waits),
    /// A task whose id another line holds: a key refused for it, or a
    /// warning.
    Twins(Twins),
    Moved(Move),
    /// `4 reopened`.
    Reopened,
    /// `4 deleted`.
    Deleted,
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
    /// `X is done — x reopens it`, and `is archived`: the refusal of a key
    /// on the one closed task whose words are `X`.
    Closed(String),
    /// Words that say nothing of the lines: see [`Words::told`] and
    /// [`Words::told_of`].
    Told,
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
        if let Some(id) = words.unrestored() {
            return Some(Self::Unrestored(id.to_owned()));
        }
        if words.told() {
            return Some(Self::Told);
        }
        let text = words.text;
        let after = |w: &str| text.strip_prefix(w);
        let dependents =
            ["unblocked ", "relinked "].into_iter().find_map(after);
        if let Some(list) = dependents {
            Some(Self::Names(Of::Dependents, Name::list(list)))
        } else if let Some(n) = after("finished an interrupted move of ") {
            Some(Self::Finished(Name::first(n)))
        } else if let Some(to) = after("archived to ") {
            let to = to.split_once(" as ");
            let to = to.map_or_else(Vec::new, |(_, to)| Name::list(to));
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
            (" is claimed by ", Note::Is),
            (" was claimed by ", Note::Was),
            (" taken over from ", Note::TakenOver),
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
            .or_else(|| Waits::of(rest).map(Self::Waits))
            .or_else(|| Twins::of(rest).map(Self::Twins))
            .or_else(|| Move::of(name, rest).map(Self::Moved));
        if said.is_some() {
            return said;
        }
        let added = matches!(rest.split(' ').nth(1), Some("added" | "added:"));
        let words = Words::new(rest);
        match rest {
            " reopened" => Some(Self::Reopened),
            " deleted" => Some(Self::Deleted),
            _ if added => Some(Self::Added),
            _ if words.told_of() => Some(Self::Told),
            _ => Echo::of(&words, archived).map(Self::Echo),
        }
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
    pub(super) said: Said,
    /// The task it starts with: not a count, `N tasks`.
    pub(super) name: Option<Name>,
    pub(super) kind: Kind,
    /// Of a `changed since`, the id the clause after it says a dependent of
    /// was not restored (`X changed since; dep:ID not restored`).
    pub(super) of: Option<String>,
}

impl Clause {
    /// The clause `text`, which `archived` says an archive clause follows.
    fn of(text: &str, archived: bool) -> Self {
        let mut clause = Self {
            said: Said::Changed,
            name: None,
            kind: Kind::Told,
            of: None,
        };
        let closed = [
            " is done — x reopens it",
            " is archived — x reopens it",
            " is archived and has no id — x reopens it first",
        ];
        let closed = closed.iter().find_map(|w| text.strip_suffix(w));
        if let Some(name) = closed {
            clause.kind = Kind::Closed(name.to_owned());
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
        let said =
            [(" already ", Said::Already), (" changed since", Said::Left)];
        let said = said.iter().find(|(w, _)| rest.contains(w));
        clause.said = said.map_or(Said::Changed, |s| s.1);
        clause.kind = Kind::named(&name, rest, archived)
            .or_else(|| (clause.said == Said::Left).then_some(Kind::Told))
            .unwrap_or_else(|| {
                Kind::Edited(rest.strip_prefix(' ').unwrap_or(rest).to_owned())
            });
        clause.name = Some(name);
        clause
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
        let heads = ["undid: ", "redid: "].map(|head| text.strip_prefix(head));
        let undone = heads.iter().flatten().next();
        let body = undone.copied().unwrap_or(text);
        let said = body.split(STICKY).next().unwrap_or(body);
        let said = said.split(PINNED).next().unwrap_or(said);
        // The clause after one tells whether it names a task archived, and
        // the id of a dependent a `changed since` did not restore.
        let (mut archived, mut unrestored) = (false, None);
        let texts = said.split(';').map(str::trim_start).rev();
        let mut clauses: Vec<_> = texts
            .filter(|t| !t.is_empty())
            .map(|t| {
                let mut clause = Clause::of(t, archived);
                if clause.said == Said::Left {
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

    /// The tasks and what each says of the others it waits for.
    pub(super) fn waits(&self) -> impl Iterator<Item = (&Name, &Waits)> {
        self.clauses.iter().filter_map(|c| {
            let (Some(task), Kind::Waits(w)) = (&c.name, &c.kind) else {
                return None;
            };
            Some((task, w))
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

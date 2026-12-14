//! What a message says: its clauses, each read once into what it says of the
//! tasks it names.

use std::mem::replace;

use lsty_core::{
    config::Hidden,
    errs::{
        self, Added, After, Back as Whose, Clause as C, Fixed, Hint, Of as O,
        Phrase, Role, Screen, Shown, Source, Verb, Waits, Words, lossy,
    },
    ops::Pass,
    todotxt::Line,
};

use crate::press::Command::{Due, Start, Stop};

#[cfg(test)]
pub(super) mod typed;
mod words;

pub(super) use words::{Count, Echo, PASSES, Tagged, left_by};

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
    /// The task the list shows for `name`, once the message is placed.
    fn of(name: &errs::Name) -> Self {
        let shown = name.shown.as_ref();
        Self::shown(shown.unwrap_or_else(|| panic!("{name:?} is not shown")))
    }

    /// The task `shown` names: one of a row or a line.
    fn shown(shown: &Shown) -> Self {
        match shown {
            Shown::Row(row) => Self::Row(*row),
            Shown::Line(nr) => Self::Line(nr.index() + 1),
            Shown::Done(nr) => Self::Done(nr.index() + 1),
            Shown::Id(id) => Self::Id(id.clone()),
            Shown::Words(_) | Shown::Typed(_) => {
                panic!("{shown:?} names no task")
            }
        }
    }

    /// The first task `names` name.
    fn first(names: &[errs::Name]) -> Option<Self> {
        names.first().map(Self::of)
    }

    /// The tasks `names` name.
    fn list(names: &[errs::Name]) -> Vec<Self> {
        names.iter().map(Self::of).collect()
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
    /// What `how` says of the `dep:` before and after the key.
    const fn of(how: Waits) -> Self {
        let (waits, had) = match how {
            Waits::Now => (true, false),
            Waits::Already => (true, true),
            Waits::NoLonger => (false, true),
            Waits::DoesNot => (false, false),
        };
        Self::Waits { waits, had }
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
    /// A twin on `lines` lines, the others left in the file `file`.
    fn left_in(lines: usize, file: &errs::File) -> Self {
        Self {
            lines,
            left: Left::Bare(Some(file.source.pick(0, 1))),
            step: None,
        }
    }

    /// A twin on `lines` lines, `also` on the other lines named.
    fn of(lines: usize, also: &[errs::Name]) -> Self {
        let left = if also.is_empty() {
            Left::Bare(None)
        } else {
            Left::Named(Name::list(also))
        };
        Self {
            lines,
            left,
            step: None,
        }
    }

    /// Reads the screen words `after` it: the `:id` step, or what hides
    /// the other lines when it names none.
    fn then(&mut self, after: &Screen) {
        let left = replace(&mut self.left, Left::Bare(None));
        self.left = match (after, left, &self.step) {
            (
                Screen::NewId(at),
                left @ (Left::Named(_) | Left::Bare(None)),
                None,
            ) => {
                self.step = Some(Name::shown(at));
                left
            }
            (Screen::Hidden(switch), Left::Bare(None), None) => {
                Left::Hidden(*switch)
            }
            (Screen::Hidden(switch), Left::Named(names), None) => {
                Left::Unshown(names, *switch)
            }
            (_, left, _) => {
                panic!(
                    "unknown twin refusal: {left:?} {self:?}, then {after:?}"
                )
            }
        };
    }
}

/// What a blocked task says: each open prerequisite, by its name and its
/// text; whether it is on a cycle; and the hint after.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Blocked {
    pub(super) by: Vec<(Name, String)>,
    pub(super) cycle: bool,
    /// The hint after it, once read.
    pub(super) then: Option<Then>,
}

/// The hint after a blocked task.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Then {
    /// Finish what it waits for first, or (`Some`) repeat the do with
    /// `--ignore-blocked` on the tasks named.
    Finish(Option<Vec<Name>>),
    /// On a cycle: repeat the do with `--ignore-blocked` on the tasks
    /// named.
    Do(Vec<Name>),
    /// Take the `dep:` of the task off each of the others first.
    Undep(Name, Vec<Name>),
    /// Write it without `started:`.
    Unstarted,
}

impl Blocked {
    /// The blocked task of the blockers `by`, on a cycle when `cycle`.
    fn of(by: &[errs::Blocker], cycle: bool) -> Self {
        let by = by
            .iter()
            .map(|errs::Blocker(n, text)| (Name::of(n), lossy(text)));
        Self {
            by: by.collect(),
            cycle,
            then: None,
        }
    }
}

impl Then {
    /// The hint `tail` after a blocked task; a name a message leaves out
    /// where tasks are `selected` is none of those it names.
    fn of(tail: &Hint, selected: bool) -> Self {
        let called = |names: &[errs::Name]| {
            let named = names.iter().filter(|n| !n.left_out(selected));
            named.map(Name::of).collect()
        };
        let ignore = |or: &Hint| {
            let Hint::Run(Verb::Do, names, After::IgnoreBlocked) = or else {
                return None;
            };
            Some(called(names))
        };
        let then = match tail {
            Hint::Blocked(None) => Some(Self::Finish(None)),
            Hint::Blocked(Some(or)) => {
                ignore(or).map(|n| Self::Finish(Some(n)))
            }
            Hint::Run(..) => ignore(tail).map(Self::Do),
            Hint::Undep(task, on) => {
                Some(Self::Undep(Name::of(task), Name::list(on)))
            }
            Hint::Words(Words::Unstarted) => Some(Self::Unstarted),
            Hint::OwnBlocked(_)
            | Hint::StartFirst(_)
            | Hint::NewId(..)
            | Hint::RenewId(..)
            | Hint::ById(_)
            | Hint::PriorityFirst(_)
            | Hint::Usage(_)
            | Hint::Words(_)
            | Hint::KeptIn(_)
            | Hint::NowOn(..) => None,
        };
        then.unwrap_or_else(|| panic!("blocked, then {tail:?}"))
    }
}

/// Whose claim a reopened task is back to.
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
    /// `is blocked by` and what follows.
    Blocked(Blocked),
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
    /// `2, 3 now wait for id:k`: the dependents whose `dep:` followed a
    /// renewed task to its new id.
    Followed(Vec<Name>, String),
    /// `4 added: text`, with an id or without.
    Added,
    /// `finished an interrupted move of id:b`, `of 2`, `of done:1`: the
    /// task.
    Finished(Name),
    /// A count, in place of a task (`2 tasks moved`) or of what a paste
    /// or a yank wrote.
    Count(usize, Count),
    /// `X is done — x reopens it`, and `is archived`: the refusal of a key
    /// on the one closed task named `X`: its row, or its words when
    /// archived.
    Closed(Shown),
    /// Words that say nothing of the lines.
    Told,
    /// `no task id:b`: what was typed, which finds no task.
    NoTask(String),
    /// Why a key that changed a recurring task made no next occurrence of
    /// it (`1 has rec:; the series ended`, `has a bad rec: value`), or that
    /// a reopen left the one it made (`its next occurrence stays`): what
    /// the task's line holds after the key ([`Fixed::SeriesEnded`],
    /// [`Fixed::BadRec`] or [`Fixed::RecStays`]); and whether the key
    /// archived the task, named then by its row before the key.
    Series(Fixed, bool),
    /// A note no step keeps, nothing of the line: `1 has due:soon, which
    /// is not a date` (or `rec:often, which is not valid`), what the person
    /// typed and the write kept.
    Unkept,
    /// `1 next: t (due 2026-01-02)`: the next occurrence of a recurring
    /// task, by its words: an open line where its name finds it after the
    /// key.
    NextAdded(Vec<u8>),
    /// `can't undo: the list changed — look again — id:b is now on 1, 2`:
    /// the id an undo or redo would put back, and the lines its hint names
    /// that hold it.
    NowOn(String, Vec<Name>),
    /// ` — :id 1 gives it a new id`: the task whose id lsty may not write.
    Renew(Name),
    /// `sort takes no selected tasks`: a command refused a selection, which
    /// is still on.
    Unselectable,
    /// `2 would be empty`: the key left the task as it was, as the change
    /// would leave it with no words; a task the key acted on, or one that
    /// waits for it, whose `dep:` a delete would take.
    Emptied,
    /// A dependent a paste did not put back (`dep:b not restored`, `a
    /// dependent of b is gone`), by the id it waited for.
    Unrestored(String),
    /// What follows a task and no clause above says: an edit, the task's
    /// line as written, which the checks find on the row it names.
    Edited(Vec<u8>),
}

impl Kind {
    /// The note that `holder` holds (`Is`) or held the claim on a task.
    fn claim(how: Phrase, holder: &[u8]) -> Self {
        let how = match how {
            Phrase::Is => Note::Is,
            Phrase::Was | Phrase::TakenOver => Note::Was,
        };
        Self::Claim {
            how,
            holder: lossy(holder),
        }
    }

    /// The note of whose claim a reopened task is back to.
    fn back(back: &Whose) -> Self {
        match back {
            Whose::To(holder) => Self::Back(Back::To(lossy(holder))),
            Whose::YoursAgain => Self::Back(Back::YoursAgain),
            Whose::NowYours => Self::Yours,
        }
    }

    /// Whether `line`, the line after the key of the task a note on a
    /// recurring task names, holds what it says: an open next occurrence
    /// with its words; a valid `rec:` on a task now won't do, or open
    /// again; else one that is not valid.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "only the notes of a recurring task hold of its line"
    )]
    pub(super) fn recurs(&self, line: &Line) -> bool {
        let rec = line.tags().rec.is_some();
        match self {
            Self::NextAdded(t) => !line.is_done() && line.text() == *t,
            Self::Series(Fixed::BadRec, _) => !rec,
            Self::Series(Fixed::SeriesEnded, _) => rec && line.has_wontdo(),
            Self::Series(..) => rec && !line.is_done(),
            _ => false,
        }
    }

    /// What the clause says of the task it names: words that only tell and
    /// echoes of a line already so leave it as it was.
    pub(super) fn said(&self) -> Said {
        match self {
            Self::Left => Said::Left,
            Self::Told
            | Self::NoTask(_)
            | Self::Unkept
            | Self::NowOn(..)
            | Self::Renew(_)
            | Self::Unselectable
            | Self::Emptied
            | Self::Twins(_)
            | Self::Cycle(_)
            | Self::Closes(_)
            | Self::Blocked(_)
            | Self::Echo(
                Echo::Passed { .. }
                | Echo::Tag { already: true, .. }
                | Echo::Deprioritized { already: true }
                | Echo::NoDue { already: true },
            ) => Said::Already,
            Self::Echo(Echo::Prioritized(from, to)) if *from == Some(*to) => {
                Said::Already
            }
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
            | Self::Followed(..)
            | Self::Added
            | Self::NextAdded(_)
            | Self::Finished(_)
            | Self::Count(..)
            | Self::Closed(_)
            | Self::Unrestored(_)
            | Self::Loop(_)
            | Self::Series(..)
            | Self::Edited(_) => Said::Changed,
        }
    }

    /// What the clause says past the tasks it names, as an undo (`undo`)
    /// or a redo of its key says it again: each part as the key said it,
    /// but on an undo a move the other way (`moved to` and `moved back
    /// from`), a task done with no word of where it was archived to, which
    /// only the note after says, and a move finished with no name of its
    /// task, which `heads` keeps by its words.
    pub(super) fn key(&self, undo: bool) -> Self {
        let mut key = self.clone();
        if let Self::Names(_, names)
        | Self::Followed(names, _)
        | Self::Waits(names, _)
        | Self::Loop(names) = &mut key
        {
            names.clear();
        } else if let Self::Finished(n) = &mut key {
            *n = Name::Row(0);
        } else if let Self::Moved(m) = &mut key {
            (m.from, m.to) = (Name::Row(0), Name::Row(0));
            m.via = m.via.turned(undo);
        } else if let Self::Echo(Echo::Done { archived, .. }) = &mut key {
            *archived = false;
        }
        key
    }

    /// The task of a move the clause says it finished.
    pub(super) const fn finished(&self) -> Option<&Name> {
        if let Self::Finished(n) = self {
            Some(n)
        } else {
            None
        }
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
            tag: Tagged::Due(_),
            has: true,
            already: false,
        }) = self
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

    /// Whether the clause names its task by the row it had before the key.
    pub(super) fn turned(&self) -> bool {
        matches!(
            self,
            Self::Deleted
                | Self::Echo(Echo::Done { archived: true, .. })
                | Self::Series(_, true)
        ) || matches!(self, Self::Moved(m) if m.via != Via::Back)
    }
}

/// A clause of a message, read once.
#[derive(Debug)]
pub(super) struct Clause {
    /// The task it starts with: not a count, `N tasks`.
    pub(super) name: Option<Name>,
    pub(super) kind: Kind,
    /// What an undo or a redo does with it: that of the clause of the
    /// message it was read from, a redo's for a note of whose claim it is.
    pub(super) role: Role,
    /// Of a `changed since`, the id the clause after it says a dependent of
    /// was not restored (`X changed since; dep:ID not restored`).
    pub(super) of: Option<String>,
}

impl Clause {
    /// A clause of the kind `kind` and the role `role` that starts with
    /// `name`.
    const fn new(name: Option<Name>, kind: Kind, role: Role) -> Self {
        Self {
            name,
            kind,
            role,
            of: None,
        }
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
    /// The message the status line says.
    pub(super) fn shown(said: &crate::said::Said) -> Self {
        Self::of(said.said(), said.selected())
    }

    /// The message `said` says where tasks are `selected` or not, up to
    /// its sticky note.
    pub(super) fn of(said: &[errs::Msg], selected: bool) -> Self {
        let says = said.iter().filter(|m| m.says(selected));
        let all: Vec<_> = says
            .flat_map(|m| m.clauses().iter().map(|c| (c, m.role())))
            .take_while(|(c, _)| **c != C::Screen(Screen::Sticky))
            .collect();
        let mut clauses = Vec::new();
        for &(c, role) in &all {
            read((c, role), selected, &mut clauses);
        }
        Self {
            undone: all.iter().any(|(c, _)| matches!(c, C::Way(_, true))),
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
    /// each is named by its line (`name_finished`): the `id:` of
    /// that line of `files`.
    pub(super) fn finished(&self, files: &super::Files) -> Vec<String> {
        let kinds = self.clauses.iter().map(|c| &c.kind);
        let named = |k: &Kind| {
            let n = k.finished()?;
            if let Name::Id(id) = n {
                Some(id.clone())
            } else {
                super::id_at(files, n.line()?)
            }
        };
        kinds.filter_map(named).collect()
    }

    /// The names of the tasks the clauses of a kind give.
    /// Each dependent a clause says followed a renewed task, with the new
    /// id.
    pub(super) fn followed(&self) -> impl Iterator<Item = (&Name, String)> {
        let followed = self.clauses.iter().filter_map(|c| {
            let Kind::Followed(names, id) = &c.kind else {
                return None;
            };
            Some((names, id))
        });
        followed.flat_map(|(names, id)| names.iter().map(|n| (n, id.clone())))
    }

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

/// Reads the clause `c`, of a message of the role `role`, into `out`, where
/// tasks are `selected` or not: a
/// clause that tells more of the one before it (a hint, the screen words of
/// a twin, where it was archived to, what was not restored) is read into
/// that one too.
#[expect(clippy::too_many_lines, reason = "every clause is listed")]
fn read((c, role): (&C, Role), selected: bool, out: &mut Vec<Clause>) {
    let id = |id: &str| Some(Name::Id(id.to_owned()));
    let (name, kind) = match c {
        C::Of(name, of) => return of_task(Name::of(name), (of, role), out),
        C::Moved {
            first,
            second,
            back,
        } => moved(first, second.as_ref(), *back),
        C::Archived(file, at) => {
            assert_eq!(file.source, Source::Done, "archived to {file:?}");
            if let Some(Kind::Echo(Echo::Done { archived, .. })) = last(out) {
                *archived = true;
            }
            let at = at.iter().map(Name::of).collect();
            (None, Kind::Names(Of::ArchivedTo, at))
        }
        C::FinishedMove(at, _) => (None, Kind::Finished(Name::of(at))),
        C::Relinked(names) => {
            (None, Kind::Names(Of::Relinked, Name::list(names)))
        }
        C::Unblocked(names) => {
            (None, Kind::Names(Of::Dependents, Name::list(names)))
        }
        C::Looped(path) => (Name::first(path), Kind::Loop(Name::list(path))),
        C::Cycle(path) => (Name::first(path), Kind::Cycle(Name::list(path))),
        C::Blocked(name, by, cycle) => {
            (Some(Name::of(name)), Kind::Blocked(Blocked::of(by, *cycle)))
        }
        C::Mismatch(name, ..) => (Some(Name::of(name)), Kind::Told),
        C::Twins(i, lines, also) => {
            (id(i), Kind::Twins(Twins::of(*lines, also)))
        }
        C::IdOnLinesOf(i, lines, file) => {
            (id(i), Kind::Twins(Twins::left_in(*lines, file)))
        }
        C::IdTaken(i, _) | C::IdInBoth(i, ..) | C::IdLeftIn(i, ..) => {
            (id(i), Kind::Told)
        }
        C::Unrestored(i) | C::DependentGone(i) => {
            if let Some(last) = out.last_mut()
                && last.kind == Kind::Left
            {
                last.of = Some(i.clone());
            }
            (None, Kind::Unrestored(i.clone()))
        }
        C::Count(count) => (None, Count::of(count)),
        C::TakesNoTasks(_) => (None, Kind::Unselectable),
        C::Screen(screen) => match on_screen(screen, out) {
            Some(kind) => (None, kind),
            None => return,
        },
        C::Tail(hint) => return tail((hint, role), out, selected),
        C::Way(_, true) | C::Hint(_) => return,
        C::DependentChanged(_)
        | C::NothingReady(_)
        | C::Said(_)
        | C::Way(_, false)
        | C::Fail(_)
        | C::Logged(_)
        | C::Command(_) => (None, Kind::Told),
        C::NoTask(typed) => (None, Kind::NoTask(typed.clone())),
        C::Followed(names, id) => {
            (None, Kind::Followed(Name::list(names), id.clone()))
        }
    };
    out.push(Clause::new(name, kind, role));
}

/// What the clause before says, read into by one that tells more of it.
fn last(out: &mut [Clause]) -> Option<&mut Kind> {
    out.last_mut().map(|c| &mut c.kind)
}

/// The task `first` moved, `back` or not, to or from `second`.
fn moved(
    first: &errs::Name,
    second: Option<&errs::Name>,
    back: bool,
) -> (Option<Name>, Kind) {
    let first = Name::of(first);
    let other = second.map_or_else(|| first.clone(), Name::of);
    let (from, to, via) = if back {
        (other, first.clone(), Via::Back)
    } else {
        (first.clone(), other, Via::To)
    };
    (Some(first), Kind::Moved(Move { from, to, via }))
}

/// What the screen words `screen` say; those that follow a twin are read
/// into the twin of the last clause of `out` instead.
fn on_screen(screen: &Screen, out: &mut [Clause]) -> Option<Kind> {
    Some(match screen {
        Screen::Archived(at)
        | Screen::Closed(at)
        | Screen::NoId(at)
        | Screen::IdFindsNone(at) => Kind::Closed(at.clone()),
        Screen::NewId(_) | Screen::Hidden(_) => {
            let Some(Kind::Twins(twins)) = last(out) else {
                panic!("{screen:?} after {:?}", out.last());
            };
            twins.then(screen);
            return None;
        }
        Screen::RenewId(at) => Kind::Renew(Name::shown(at)),
        Screen::Sticky => return None,
        Screen::Notice(_)
        | Screen::Busy(_)
        | Screen::Emptied(..)
        | Screen::Sorted(_)
        | Screen::Opened(_)
        | Screen::Set(..)
        | Screen::Theme(..)
        | Screen::Links(_)
        | Screen::Failed(..)
        | Screen::Warning(..)
        | Screen::Filter(_)
        | Screen::Value(_) => Kind::Told,
    })
}

/// Reads the hint `hint` that ends a refusal into the last clause of
/// `out`, where tasks are `selected` or not; that of an undo or a redo
/// into a clause of its own, of the role `role` of its message.
fn tail((hint, role): (&Hint, Role), out: &mut Vec<Clause>, selected: bool) {
    if let Hint::NowOn(i, names) = hint {
        let kind = Kind::NowOn(i.clone(), Name::list(names));
        return out.push(Clause::new(None, kind, role));
    }
    match last(out) {
        Some(Kind::Blocked(b)) => b.then = Some(Then::of(hint, selected)),
        Some(Kind::Twins(t)) => {
            panic!("unknown twin refusal: {t:?}, then {hint:?}")
        }
        Some(_) | None => {}
    }
}

/// Reads what the clause `of`, of the role `role`, says of the task `name`
/// into `out`, with the note after it of whose claim it is.
fn of_task(name: Name, (of, role): (&O, Role), out: &mut Vec<Clause>) {
    let mut note = None;
    let kind = match of {
        O::Fixed(fixed) => fixed_of(*fixed, &name, out),
        O::Started(_) | O::StartedBy(..) | O::Resumed(_) => {
            Kind::Echo(Echo::Underway(true))
        }
        O::Done(wontdo, text) => done(*wontdo, text),
        O::Due(day) => tag(Tagged::Due(day.to_string()), true, false),
        O::Waits(how, names) => Kind::Waits(Name::list(names), Link::of(*how)),
        O::Stopped(names, holder) => {
            let holder = holder.as_deref().map(lossy);
            Kind::Waits(Name::list(names), Link::Stopped(holder))
        }
        O::BlockedBy(by, cycle) => Kind::Blocked(Blocked::of(by, *cycle)),
        O::Line(line) => Kind::Edited(line.clone()),
        O::Tagged(t) | O::Reset(_, t) => tag(word(&t.text), true, false),
        O::AlreadyHas(t) => tag(word(&t.text), true, true),
        O::FirstCounts(f) => Kind::Echo(Echo::First(f.clone())),
        O::NotDates(_) | O::NotValid(_) => {
            return out.push(Clause::new(None, Kind::Unkept, role));
        }
        O::Untagged(t) => tag(word(t), false, false),
        O::HasNo(t) => tag(word(t), false, true),
        O::IsId(id, kept) => tag(Tagged::Id(id.clone(), None), true, *kept),
        O::IsNowId(id, was) => new_id(id, was),
        O::AlreadyHasId(id) => tag(Tagged::Id(id.clone(), None), true, true),
        O::Reopened(at, back) => {
            note = back.as_ref().map(Kind::back);
            at.as_ref().map_or(Kind::Reopened, |at| {
                Kind::Moved(Move {
                    from: name.clone(),
                    to: Name::of(at),
                    via: Via::Reopened,
                })
            })
        }
        O::Pass(why, due) => Kind::Echo(Echo::Passed {
            why: *why,
            due: due.map(|day| day.to_string()),
        }),
        O::Prioritized(to) => Kind::Echo(Echo::Prioritized(None, *to)),
        O::Reprioritized(from, to) | O::HasPriority(from @ to) => {
            Kind::Echo(Echo::Prioritized(Some(*from), *to))
        }
        O::Added(Added::Added | Added::Named, ..) => Kind::Added,
        O::Added(Added::Found, ..)
        | O::StartsOn(_)
        | O::WasBlockedBy(_)
        | O::HasNoTerm(_)
        | O::AlreadyIn(_) => Kind::Told,
        O::NextAdded(text, _) => Kind::NextAdded(text.clone()),
        O::WouldCloseCycle(id) => Kind::Closes(id.clone()),
        O::Claim(how, holder, yours, since) => {
            assert!(since.is_none(), "a claim since {since:?} on a key");
            note = yours.then_some(Kind::Yours);
            Kind::claim(*how, holder)
        }
    };
    out.push(Clause::new(Some(name), kind, role));
    out.extend(note.map(|kind| Clause::new(None, kind, Role::Redone)));
}

/// What a message says of the tag `tag` of a task: whether the line `has`
/// it after the key, and had it `already`.
pub(super) const fn tag(tag: Tagged, has: bool, already: bool) -> Kind {
    Kind::Echo(Echo::Tag { tag, has, already })
}

/// ` is now id:I (was id:W)`: the line holds `id:I`, which replaced `id:W`.
fn new_id(id: &str, was: &str) -> Kind {
    tag(Tagged::Id(id.into(), Some(was.into())), true, false)
}

/// The word `text` a message names as a tag.
fn word(text: &[u8]) -> Tagged {
    Tagged::Word(text.to_vec())
}

/// A task done, or (`wontdo`) won't do, with its words `text`.
fn done(wontdo: bool, text: &[u8]) -> Kind {
    let state = if wontdo {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    Kind::Echo(Echo::Done {
        state,
        text: lossy(text),
        archived: false,
    })
}

/// What the fixed words `fixed` say of the task `name`, after the clauses
/// `out`: a note on a recurring task the key archived names it by its row
/// before the key, as the done before it does.
fn fixed_of(fixed: Fixed, name: &Name, out: &[Clause]) -> Kind {
    let kind = fixed_kind(fixed);
    let Kind::Series(fixed, _) = kind else {
        return kind;
    };
    let head = out.iter().rev().find(|c| c.name.as_ref() == Some(name));
    let archived = head.is_some_and(|c| {
        matches!(c.kind, Kind::Echo(Echo::Done { archived: true, .. }))
    });
    Kind::Series(fixed, archived)
}

/// What the fixed words `fixed` say of a task.
const fn fixed_kind(fixed: Fixed) -> Kind {
    match fixed {
        Fixed::Deleted => Kind::Deleted,
        Fixed::Stopped => Kind::Echo(Echo::Underway(false)),
        Fixed::ChangedSince => Kind::Left,
        Fixed::WouldBeEmpty => Kind::Emptied,
        Fixed::Deprioritized => {
            Kind::Echo(Echo::Deprioritized { already: false })
        }
        Fixed::NoPriority => Kind::Echo(Echo::Deprioritized { already: true }),
        Fixed::DueCleared => Kind::Echo(Echo::NoDue { already: false }),
        Fixed::NoDueDate => Kind::Echo(Echo::NoDue { already: true }),
        Fixed::BadRec | Fixed::SeriesEnded | Fixed::RecStays => {
            Kind::Series(fixed, false)
        }
        Fixed::Unchanged
        | Fixed::AlreadyOpen
        | Fixed::NotArchived
        | Fixed::NotStarted
        | Fixed::TargetAndAnchor
        | Fixed::TwoPriorities
        | Fixed::EditedMeanwhile
        | Fixed::ClaimByText
        | Fixed::StampByText
        | Fixed::IdNeverChanged
        | Fixed::PriorityByTag
        | Fixed::AlreadyGone
        | Fixed::IsDone
        | Fixed::IsArchived
        | Fixed::NoLongerMatches
        | Fixed::AlreadyThere
        | Fixed::AlreadyAtTop
        | Fixed::AlreadyAtEnd
        | Fixed::NothingChanged
        | Fixed::NothingToArchive
        | Fixed::NoDuplicates
        | Fixed::NewTaskWaits
        | Fixed::ListChanged
        | Fixed::EmptyTask
        | Fixed::NoSuchTask => Kind::Told,
    }
}

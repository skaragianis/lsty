//! What a message says: its clauses, each read once into what it says of the
//! tasks it names.

use lsty_core::{
    errs::{
        self, Added, After, Back as Whose, Before, Clause as C, Fixed, Given,
        Hint, Notice, Of as O, Phrase, Reach, Role, Screen, Show, Shown,
        Source, TaskWords, Verb, Waits, Way, Words, lossy,
    },
    ops::Pass,
    todotxt::Line,
};

use crate::press::Command::{Due, Start, Stop};

#[cfg(test)]
pub(super) mod typed;
mod words;

pub(super) use words::{Count, Echo, PASSES, Tagged, left_by};

/// A kind of clause, as the seeds' table names it ([`Kind::sort`]).
#[cfg(test)]
pub(crate) type ClauseKind = (KindName, Option<Sub>);

/// What a kind carries that its check matches on, so that the seeds' table
/// names each case ([`Kind::sort`]).
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Sub {
    Is(Is),
    Over(Over),
    Shut(Shut),
    Unkept(Unkept),
    Unwritten(Unwritten),
}

#[cfg(test)]
impl Sub {
    /// The kind that carries it.
    const fn kind(self) -> KindName {
        match self {
            Self::Is(_) => KindName::Is,
            Self::Over(_) => KindName::Over,
            Self::Shut(_) => KindName::Closed,
            Self::Unkept(_) => KindName::Unkept,
            Self::Unwritten(_) => KindName::Unwritten,
        }
    }
}

/// Every [`Kind::sort`].
#[cfg(test)]
pub(crate) fn clause_kinds() -> impl Iterator<Item = ClauseKind> {
    use strum::IntoEnumIterator as _;
    let subs = (Is::iter().map(Sub::Is))
        .chain(Over::iter().map(Sub::Over))
        .chain(Shut::iter().map(Sub::Shut))
        .chain(Unkept::iter().map(Sub::Unkept))
        .chain(Unwritten::iter().map(Sub::Unwritten));
    let subs: Vec<_> = subs.map(|s| (s.kind(), Some(s))).collect();
    let bare: Vec<_> = KindName::iter()
        .filter(|k| subs.iter().all(|s| s.0 != *k))
        .map(|k| (k, None))
        .collect();
    bare.into_iter().chain(subs)
}

/// The kinds no seed makes that no pass checks ([`Kind::checked`]).
#[cfg(test)]
pub(crate) fn unchecked() -> impl Iterator<Item = KindName> {
    let kinds = [Kind::Unmade].into_iter();
    kinds.filter(|k| !k.checked()).map(|k| KindName::from(&k))
}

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
    /// A line a refused paste would have added, by its words: `X`.
    Words(String),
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
            Shown::Words(words) => Self::Words(words.clone()),
            Shown::Typed(_) => {
                panic!("{shown:?} names no task")
            }
        }
    }

    /// The tasks `names` name that a message says where tasks are
    /// `selected` or not.
    fn called(names: &[errs::Name], selected: bool) -> Vec<Self> {
        let kept = names.iter().filter(|n| !n.left_out(selected));
        kept.map(Self::of).collect()
    }

    /// The tasks `names` name.
    fn list(names: &[errs::Name]) -> Vec<Self> {
        names.iter().map(Self::of).collect()
    }

    /// The place of the row it names.
    pub(super) fn row(&self) -> Option<usize> {
        match self {
            Self::Row(row) => Some(*row),
            Self::Line(_) | Self::Done(_) | Self::Id(_) | Self::Words(_) => {
                None
            }
        }
    }

    /// The line it names, when it names one by its line.
    pub(super) fn line(&self) -> Option<(usize, usize)> {
        match self {
            Self::Line(n) => Some((0, n.saturating_sub(1))),
            Self::Done(n) => Some((1, n.saturating_sub(1))),
            Self::Row(_) | Self::Id(_) | Self::Words(_) => None,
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
    /// The key acted on the task and left its line as it was.
    Already,
    /// The key left the line of a task it did not act on as it was.
    Kept,
    Left,
}

/// Which note of a claim a clause is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Note {
    /// `N is claimed by X`: the line after the write holds X's claim and the
    /// line before did not.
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
            Waits::Does | Waits::Already => (true, true),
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
    /// The twin the step names: the one `:id` takes, or `show` shows.
    pub(super) step: Option<Name>,
    /// The steps that show that twin, in place of its `:id`.
    pub(super) show: Option<Show>,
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
}

impl Twins {
    /// The tasks the hint names: the other lines of the id, then the twin
    /// the step names.
    pub(super) fn names(&self) -> Vec<&Name> {
        let Left::Named(names) = &self.left else {
            return self.step.iter().collect();
        };
        names.iter().chain(&self.step).collect()
    }

    /// A twin on `lines` lines, the others left in the file `file`.
    fn left_in(lines: usize, file: Source) -> Self {
        Self {
            lines,
            left: Left::Bare(Some(file.pick(0, 1))),
            step: None,
            show: None,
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
            show: None,
        }
    }

    /// Reads the screen words `after` it: the `:id` step, or the steps that
    /// show the twin it would take.
    fn then(&mut self, after: &Screen) {
        let (Screen::NewId(at, _) | Screen::Shows(_, at)) = after else {
            panic!("{after:?} after {self:?}");
        };
        let last = self.step.is_none()
            && matches!(self.left, Left::Named(_) | Left::Bare(None));
        assert!(last, "unknown twin refusal: {self:?}, then {after:?}");
        self.step = Some(Name::shown(at));
        if let Screen::Shows(show, _) = after {
            self.show = Some(show.clone());
        }
    }
}

/// What a blocked task says: each open prerequisite, by its name and its
/// text; whether it is on a cycle; and the hint after.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Blocked {
    pub(super) by: Vec<(Name, TaskWords)>,
    pub(super) cycle: bool,
    /// The hint after it, once read.
    pub(super) then: Option<Then>,
}

/// A loop a refusal says: its path, whether it was `there` before the key,
/// and the hint after.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cycle {
    pub(super) path: Vec<Name>,
    pub(super) there: bool,
    /// The hint after it, once read.
    pub(super) then: Option<Then>,
}

impl Cycle {
    fn of(path: &[errs::Name], there: bool) -> Self {
        let path = Name::list(path);
        Self {
            path,
            there,
            then: None,
        }
    }
}

/// The hint after a blocked task or a loop, or a closed one whose reopening
/// would close one.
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
    /// Give the task, whose `id:` is on another line too, a new one.
    NewId(Name),
    /// Show a task the command would name.
    Step,
}

impl Blocked {
    /// The blocked task of the blockers `by`, on a cycle when `cycle`.
    fn of(by: &[errs::Blocker], cycle: bool) -> Self {
        let by = by
            .iter()
            .map(|errs::Blocker(n, text)| (Name::of(n), text.clone()));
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
        let ignore = |or: &Hint| {
            let Hint::Run(call) = or else { return None };
            let ignores = (call.verb(), call.after())
                == (Verb::Do, After::IgnoreBlocked);
            ignores.then(|| Name::called(call.names(), selected))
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
            Hint::StartFirst(_)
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
    /// `archived to done.txt as N`.
    ArchivedTo,
    /// `unblocked N`.
    Dependents,
    /// `relinked N`, a line an undo or a redo says again.
    Relinked,
}

/// What a clause is, past the task it starts with.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    test,
    derive(strum::EnumDiscriminants),
    strum_discriminants(
        name(KindName),
        vis(pub(crate)),
        derive(strum::EnumIter, PartialOrd, Ord)
    )
)]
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
    Cycle(Cycle),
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
    /// `4 added: text`, `added as id:k`: the new line, which holds that
    /// text and that `id:`, or none lsty finds it by.
    Added {
        id: Option<String>,
        text: TaskWords,
    },
    /// `finished an interrupted move of id:b`, `of 2`, `of done:1`: the
    /// task.
    Finished(Name),
    /// A count, in place of a task (`2 tasks moved`) or of what a paste
    /// or a yank wrote.
    Count(usize, Count),
    /// `X is done — x reopens it`, and `is archived`: the refusal of a key
    /// on the one closed task named `X`: its row, or its words when
    /// archived; and what the words say of its line.
    Closed(Shown, Shut),
    /// Words that claim nothing of the files: of what was typed, of the
    /// view, of another program.
    Told,
    /// `2 is already there`, `: a text edit can't change a stamp`: the key
    /// left the files as they were.
    Unwritten(Unwritten),
    /// A refusal of a key that says what the tasks it is over are.
    Over(Over),
    /// `the list changed — look again`, `the task is gone`: the files
    /// changed under the key.
    Stale,
    /// `nothing to undo`, `nothing to redo`, `put back as it was`: a note
    /// of the undo and redo stacks.
    Stack,
    /// Words of a command no fuzz step runs (`next`, `archive`, `dedupe`,
    /// `restore`, `:reopen`, text `rm`, `--expect`), of a typed id, an added
    /// line already there (and given an id: an add the list makes is never
    /// one only if absent) or a held lock, which no fuzz step types or holds,
    /// or said to an agent only (`1 is not started`, a claim taken over).
    Unmade,
    /// `1 is done`, `1 is archived`: the state the task's line was in,
    /// which the key left as it was.
    Is(Is),
    /// `id:k is in todo.txt and done.txt; using the todo.txt copy`: the id
    /// the clause names is on a line of each file the key read.
    InBoth,
    /// `no task id:b`, `no task 9`: what was typed, which finds no task.
    NoTask(String),
    /// Why a key that changed a recurring task made no next occurrence of
    /// it (`1 has rec:; the series ended`, `has a bad rec: value`): what
    /// the task's line holds after the key ([`Fixed::SeriesEnded`] or
    /// [`Fixed::BadRec`]); and, when the key
    /// archived the task, named then by its row before the key, the words
    /// of its done line.
    Series(Fixed, Option<TaskWords>),
    /// A note no step keeps: `1 has due:soon, which is not a date` (or
    /// `rec:often, which is not valid`): the task, each value the person
    /// typed that its line holds after the key, and why it is not kept.
    Unkept(Name, Vec<Vec<u8>>, Unkept),
    /// `1 next: t (due 2026-01-02)`: the next occurrence of a recurring
    /// task, by its words and when it is due: an open line where its name
    /// finds it after the key.
    NextAdded(TaskWords, String),
    /// `can't undo: the list changed — look again — id:b is now on 1, 2`:
    /// the id an undo or redo would put back, and the lines its hint names
    /// that hold it.
    NowOn(String, Vec<Name>),
    /// ` — :id 1 gives it a new id`: the task whose id lsty may not write.
    Renew(Name),
    /// `sort takes no selected tasks`: the command the `:` line over the
    /// selection names refused it, which is still on.
    Unselectable(String),
    /// `2 would be empty`: the key left the task as it was, as the change
    /// would leave it with no words; a task the key acted on, or one that
    /// waits for it, whose `dep:` a delete would take.
    Emptied,
    /// `dep:b not restored`: a dependent a paste did not put back, by the
    /// id it waited for.
    Unrestored(String),
    /// `2 dependents of b are gone`: so many it did not put back as another
    /// program took them out.
    Gone(String, usize),
    /// `a dependent of b changed since`: so many dependents the clipboard
    /// holds of the id they waited for, whose lines moved since the reading
    /// the paste was aimed from; it comes with [`Kind::Unrestored`] on the
    /// id.
    ChangedSince(String, usize),
    /// `p pastes the lost text, if any`: lines only dropped steps held are
    /// still to be had.
    Owes,
    /// What follows a task and no clause above says: an edit, the task's
    /// line as written, which the checks find on the row it names.
    Edited(Vec<u8>),
}

/// The state a task's line is in, as a refusal or a pass over it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(strum::EnumIter, PartialOrd, Ord))]
pub(crate) enum Is {
    /// `is done`: marked done, of todo.txt.
    Done,
    /// `is archived`: of done.txt.
    Archived,
}

/// What a refusal says of the lines it is over, of which there is one or
/// more, and which it left as they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(strum::EnumIter, PartialOrd, Ord))]
pub(crate) enum Over {
    /// `some are done — nothing changed`: one is done, of todo.txt.
    SomeDone,
    /// `some are archived — nothing changed`: one is of done.txt.
    SomeArchived,
    /// `all are done — x reopens them`: each is done or of done.txt.
    AllDone,
    /// `already due today or done`: each is due today, done or of done.txt.
    DueToday,
    /// `no link on this task`: none links anywhere.
    NoLink,
}

/// What the refusal of a key on one closed task says of its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(strum::EnumIter, PartialOrd, Ord))]
pub(crate) enum Shut {
    /// `is done`: a done line of todo.txt.
    Done,
    /// `is archived`: a line of done.txt.
    Archived,
    /// `is archived and has no id`: one with no `id:`.
    NoId,
    /// `is archived and its id finds no single task`: one with an `id:`
    /// lsty may not write.
    IdFindsNone,
}

/// Why a key left the files as they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(strum::EnumIter, PartialOrd, Ord))]
pub(crate) enum Unwritten {
    /// `2 is already there`: a move whose tasks' lines stay as they were.
    AlreadyThere,
    /// `: a text edit can't change a stamp`: a text edit refused.
    StampByText,
}

/// Why the values a note names were not kept as typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(strum::EnumIter, PartialOrd, Ord))]
pub(crate) enum Unkept {
    /// `which is not a date`: each is a `due:` or `t:` that is no date.
    Dates,
    /// `which is not valid`: each is that or a `rec:` that is no
    /// recurrence, and one is a `rec:`.
    Valid,
}

/// The pass that holds a clause of a kind true of the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    /// `claims::echoes_held`: what the line of its task holds.
    Echo,
    /// `Side::claims_held`: a note of a claim, by the lines before and after.
    Claim,
    /// `twins::held`: the lines an id is on.
    Twins,
    /// `claims::counts_held` and `tasks_held`.
    Count,
    /// The checks of `waits.rs`, which `Side::named` runs.
    Waits,
    /// `clip::clip_held`: the dependents the clipboard holds.
    Clip,
    /// `Side::named`, `moved` and `history_named`: each row it names
    /// changed, or was left as it was, as [`Kind::said`] says; this pass
    /// reads every clause, so it skips none. No pass asserts a kind under
    /// this or [`By::Nothing`]: review holds that it belongs there.
    Named,
    /// Words that claim nothing of the files, and why.
    Nothing(&'static str),
}

impl Kind {
    /// The pass that holds the clause true of the files; a pass that skips
    /// a clause asserts that it is not its own.
    pub(super) const fn by(&self) -> By {
        match self {
            // `Reopened`: whose claim it is back to; `Named` holds that its
            // row changed.
            Self::Claim { .. }
            | Self::Yours
            | Self::Back(_)
            | Self::Reopened => By::Claim,
            Self::Waits(..) | Self::Blocked(_) | Self::Cycle(_) => By::Waits,
            Self::Twins(_)
            | Self::NowOn(..)
            | Self::Renew(_)
            | Self::InBoth => By::Twins,
            Self::Count(..) => By::Count,
            Self::Unrestored(_)
            | Self::Gone(..)
            | Self::ChangedSince(..)
            | Self::Owes => By::Clip,
            Self::Echo(_)
            | Self::Edited(_)
            | Self::Series(..)
            | Self::NextAdded(..)
            | Self::Closed(..)
            | Self::Is(_)
            | Self::Unselectable(_)
            | Self::Unwritten(_)
            | Self::Over(_)
            | Self::NoTask(_)
            | Self::Unkept(..)
            | Self::Emptied
            | Self::Unmade => By::Echo,
            // `Finished`: `finished.rs` also holds that the key wrote over
            // the copy.
            Self::Moved(_)
            | Self::Deleted
            | Self::Left
            | Self::Names(..)
            | Self::Followed(..)
            | Self::Finished(_)
            | Self::Added { .. } => By::Named,
            Self::Told => By::Nothing("words that claim nothing of the files"),
            Self::Stale => {
                By::Nothing("unchecked: the reading the key was aimed from")
            }
            Self::Stack => By::Nothing("unchecked: the undo and redo stacks"),
        }
    }

    /// Whether the clause says the key was refused, which writes nothing:
    /// `NowOn`, an undo's or a redo's.
    pub(super) const fn refuses(&self) -> bool {
        matches!(
            self,
            Self::Unwritten(_)
                | Self::Over(_)
                | Self::Emptied
                | Self::Closed(..)
                | Self::NowOn(..)
        )
    }

    /// Whether a pass holds the clause true of the files: it is made, and
    /// [`By::Nothing`] says no why of it.
    #[cfg(test)]
    pub(super) const fn checked(&self) -> bool {
        !matches!(self, Self::Unmade) && !matches!(self.by(), By::Nothing(_))
    }

    /// The kind of the clause, and what it carries that its check matches
    /// on ([`Sub`]).
    #[cfg(test)]
    pub(super) fn sort(&self) -> ClauseKind {
        let sub = match self {
            Self::Is(is) => Some(Sub::Is(*is)),
            Self::Over(over) => Some(Sub::Over(*over)),
            Self::Unkept(.., why) => Some(Sub::Unkept(*why)),
            Self::Unwritten(why) => Some(Sub::Unwritten(*why)),
            Self::Closed(_, shut) => Some(Sub::Shut(*shut)),
            Self::Claim { .. }
            | Self::Yours
            | Self::Back(_)
            | Self::Waits(..)
            | Self::Twins(_)
            | Self::Moved(_)
            | Self::Cycle(_)
            | Self::Blocked(_)
            | Self::Reopened
            | Self::Deleted
            | Self::Left
            | Self::Echo(_)
            | Self::Names(..)
            | Self::Followed(..)
            | Self::Added { .. }
            | Self::Finished(_)
            | Self::Count(..)
            | Self::Told
            | Self::Stale
            | Self::Stack
            | Self::Unmade
            | Self::InBoth
            | Self::NoTask(_)
            | Self::Series(..)
            | Self::NextAdded(..)
            | Self::NowOn(..)
            | Self::Renew(_)
            | Self::Unselectable(_)
            | Self::Emptied
            | Self::Unrestored(_)
            | Self::Gone(..)
            | Self::ChangedSince(..)
            | Self::Owes
            | Self::Edited(_) => None,
        };
        (self.into(), sub)
    }

    /// The note that `holder` holds (`Is`) or held the claim on a task; one
    /// taken over is said to an agent only (core `claim_phrase`).
    fn claim(how: Phrase, holder: &[u8]) -> Self {
        let how = match how {
            Phrase::Is => Note::Is,
            Phrase::Was => Note::Was,
            Phrase::TakenOver => return Self::Unmade,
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
    /// with its words, on a line the key made (`was` nothing before it), as
    /// another task can have the same words; a valid `rec:` on a task now
    /// won't do; else one that is not valid.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "only the notes of a recurring task hold of its line"
    )]
    pub(super) fn recurs(&self, line: &Line, was: &[u8]) -> bool {
        let rec = line.tags().rec.is_some();
        match self {
            // when it is due (core `spawn.rs` `say_nexts`): the fuzz has
            // no valid `rec:` on a line with no `due:`, which says `from`
            Self::NextAdded(t, why) => {
                let due = |due| *why == format!("due {due}");
                let due = line.tags().due.is_some_and(due);
                let made = was.is_empty() && !line.is_done();
                made && TaskWords::of(line) == *t && due
            }
            Self::Series(Fixed::BadRec, _) => !rec,
            Self::Series(Fixed::SeriesEnded, _) => rec && line.has_wontdo(),
            _ => false,
        }
    }

    /// What the clause says of the task it names: words that only tell and
    /// echoes of a line already so leave it as it was.
    pub(super) fn said(&self) -> Said {
        match self {
            Self::Left => Said::Left,
            Self::Echo(Echo::Tag {
                tag: Tagged::Taken(_),
                ..
            })
            | Self::Cycle(_) => Said::Kept,
            Self::Told
            | Self::Owes
            | Self::Unwritten(_)
            | Self::Over(_)
            | Self::Stale
            | Self::Stack
            | Self::Unmade
            | Self::Is(_)
            | Self::InBoth
            | Self::NoTask(_)
            | Self::Unkept(..)
            | Self::NowOn(..)
            | Self::Renew(_)
            | Self::Unselectable(_)
            | Self::Emptied
            | Self::Twins(_)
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
            | Self::Added { .. }
            | Self::NextAdded(..)
            | Self::Finished(_)
            | Self::Count(..)
            | Self::Closed(..)
            | Self::Unrestored(_)
            | Self::Gone(..)
            | Self::ChangedSince(..)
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
        | Self::Waits(names, _) = &mut key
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
        if let Self::Echo(Echo::Underway(on, _)) = self {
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
                | Self::Series(_, Some(_))
        ) || matches!(self, Self::Moved(m) if m.via != Via::Back)
    }
}

/// A clause of a message, read once.
#[derive(Clone, Debug, PartialEq)]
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
    /// The hint after it, a command or fixed words ([`hinted`]).
    pub(super) hint: Option<Hinted>,
}

/// A hint read into the clause it follows: run the command on the tasks
/// named, then the words after; or fixed words.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Hinted {
    Run(Verb, Vec<Name>, After),
    Words(Words),
    /// Show the task a command would name.
    Step,
    /// Open the loop a reopen of the task would close.
    Cut(Then),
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
            hint: None,
        }
    }

    /// Gives `each` the names the command of a refusal of a twin, or of a
    /// loop, takes.
    pub(super) fn each_typed(&mut self, mut each: impl FnMut(&mut Name)) {
        if let Kind::Twins(Twins {
            step: Some(name), ..
        })
        | Kind::Renew(name)
        | Kind::Cycle(Cycle {
            then: Some(Then::NewId(name)),
            ..
        }) = &mut self.kind
        {
            each(name);
        } else if let Kind::Cycle(cycle) = &mut self.kind
            && let Some(Then::Undep(name, on)) = &mut cycle.then
        {
            each(name);
            on.iter_mut().for_each(each);
        }
    }

    /// Whether it is no line of a task its key counted: a note an undo
    /// drops and a redo says again on a task already named or counted, or
    /// one the undo or the redo says of the files it finds.
    pub(super) const fn noted(&self) -> bool {
        matches!(self.role, Role::Redone | Role::Renewed)
    }
}

/// A message, read once: its clauses before its sticky note.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Message {
    /// The way of the undo or redo it says, run or refused: one that ran
    /// says the clauses of the key it undid or redid, one refused names no
    /// task.
    pub(super) way: Option<Way>,
    /// It was said where tasks are selected, which leaves out the names
    /// a selection gives and a hint of one task.
    pub(super) selected: bool,
    /// The keys each command or key it names comes after, and whether that
    /// is aimed at the tasks selected.
    pub(super) keys: Vec<(Before, bool)>,
    /// The step of a key it names, when it refuses closed tasks.
    pub(super) led: Option<Led>,
    pub(super) clauses: Vec<Clause>,
}

/// How a message leads to `x`, or to `dd` where `dd` is what it names.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Led {
    pub(super) reach: Reach,
    /// The tasks `dd` deletes; none where `x` reopens those of the press.
    pub(super) deletes: Vec<Name>,
}

impl Led {
    fn of(screen: &Screen) -> Option<Self> {
        let (reach, deletes) = if let Screen::Emptied(names, reach) = screen {
            (reach, names.iter().map(Name::shown).collect())
        } else if let Screen::Closed(_, reach)
        | Screen::Archived(_, reach)
        | Screen::NoId(_, reach)
        | Screen::IdFindsNone(_, reach)
        | Screen::AllDone(reach) = screen
        {
            (reach, Vec::new())
        } else {
            return None;
        };
        let reach = reach.clone();
        Some(Self { reach, deletes })
    }
}

impl Message {
    /// The message the status line says.
    pub(super) fn shown(said: &crate::said::Said) -> Self {
        Self::of(said.said(), said.selected())
    }

    /// The message `said` says where tasks are `selected` or not, up to
    /// its sticky note.
    pub(super) fn of(said: &[errs::Msg], selected: bool) -> Self {
        Self::read(said, selected, |_, _| {})
    }

    /// [`Message::of`], giving `each` the place of each clause it reads,
    /// by its message and its place in it, and how many clauses it read
    /// before it.
    pub(super) fn read(
        said: &[errs::Msg],
        selected: bool,
        mut each: impl FnMut((usize, usize), usize),
    ) -> Self {
        let says = said.iter().enumerate().filter(|(_, m)| m.says(selected));
        let all: Vec<_> = says
            .flat_map(|(i, m)| {
                let clauses = m.clauses().iter().enumerate();
                clauses.map(move |(j, c)| ((i, j), c, m.role()))
            })
            .take_while(|(_, c, _)| **c != C::Screen(Screen::Sticky))
            .collect();
        let (mut clauses, mut way) = (Vec::new(), None);
        for &(at, c, role) in &all {
            each(at, clauses.len());
            if let C::Way(w, _) = c {
                way = Some(*w);
            }
            read((c, role), selected, &mut clauses);
        }
        let keys = all.iter().filter_map(|(_, c, _)| {
            if let C::Hint(keys, hint) | C::Tail(keys, hint) = c {
                return Some((*keys, aimed(hint, selected)?));
            }
            let C::Screen(screen) = c else { return None };
            keyed(screen)
        });
        let keys = keys.collect();
        let led = all.iter().find_map(|(_, c, _)| {
            let C::Screen(screen) = c else { return None };
            Led::of(screen)
        });
        Self {
            way,
            selected,
            keys,
            led,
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
        let named = |k: &Kind| super::id_at(files, k.finished()?.line()?);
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
            _ => &[],
        })
    }
}

/// Whether the command of `hint` is aimed at the tasks `selected`: whether
/// it leaves its own out; `None` for a hint that names nothing to press.
pub(super) fn aimed(mut hint: &Hint, selected: bool) -> Option<bool> {
    while let Hint::Blocked(Some(or)) = hint {
        hint = or;
    }
    match hint {
        Hint::Run(call) | Hint::StartFirst(call) => {
            Some(Name::called(call.names(), selected).is_empty())
        }
        Hint::Undep(..)
        | Hint::NewId(..)
        | Hint::RenewId(..)
        | Hint::ById(_)
        | Hint::Words(
            Words::Help
            | Words::HelpCommands
            | Words::Claimed
            | Words::Addm
            | Words::Dd,
        ) => Some(false),
        Hint::Blocked(_)
        | Hint::PriorityFirst(_)
        | Hint::Usage(_)
        | Hint::Words(_)
        | Hint::KeptIn(_)
        | Hint::NowOn(..) => None,
    }
}

/// The keys the key or the command that `screen` names comes after, and
/// whether it is of the tasks `selected`; `None` where it names neither.
fn keyed(screen: &Screen) -> Option<(Before, bool)> {
    Some(match screen {
        Screen::Hidden(show) | Screen::Shows(show, _) => (show.keys(), false),
        Screen::NewId(_, keys) | Screen::RenewId(_, keys) => (*keys, false),
        // the closed are read by `Led`; those of `:sort` are not read
        Screen::Closed(..)
        | Screen::Archived(..)
        | Screen::NoId(..)
        | Screen::IdFindsNone(..)
        | Screen::AllDone(_)
        | Screen::Emptied(..)
        | Screen::Sorted(..)
        | Screen::Notice(_)
        | Screen::Busy(_)
        | Screen::Opened(_)
        | Screen::Set(..)
        | Screen::Theme(..)
        | Screen::Sticky
        | Screen::Links(_)
        | Screen::Failed(..)
        | Screen::Warning(..)
        | Screen::Filter(_)
        | Screen::Value(_) => return None,
    })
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
        C::Archived(to, at) => {
            file(to, Source::Done);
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
        C::Cycle(path, there) => (
            path.first().map(Name::of),
            Kind::Cycle(Cycle::of(path, *there)),
        ),
        C::Blocked(name, by, cycle) => {
            (Some(Name::of(name)), Kind::Blocked(Blocked::of(by, *cycle)))
        }
        C::Mismatch(name, ..) => (Some(Name::of(name)), Kind::Unmade),
        C::Twins(i, lines, also) => {
            (id(i), Kind::Twins(Twins::of(*lines, also)))
        }
        C::IdOnLinesOf(i, lines, of) => (
            id(i),
            Kind::Twins(Twins::left_in(*lines, file(of, of.source))),
        ),
        C::IdInBoth(i, todo, done) => (id(i), in_both(todo, done)),
        C::IdTaken(i, by) => taken(i, by),
        C::Unrestored(i) => (None, unrestored(i, out)),
        C::DependentGone(i, n) => (None, Kind::Gone(i.clone(), *n)),
        C::Count(count) => (None, Count::of(count)),
        C::TakesNoTasks(cmd) => (None, Kind::Unselectable(cmd.clone())),
        C::Screen(screen) => match on_screen(screen, out) {
            Some(kind) => (None, kind),
            None => return,
        },
        C::Tail(_, hint) => return tail((hint, role), out, selected),
        C::Hint(_, hint) => return hinted(hint, out, selected),
        C::Way(_, true) => return,
        C::DependentChanged(i, n) => (None, Kind::ChangedSince(i.clone(), *n)),
        C::ChangedSince(names) => return left(names, role, out),
        C::IdLeftIn(..) | C::NothingReady(_) => (None, Kind::Unmade),
        C::Said(fixed) => (None, fixed_kind(*fixed)),
        C::Way(_, false) | C::Fail(_) | C::Logged(_) | C::Command(_) => {
            (None, Kind::Told)
        }
        C::NoTask(typed) => (None, Kind::NoTask(typed.clone())),
        C::Followed(names, id) => {
            (None, Kind::Followed(Name::list(names), id.clone()))
        }
        C::Pending(..) | C::Stopped(..) => {
            panic!("no press stops a write: {c:?}")
        }
    };
    out.push(Clause::new(name, kind, role));
}

/// The tasks `names` changed since, each a clause of its own.
fn left(names: &[errs::Name], role: Role, out: &mut Vec<Clause>) {
    let left = Name::list(names).into_iter();
    out.extend(left.map(|n| Clause::new(Some(n), Kind::Left, role)));
}

/// A dependent `i` not restored, said of each `changed since` before it.
fn unrestored(i: &str, out: &mut [Clause]) -> Kind {
    for left in out.iter_mut().rev().take_while(|c| c.kind == Kind::Left) {
        left.of = Some(i.to_owned());
    }
    Kind::Unrestored(i.to_owned())
}

/// The file `f` names, which is the file `at` of the list, by the name it
/// has.
fn file(f: &errs::File, at: Source) -> Source {
    assert_eq!(f.source, at, "{f:?}");
    assert_eq!(f.name, at.pick("todo.txt", "done.txt"), "{f:?}");
    at
}

/// An id in both files, each named by the name it has.
fn in_both(todo: &errs::File, done: &errs::File) -> Kind {
    file(todo, Source::Todo);
    file(done, Source::Done);
    Kind::InBoth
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

/// The hint after the clause before, when that says its task is closed.
fn shut(out: &mut [Clause]) -> Option<&mut Option<Hinted>> {
    let last = out.last_mut()?;
    matches!(last.kind, Kind::Is(_)).then_some(&mut last.hint)
}

/// What the screen words `screen` say; those that follow a twin are read
/// into the twin of the last clause of `out` instead.
#[expect(clippy::too_many_lines, reason = "every screen is listed")]
fn on_screen(screen: &Screen, out: &mut [Clause]) -> Option<Kind> {
    Some(match screen {
        Screen::Closed(at, _) => Kind::Closed(at.clone(), Shut::Done),
        Screen::Archived(at, _) => Kind::Closed(at.clone(), Shut::Archived),
        Screen::NoId(at, _) => Kind::Closed(at.clone(), Shut::NoId),
        Screen::IdFindsNone(at, _) => {
            Kind::Closed(at.clone(), Shut::IdFindsNone)
        }
        Screen::AllDone(_) => Kind::Over(Over::AllDone),
        // in place of a command, so a hint of the clause before it, where
        // that one names its task by a line
        Screen::Hidden(_) => {
            match out.last_mut() {
                Some(Clause {
                    kind: Kind::Twins(twins),
                    ..
                }) => panic!("{screen:?} after {twins:?}"),
                Some(Clause {
                    kind:
                        Kind::Blocked(Blocked { then, .. })
                        | Kind::Cycle(Cycle { then, .. }),
                    ..
                }) => *then = Some(Then::Step),
                Some(c)
                    if matches!(c.name, Some(Name::Line(_)))
                        || matches!(c.kind, Kind::Is(_)) =>
                {
                    c.hint = Some(Hinted::Step);
                }
                _ => {}
            }
            return None;
        }
        Screen::NewId(at, _) if let Some(hint) = shut(out) => {
            *hint = Some(Hinted::Cut(Then::NewId(Name::shown(at))));
            return None;
        }
        Screen::NewId(..) | Screen::Shows(..) => {
            match (last(out), screen) {
                (Some(Kind::Twins(twins)), _) => twins.then(screen),
                (
                    Some(
                        Kind::Blocked(Blocked { then, .. })
                        | Kind::Cycle(Cycle { then, .. }),
                    ),
                    Screen::NewId(at, _),
                ) => *then = Some(Then::NewId(Name::shown(at))),
                (kind, _) => panic!("{screen:?} after {kind:?}"),
            }
            return None;
        }
        Screen::RenewId(at, _) => Kind::Renew(Name::shown(at)),
        Screen::Sticky => return None,
        Screen::Notice(notice) => notice_kind(*notice),
        Screen::Busy(_) => Kind::Unmade,
        // its step is held by `Side::lead`
        Screen::Emptied(..)
        | Screen::Sorted(..)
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
        Some(
            Kind::Blocked(Blocked { then, .. })
            | Kind::Cycle(Cycle { then, .. }),
        ) => *then = Some(Then::of(hint, selected)),
        Some(Kind::Twins(t)) => {
            panic!("unknown twin refusal: {t:?}, then {hint:?}")
        }
        Some(_) | None => hinted(hint, out, selected),
    }
}

/// Reads the hint `hint` into the last clause of `out`, where tasks are
/// `selected` or not: a command, by the tasks it names, or fixed words; a
/// hint of another form is read into none.
fn hinted(hint: &Hint, out: &mut [Clause], selected: bool) {
    let Some(last) = out.last_mut() else { return };
    last.hint = Some(match hint {
        Hint::Run(call) => {
            // a key gives its command no option, so its hint repeats none
            assert!(call.given() == Given::default(), "{call:?}");
            let names = Name::called(call.names(), selected);
            Hinted::Run(call.verb(), names, call.after())
        }
        Hint::Words(words) => Hinted::Words(*words),
        Hint::Undep(..) => Hinted::Cut(Then::of(hint, selected)),
        Hint::NewId(name, _) => Hinted::Cut(Then::NewId(Name::of(name))),
        Hint::Blocked(_)
        | Hint::StartFirst(_)
        | Hint::RenewId(..)
        | Hint::ById(_)
        | Hint::PriorityFirst(_)
        | Hint::Usage(_)
        | Hint::KeptIn(_)
        | Hint::NowOn(..) => return,
    });
}

/// Reads what the clause `of`, of the role `role`, says of the task `name`
/// into `out`, with the note after it of whose claim it is.
fn of_task(name: Name, (of, role): (&O, Role), out: &mut Vec<Clause>) {
    let mut note = None;
    let kind = match of {
        O::Fixed(fixed) => fixed_of(*fixed, &name, out),
        O::Started(by) => Kind::Echo(Echo::Underway(true, by.clone())),
        O::Done(wontdo, text) => done(*wontdo, text),
        O::Due(day) => tag(Tagged::Due(day.to_string()), true, false),
        O::Waits(how, names, _) => {
            Kind::Waits(Name::list(names), Link::of(*how))
        }
        O::Stopped(names, holder) => {
            let holder = holder.as_deref().map(lossy);
            Kind::Waits(Name::list(names), Link::Stopped(holder))
        }
        O::BlockedBy(by, cycle) => Kind::Blocked(Blocked::of(by, *cycle)),
        O::Line(line) => Kind::Edited(line.clone()),
        O::Tagged(t) | O::Reset(_, t) => tag(word(&t.text), true, false),
        O::AlreadyHas(t) => tag(word(&t.text), true, true),
        O::FirstCounts(f) => Kind::Echo(Echo::First(f.clone())),
        O::NotDates(bad) | O::NotValid(bad) => {
            return out.push(Clause::new(None, unkept(name, of, bad), role));
        }
        O::Untagged(t) => tag(word(t), false, false),
        O::HasNo(t) => tag(word(t), false, true),
        O::IsId(id, kept) => tag(Tagged::Id(id.clone(), None), true, *kept),
        O::IsNowId(id, was) => new_id(id, was),
        O::AlreadyHasId(id) => tag(Tagged::Id(id.clone(), None), true, true),
        O::Reopened(at, back) => {
            note = back.as_ref().map(Kind::back);
            reopened(&name, at.as_ref())
        }
        O::Pass(why, due) => Kind::Echo(Echo::Passed {
            why: *why,
            due: due.map(|day| day.to_string()),
        }),
        O::Prioritized(to) => Kind::Echo(Echo::Prioritized(None, *to)),
        O::Reprioritized(from, to) | O::HasPriority(from @ to) => {
            Kind::Echo(Echo::Prioritized(Some(*from), *to))
        }
        O::Added(Added::Added, id, text) => Kind::Added {
            id: id.clone(),
            text: text.clone(),
        },
        O::Added(Added::Found | Added::Named, ..)
        | O::StartedBy(..)
        | O::Resumed(_)
        | O::StartsOn(_)
        | O::HasNoTerm(_)
        | O::AlreadyIn(_) => Kind::Unmade,
        O::NextAdded(text, why) => Kind::NextAdded(text.clone(), why.clone()),
        O::Claim(how, holder, yours, since) => {
            assert!(since.is_none(), "a claim since {since:?} on a key");
            note = yours.then_some(Kind::Yours);
            Kind::claim(*how, holder)
        }
    };
    out.push(Clause::new(Some(name), kind, role));
    out.extend(note.map(|kind| Clause::new(None, kind, Role::Redone)));
}

/// A task `from` reopened: moved to the task `at` names, if it names one.
fn reopened(from: &Name, at: Option<&errs::Name>) -> Kind {
    at.map_or(Kind::Reopened, |at| {
        Kind::Moved(Move {
            from: from.clone(),
            to: Name::of(at),
            via: Via::Reopened,
        })
    })
}

/// The note `of` that the task `name` holds the values `bad` as typed.
fn unkept(name: Name, of: &O, bad: &[Vec<u8>]) -> Kind {
    let dates = matches!(of, O::NotDates(_));
    let why = if dates { Unkept::Dates } else { Unkept::Valid };
    Kind::Unkept(name, bad.to_vec(), why)
}

/// What a message says of the tag `tag` of a task: whether the line `has`
/// it after the key, and had it `already`.
pub(super) const fn tag(tag: Tagged, has: bool, already: bool) -> Kind {
    Kind::Echo(Echo::Tag { tag, has, already })
}

/// `id:I is taken by N`: the line N names holds `id:I`, and did before the
/// key, which need not have acted on it (core `idrules.rs` `check_taken`).
fn taken(id: &str, by: &errs::Name) -> (Option<Name>, Kind) {
    (
        Some(Name::of(by)),
        tag(Tagged::Taken(id.into()), true, true),
    )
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
fn done(wontdo: bool, text: &TaskWords) -> Kind {
    let state = if wontdo {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    Kind::Echo(Echo::Done {
        state,
        text: text.clone(),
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
    let archived = head.and_then(|c| {
        let Kind::Echo(Echo::Done {
            archived: true,
            text,
            ..
        }) = &c.kind
        else {
            return None;
        };
        Some(text.clone())
    });
    Kind::Series(fixed, archived)
}

/// What the fixed words `fixed` say of a task.
const fn fixed_kind(fixed: Fixed) -> Kind {
    match fixed {
        Fixed::Deleted => Kind::Deleted,
        Fixed::Stopped => Kind::Echo(Echo::Underway(false, None)),
        Fixed::WouldBeEmpty => Kind::Emptied,
        Fixed::Deprioritized => {
            Kind::Echo(Echo::Deprioritized { already: false })
        }
        Fixed::NoPriority => Kind::Echo(Echo::Deprioritized { already: true }),
        Fixed::DueCleared => Kind::Echo(Echo::NoDue { already: false }),
        Fixed::NoDueDate => Kind::Echo(Echo::NoDue { already: true }),
        Fixed::BadRec | Fixed::SeriesEnded => Kind::Series(fixed, None),
        Fixed::IsDone => Kind::Is(Is::Done),
        Fixed::IsArchived => Kind::Is(Is::Archived),
        Fixed::AlreadyThere => Kind::Unwritten(Unwritten::AlreadyThere),
        Fixed::StampByText => Kind::Unwritten(Unwritten::StampByText),
        Fixed::Unchanged
        | Fixed::EditedMeanwhile
        | Fixed::ClaimByText
        | Fixed::IdNeverChanged
        | Fixed::AlreadyAtTop
        | Fixed::AlreadyAtEnd
        | Fixed::NothingChanged
        | Fixed::AlreadyGone
        | Fixed::AlreadyOpen
        | Fixed::NotArchived
        | Fixed::NotStarted
        | Fixed::NoLongerMatches
        | Fixed::NothingToArchive
        | Fixed::NoDuplicates
        | Fixed::NoSuchTask => Kind::Unmade,
        Fixed::ListChanged => Kind::Stale,
        Fixed::TargetAndAnchor
        | Fixed::TwoPriorities
        | Fixed::PriorityByTag
        | Fixed::NewTaskWaits
        | Fixed::EmptyTask => Kind::Told,
    }
}

/// What the notice `notice` says.
const fn notice_kind(notice: Notice) -> Kind {
    match notice {
        Notice::SomeDone => Kind::Over(Over::SomeDone),
        Notice::SomeArchived => Kind::Over(Over::SomeArchived),
        Notice::DueToday => Kind::Over(Over::DueToday),
        Notice::NoLink => Kind::Over(Over::NoLink),
        Notice::Refused | Notice::DepRefused | Notice::Gone => Kind::Stale,
        Notice::NoUndo | Notice::NoRedo | Notice::PutBack => Kind::Stack,
        Notice::NoLastVisual
        | Notice::VisualNotShown
        | Notice::NoJumpBack
        | Notice::NoFilters
        | Notice::FiltersCleared
        | Notice::Unreadable
        | Notice::Discarded
        | Notice::Alike
        | Notice::NoTags
        | Notice::NoBox
        | Notice::CopiedInstead
        | Notice::Cycle
        | Notice::NoPrerequisite
        | Notice::NothingMatches
        | Notice::TooSmall => Kind::Told,
    }
}

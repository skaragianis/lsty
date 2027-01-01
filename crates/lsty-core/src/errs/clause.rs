//! What a message says, as data: each clause by its kind, with the tasks
//! it names and the values it gives. [`super::words`] turns it into text.

mod fail;

pub use fail::{
    Accepted, Access, Fail, Filter, FoundBy, Invalid, Op, Operator, Piece,
    Refusal, Section, SetIn, Shell, Sys, Tui, Usage, Why,
};
use jiff::civil::Date;

use super::{Guard, Msg, Name, Nr, Source, lossy};
use crate::{
    priority::Priority,
    todotxt::{Holder, Kind, Line, is_claim_key},
};

/// Why an operation left a task as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pass {
    /// `do`, `wontdo` or `due` on a task that is done.
    AlreadyDone,
    /// `do`, `wontdo` or `due` on a task that is won't do.
    AlreadyWontdo,
    /// `do` or `wontdo` pressed on an unmarked line of the done file.
    Archived,
    /// `start` on a task that is underway.
    Underway,
    /// `stop` on a task that is not underway.
    NotUnderway,
    /// `due` on a task that has the date.
    AlreadyDue,
}

/// One clause of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clause {
    /// What is said of the task the clause starts with.
    Of(Name, Of),
    /// A task moved.
    Moved {
        /// The row the task left; when `back`, the row it is at.
        first: Name,
        /// The row it went to; when `back`, the row it left. None when it
        /// is shown on the row it had.
        second: Option<Name>,
        /// Whether the move was undone.
        back: bool,
    },
    /// A done task was put into another file: the file, the task as it
    /// stands there, none when it is shown on the row it had.
    Archived(File, Option<Name>),
    /// A retry finished the interrupted move of the task, named by the
    /// reference its target used, and the `id:` its line has as read,
    /// one lsty may not write too.
    FinishedMove(Name, Vec<u8>),
    /// The dependents of moved lines were linked again.
    Relinked(Vec<Name>),
    /// The dependents a removal unblocked.
    Unblocked(Vec<Name>),
    /// The dependents, all of one file, whose `dep:` followed the task it
    /// found to its new id.
    Followed(Vec<Name>, String),
    /// The path, the first task again at the end, is a cycle; when `false`,
    /// the write would close it into one.
    Cycle(Vec<Name>, bool),
    /// The task is blocked by the blockers; `true` when on a cycle.
    Blocked(Name, Vec<Blocker>, bool),
    /// The task's text is not the expected one: the task, its text, the
    /// text expected.
    Mismatch(Name, Vec<u8>, Vec<u8>),
    /// An id is on this many lines; the other lines, when the clause
    /// names them.
    Twins(String, usize, Vec<Name>),
    /// An id another line holds.
    IdTaken(String, Name),
    /// An id in both files: the todo file, then the done file.
    IdInBoth(String, File, File),
    /// An id on this many lines of the file.
    IdOnLinesOf(String, usize, File),
    /// An id on this many lines, left in the file.
    IdLeftIn(String, usize, File),
    /// The dependents a paste did not give their `dep:` back, of all its
    /// lines, each with some.
    Unrestored(Vec<Losses>),
    /// A count.
    Count(Count),
    /// Nothing was ready: how many tasks were skipped, and why.
    NothingReady(Vec<(usize, Skip)>),
    /// Fixed words that name no task.
    Said(Fixed),
    /// What to do about it: the keys before its command, none but on
    /// screen, and the hint.
    Hint(Before, Hint),
    /// What to do about a refusal, after it on the status line: the keys
    /// before its command, and the hint.
    Tail(Before, Hint),
    /// What an undo or a redo says before the clauses of its key, or
    /// (`false`) before why it can't run.
    Way(Way, bool),
    /// What only the list on screen says.
    Screen(Screen),
    /// `NAME takes no selected tasks`: the command `NAME` refused the
    /// tasks a selection gave it.
    TakesNoTasks(String),
    /// No task is on the line or has the id of the reference, as typed.
    NoTask(String),
    /// Why a call failed.
    Fail(Fail),
    /// A line of the report file, as it is.
    Logged(String),
    /// The name of the command a step of the history ran.
    Command(String),
    /// What became of a write of several files that stopped: the files it
    /// names, each without its folder.
    Pending(Vec<String>, Settle),
    /// A write of several files that stopped after some: the files it
    /// wrote and the ones it did not, each without its folder.
    Stopped(Vec<String>, Vec<String>),
}

/// The dependents of one pasted line that were not given their `dep:` back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Losses {
    /// The id they waited for.
    pub id: String,
    /// How many are gone.
    pub gone: usize,
    /// How many changed since and are on no row known.
    pub lost: usize,
    /// Those that changed since on their rows.
    pub changed: Vec<Name>,
    /// The loop that the link of one more would be on, its first task again at
    /// the end: only the first loop a message says is named.
    pub path: Vec<Name>,
    /// The others whose links would be on a loop.
    pub looped: Vec<Name>,
}

/// What became of a write that stopped between its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    /// The files it still had to write were written.
    Finished,
    /// The files changed since, so it was given up.
    Changed,
    /// A file it still had to write was not written, for another reason.
    Failed,
}

/// What an undo or a redo does with a message of the step it takes, by the
/// first clause of the message ([`Msg::role`]). The first message of each
/// task the write ran on is that task's line, which both say again when it
/// says a change ([`Role::Line`], [`Role::Redone`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A change to a task: both say it again, as a line, or as a note on
    /// the line before.
    Line,
    /// A note a step does not keep: neither says it again.
    Note,
    /// A note on the line before: a redo says it again, an undo does not.
    Redone,
    /// A note of what the files hold: each says it only as its own write
    /// finds it, never again from the step.
    Renewed,
}

impl Msg {
    /// What an undo or a redo does with the message, by its first clause:
    /// the rest tell more of it. A message with none is a line.
    #[must_use]
    pub fn role(&self) -> Role {
        self.clauses().first().map_or(Role::Line, Clause::role)
    }
}

impl Clause {
    /// What an undo or a redo does with the clause of a step.
    #[must_use]
    pub const fn role(&self) -> Role {
        match self {
            Self::Of(_, of) => of.role(),
            Self::Archived(..)
            | Self::FinishedMove(..) => Role::Redone,
            Self::IdInBoth(..)
            | Self::IdOnLinesOf(..)
            | Self::Pending(..)
            | Self::Stopped(..) => Role::Renewed,
            // a count of the tasks a step passed over
            Self::Count(Count::Tasks(
                _,
                Tasks::Passed(_) | Tasks::NotDone | Tasks::AlreadyArchived,
            ))
            | Self::Cycle(..)
            | Self::Blocked(..)
            | Self::Mismatch(..)
            | Self::Twins(..)
            | Self::IdTaken(..)
            | Self::IdLeftIn(..)
            // Only ever after the clause that says why, whose role is the
            // message's: a seed holds that one.
            | Self::Unrestored(_)
            | Self::NothingReady(_)
            | Self::Said(_)
            | Self::Hint(..)
            | Self::Tail(..)
            | Self::Way(..)
            | Self::Screen(_)
            | Self::TakesNoTasks(_)
            | Self::NoTask(_)
            | Self::Fail(_)
            | Self::Logged(_)
            | Self::Command(_) => Role::Note,
            // Only `did` says a move: a report, which a step says again as a
            // line, so no undo or redo holds a move as a note.
            Self::Moved { .. }
            | Self::Unblocked(_)
            | Self::Relinked(_)
            | Self::Followed(..)
            | Self::Count(_) => Role::Line,
        }
    }
}

impl Of {
    /// What an undo or a redo does with a clause of the task it starts
    /// with ([`Clause::role`]).
    const fn role(&self) -> Role {
        match self {
            Self::Fixed(fixed) => fixed.role(),
            Self::Started(_)
            | Self::StartedBy(..)
            | Self::Resumed(_)
            | Self::Done(..)
            | Self::Due(_)
            | Self::Waits(Waits::Now | Waits::NoLonger, ..)
            | Self::Line(_)
            | Self::Untagged(_)
            | Self::Tagged(_)
            | Self::Reset(..)
            | Self::IsId(_, false)
            | Self::IsNowId(..)
            | Self::Reopened(..)
            | Self::Prioritized(_)
            | Self::Reprioritized(..)
            | Self::Added(Added::Added | Added::Named, ..) => Role::Line,
            Self::Stopped(..) | Self::Claim(..) => Role::Redone,
            Self::StartsOn(_)
            | Self::Waits(Waits::Does | Waits::Already | Waits::DoesNot, ..)
            | Self::BlockedBy(..)
            | Self::HasNo(_)
            | Self::HasNoTerm(_)
            | Self::AlreadyHas(_)
            | Self::NotDates(_)
            | Self::NotValid(_)
            | Self::FirstCounts(_)
            | Self::IsId(_, true)
            | Self::AlreadyHasId(_)
            | Self::AlreadyIn(_)
            | Self::Pass(..)
            | Self::HasPriority(_)
            | Self::Added(Added::Found, ..)
            | Self::NextAdded(..) => Role::Note,
        }
    }
}

impl Fixed {
    /// What an undo or a redo does with these words of a task
    /// ([`Clause::role`]).
    const fn role(self) -> Role {
        match self {
            Self::Deleted
            | Self::Stopped
            | Self::DueCleared
            | Self::Deprioritized => Role::Line,
            Self::Unchanged
            | Self::AlreadyOpen
            | Self::NoDueDate
            | Self::NotArchived
            | Self::WouldBeEmpty
            | Self::NotStarted
            | Self::TargetAndAnchor
            | Self::TwoPriorities
            | Self::EditedMeanwhile
            | Self::ClaimByText
            | Self::StampByText
            | Self::IdNeverChanged
            | Self::PriorityByTag
            | Self::AlreadyGone
            | Self::IsDone
            | Self::IsArchived
            | Self::NoLongerMatches
            | Self::BadRec
            | Self::SeriesEnded
            | Self::AlreadyThere
            | Self::AlreadyAtTop
            | Self::AlreadyAtEnd
            | Self::NoPriority
            | Self::NothingChanged
            | Self::NothingToArchive
            | Self::NoDuplicates
            | Self::NewTaskWaits
            | Self::ListChanged
            | Self::EmptyTask
            | Self::NoSuchTask => Role::Note,
        }
    }
}

/// The words a message names a task by. Built from a line only, so no
/// message names a task by nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskWords(Vec<u8>);

impl TaskWords {
    /// The words that name `line`: its plain words, else its description
    /// with the tags it has (the claim tags and the stamps set aside, so
    /// the name holds through a key), else the line as written. Never
    /// empty for a line with a byte.
    pub fn of(line: &Line) -> Self {
        let mut words = line.text();
        if words.is_empty() {
            words = Self::of_tags(line);
        }
        Self(words)
    }

    /// The words of a line that has no plain ones.
    #[cold]
    fn of_tags(line: &Line) -> Vec<u8> {
        let kept = line
            .tokens()
            .filter(|t| {
                !(t.kind == Kind::Tag
                    && (is_claim_key(t.key) || t.key == b"wontdo"))
            })
            .map(|t| t.text)
            .collect::<Vec<_>>()
            .join(&b' ');
        if kept.is_empty() {
            line.raw().trim_ascii().to_vec()
        } else {
            kept
        }
    }

    /// The words as text.
    pub fn lossy(&self) -> String {
        lossy(&self.0)
    }
}

impl AsRef<[u8]> for TaskWords {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// A task that blocks another: its name and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocker(pub Name, pub TaskWords);

/// Undo or redo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// An undo.
    Undo,
    /// A redo.
    Redo,
}

/// Why `next` skipped tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// They wait for other tasks.
    Blocked,
    /// They start later.
    Later,
    /// Another holds them.
    Claimed,
}

/// What a clause says of the task it starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Of {
    /// Fixed words.
    Fixed(Fixed),
    /// It was started, by the agent named.
    Started(Option<String>),
    /// `next` started it for the actor named; its text.
    StartedBy(String, TaskWords),
    /// `next` resumed it; its text.
    Resumed(TaskWords),
    /// It starts on this date.
    StartsOn(String),
    /// It was completed, as won't do when `true`; its text.
    Done(bool, TaskWords),
    /// It is due on this date.
    Due(Date),
    /// How it waits for the tasks named; the id the `dep:` taken off
    /// named the task by, when lsty may not write it, so that no name
    /// has it (only with [`Waits::NoLonger`]).
    Waits(Waits, Vec<Name>, Option<Vec<u8>>),
    /// It lost its claim for waiting on the tasks named; whose the claim
    /// was, when not the actor's.
    Stopped(Vec<Name>, Option<Vec<u8>>),
    /// It is the actor's own and blocked by these blockers; `true` on a
    /// cycle.
    BlockedBy(Vec<Blocker>, bool),
    /// Its line as written.
    Line(Vec<u8>),
    /// It has no such tag.
    HasNo(Vec<u8>),
    /// Its text has no such term.
    HasNoTerm(Vec<u8>),
    /// The tag was taken off.
    Untagged(Vec<u8>),
    /// The tag was added.
    Tagged(Token),
    /// It had the tag already.
    AlreadyHas(Token),
    /// The tag (first) is now the other.
    Reset(Vec<u8>, Token),
    /// It has typed date tokens that are not dates, kept as typed.
    NotDates(Vec<Vec<u8>>),
    /// It has typed tokens that are not valid, kept as typed: a `rec:`
    /// among them.
    NotValid(Vec<Vec<u8>>),
    /// It has the key of each of these tags more than once: the first one
    /// counts.
    FirstCounts(Vec<First>),
    /// It is this id; `true` when it was already.
    IsId(String, bool),
    /// It is now this id, in place of one that did not find it.
    IsNowId(String, String),
    /// It has an id already, so it can't take this one.
    AlreadyHasId(String),
    /// It was reopened, as the task named when it moved, and whose claim
    /// it is back to.
    Reopened(Option<Name>, Option<Back>),
    /// It is in the file named already.
    AlreadyIn(File),
    /// A key passed it over: why, and the due date it has.
    Pass(Pass, Option<Date>),
    /// It was given this priority.
    Prioritized(Priority),
    /// Its priority went from the first to the second.
    Reprioritized(Priority, Priority),
    /// It has this priority already.
    HasPriority(Priority),
    /// It was added, or found: how, its id, its text.
    Added(Added, Option<String>, TaskWords),
    /// The next occurrence of it was added: its text, why it is due.
    NextAdded(TaskWords, String),
    /// Its claim: how it was touched, who has it, whether it is the
    /// human's now, since when it is held.
    Claim(Phrase, Holder, bool, Option<String>),
}

/// The words a clause says of its task, or, from `NothingChanged` on,
/// the words of a clause that names none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Fixed {
    Deleted,
    Stopped,
    Unchanged,
    AlreadyOpen,
    NoDueDate,
    DueCleared,
    NotArchived,
    WouldBeEmpty,
    NotStarted,
    TargetAndAnchor,
    TwoPriorities,
    EditedMeanwhile,
    ClaimByText,
    StampByText,
    IdNeverChanged,
    PriorityByTag,
    AlreadyGone,
    IsDone,
    IsArchived,
    NoLongerMatches,
    BadRec,
    SeriesEnded,
    AlreadyThere,
    AlreadyAtTop,
    AlreadyAtEnd,
    Deprioritized,
    NoPriority,
    NothingChanged,
    NothingToArchive,
    NoDuplicates,
    NewTaskWaits,
    ListChanged,
    EmptyTask,
    NoSuchTask,
}

/// How a task waits for others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Waits {
    Does,
    Now,
    Already,
    NoLonger,
    DoesNot,
}

/// Whose claim a reopened task is back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Back {
    /// The holder named.
    To(Vec<u8>),
    /// The human's again.
    YoursAgain,
    /// The human took it over.
    NowYours,
}

/// How a task a line names is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    /// It is new.
    Added,
    /// It was there.
    Found,
    /// It was there and took the id.
    Named,
}

/// How a note says the claim of a task was touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phrase {
    /// The task is claimed by the holder.
    Is,
    /// An agent took the claim over from the holder.
    TakenOver,
    /// A human's key ended the claim of the holder.
    Was,
}

/// What a count counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Count {
    /// Tasks, and what of them.
    Tasks(usize, Tasks),
    /// Tasks archived to the file.
    Archived(usize, File),
    /// Blank lines removed.
    Blanks(usize),
    /// Duplicate tasks removed.
    Duplicates(usize),
    /// Stale claims skipped.
    Stale(usize),
    /// Tasks pasted: of them moved, and how many lines they were joined
    /// from.
    Pasted(usize, usize, usize),
    /// Tasks yanked.
    Yanked(usize),
    /// A dropped step may have held text no line has.
    Dropped,
}

/// What a count of tasks says of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tasks {
    /// A key did them.
    Did(Did),
    /// A key passed them over.
    Passed(Pass),
    /// A prompt changed them (`true`) or did not.
    Changed(bool),
    /// A prompt moved them.
    Moved,
    /// Not done, so not archived.
    NotDone,
    /// Archived already.
    AlreadyArchived,
}

/// How the list on screen names a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// By its row.
    Row(usize),
    /// By its line of the todo file, which no row shows.
    Line(Nr),
    /// By its line of the done file, which no row shows.
    Done(Nr),
    /// By its id.
    Id(String),
    /// By its words, when no row shows it.
    Words(String),
    /// As the command line names it: it has no line.
    Typed(String),
}

impl Shown {
    /// Whether a command can name the task by it: a line of the todo file
    /// is no reference, and words name none.
    #[must_use]
    pub const fn typed(&self) -> bool {
        match self {
            Self::Row(_) | Self::Done(_) | Self::Id(_) | Self::Typed(_) => {
                true
            }
            Self::Line(_) | Self::Words(_) => false,
        }
    }

    /// The line `nr` of `source`, which no row shows.
    #[must_use]
    pub const fn unrowed(source: Source, nr: Nr) -> Self {
        match source {
            Source::Todo => Self::Line(nr),
            Source::Done => Self::Done(nr),
        }
    }
}

/// What a key did to tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Did {
    Done,
    WontDo,
    Started,
    Stopped,
    DueToday,
}

/// What to do about what a message says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hint {
    /// Run the call.
    Run(Call),
    /// Take the `dep:` of the first task off each of the others.
    Undep(Name, Vec<Name>),
    /// Finish what the task waits for first, or the hint after.
    Blocked(Option<Box<Self>>),
    /// Start the task first: the call that starts it.
    StartFirst(Call),
    /// Give the task, by its text, a new id: one of the lines it shares
    /// its id with.
    NewId(Name, Guard),
    /// Give the task, by its text, a new id: its own does not find it.
    RenewId(Name, Guard),
    /// Name the tasks by id.
    ById(ById),
    /// Give the priority first.
    PriorityFirst(Priority),
    /// The command's synopsis.
    Usage(&'static str),
    /// Fixed words.
    Words(Words),
    /// The person's text was kept in the file at this path.
    KeptIn(String),
    /// An undo or redo would put back the id, which another writer gave
    /// these lines.
    NowOn(String, Vec<Name>),
}

/// A command a hint gives: its verb, the tasks it names, an agent's guard
/// of each number, and the words after. Only `ops::step::step_of` builds
/// one, after asking `passing` (`tests/layering.rs` `KEPT`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    verb: Verb,
    names: Vec<Name>,
    guards: Vec<Guard>,
    given: Given,
    after: After,
}

/// The options of a call that a command a hint gives repeats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Given {
    /// `--takeover`.
    pub takeover: bool,
    /// `--archive` or `--no-archive`, the one given.
    pub archive: Option<bool>,
}

impl Call {
    /// The call `step_of` chose.
    pub(crate) const fn chosen(
        verb: Verb,
        names: Vec<Name>,
        guards: Vec<Guard>,
        after: After,
    ) -> Self {
        let given = Given {
            takeover: false,
            archive: None,
        };
        Self {
            verb,
            names,
            guards,
            given,
            after,
        }
    }

    /// The call, with the options `given` to the refused one that its
    /// command takes.
    pub(crate) const fn repeating(mut self, given: Given) -> Self {
        self.given = self.verb.takes(given);
        self
    }

    /// The command.
    pub const fn verb(&self) -> Verb {
        self.verb
    }

    /// The tasks it names.
    pub fn names(&self) -> &[Name] {
        &self.names
    }

    /// The tasks it names, for the report to place.
    pub(crate) fn names_mut(&mut self) -> &mut [Name] {
        &mut self.names
    }

    /// The text of the line of each number it names, for its `--expect`,
    /// after the names.
    pub fn guards(&self) -> &[Guard] {
        &self.guards
    }

    /// The options after the guards: those the command takes.
    pub const fn given(&self) -> Given {
        self.given
    }

    /// The words after the names, guards and options.
    pub const fn after(&self) -> After {
        self.after
    }

    /// A call with no guards, for the tests.
    #[cfg(any(test, feature = "fuzzing"))]
    pub fn test(verb: Verb, names: Vec<Name>, after: After) -> Self {
        Self {
            verb,
            names,
            guards: Vec::new(),
            given: Given::default(),
            after,
        }
    }

    /// The parts a lie changes.
    #[cfg(feature = "fuzzing")]
    pub fn parts_mut(&mut self) -> (&mut Verb, &mut Vec<Name>, &mut After) {
        (&mut self.verb, &mut self.names, &mut self.after)
    }
}

/// How a hint names tasks by id in place of their numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ById {
    /// Run the command by id, on the handle, with the text and the
    /// options it takes.
    Use(Verb, String, Guard, Given),
    /// Run the call again with the id in place of its number: the id, the
    /// command and the words after the number.
    Call(String, String, Vec<String>),
    /// The id to use for each handle: the id, then the handle.
    Each(Vec<(String, String)>),
}

/// What words follow the tasks of a command a hint names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum After {
    None,
    First,
    IgnoreBlocked,
    Priority(Priority),
}

/// The command a hint runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Verb {
    Do,
    Reopen,
    Del,
    Pri,
    Id,
    Restore,
    Start,
    Stop,
}

impl Verb {
    /// The options of `given` this command takes.
    pub const fn takes(self, given: Given) -> Given {
        match self {
            Self::Do => given,
            Self::Reopen
            | Self::Restore
            | Self::Del
            | Self::Start
            | Self::Stop => Given {
                takeover: given.takeover,
                archive: None,
            },
            Self::Pri | Self::Id => Given {
                takeover: false,
                archive: None,
            },
        }
    }

    /// The command's name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Do => "do",
            Self::Reopen => "reopen",
            Self::Del => "del",
            Self::Pri => "pri",
            Self::Id => "id",
            Self::Restore => "restore",
            Self::Start => "start",
            Self::Stop => "stop",
        }
    }
}

/// A tag a message names: its key, empty for a project or a context, and
/// its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// The key, `due` of `due:2026-01-02`.
    pub key: Vec<u8>,
    /// The text, as the line holds it.
    pub text: Vec<u8>,
}

/// A single-value key a line has more than once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct First {
    /// The tag that counts: the first of its key.
    pub tag: Token,
    /// The tag that counted before the write, when the write put `tag`
    /// before it.
    pub was: Option<Vec<u8>>,
}

/// A kind of task the list can hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hidden {
    /// Tasks with a threshold date in the future.
    Later,
    /// Tasks with open blockers.
    Blocked,
    /// Completed tasks.
    Done,
    /// Tasks in the done file.
    Archive,
}

/// A file a message names: which, and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Which file.
    pub source: Source,
    /// Its name, as shown.
    pub name: String,
}

/// Fixed words of a hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Words {
    Help,
    HelpCommands,
    Ended,
    OwnBlocked,
    Unstarted,
    Claimed,
    Takeover,
    NextWrite,
    IdEachLine,
    PrefixWord,
    StampWord,
    TagForms,
    RefForms,
    AgentIds,
    NoRefs,
    AfterId,
    OneId,
    IdKept,
    Bar,
    Dd,
    Addm,
    AddThenDo,
    AddOpenThenDo,
    AddThenStart,
    OwnerOrHuman,
    OwnerPerWorker,
    CheckFile,
    CheckTodoFile,
    CheckTodoDir,
    CheckDefaultFile,
    NoTodoFound,
}

/// What only the list on screen says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Fixed words.
    Notice(Notice),
    /// The file named is locked by another writer.
    Busy(String),
    /// The one archived task, by its row or its words, can't take the key;
    /// `x` does.
    Archived(Shown, Reach),
    /// The one done task can't take the key; `x` does.
    Closed(Shown, Reach),
    /// Every task is done, and can't take the key; `x` does.
    AllDone(Reach),
    /// The archived task has no id for a `dep:`; `x` comes first.
    NoId(Shown, Reach),
    /// The archived task's id, not one lsty may write, finds no task for
    /// a `dep:`; `x` comes first.
    IdFindsNone(Shown, Reach),
    /// Reopening would leave the tasks named empty; `dd` deletes them.
    Emptied(Vec<Shown>, Reach),
    /// The view is sorted by this field; `:sort manual` ends that, after
    /// its keys.
    Sorted(String, Before),
    /// What was opened.
    Opened(String),
    /// A setting was set, and saved to the path when it was.
    Set(String, Option<String>),
    /// The task a step would name is not shown, and the steps that show it.
    Hidden(Show),
    /// The steps that show the twin, so named, no row shows.
    Shows(Show, Shown),
    /// The command that gives the twin, so named, a new id, after its keys.
    NewId(Shown, Before),
    /// The command that gives the task, so named, a new id, after its keys:
    /// its own finds none.
    RenewId(Shown, Before),
    /// A theme was chosen, and saved to the path when it was.
    Theme(String, Option<String>),
    /// The task stopped matching the view: it hides soon.
    Sticky,
    /// The task has this many links, none of them the one asked for.
    Links(usize),
    /// What failed, and why.
    Failed(Failed, Fail),
    /// A warning of a file read: its source, its words, and which of how
    /// many it is when there are several.
    Warning(SetIn, Msg, Option<(usize, usize)>),
    /// The saved filter named, before why it is left out.
    Filter(String),
    /// An option as `:set NAME?` shows it, as `:set` takes it back.
    Value(String),
}

/// The keys that lead from where a message is read to where the command or
/// the key it names runs as printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Before {
    /// So many `<Esc>`.
    Esc(usize),
    /// `<Esc>gv`: the `:` line and VISUAL end, and the selection is back.
    EscGv,
    /// `<C-g>`: the field closes, and its text is dropped.
    Discard,
}

impl Default for Before {
    fn default() -> Self {
        Self::Esc(0)
    }
}

/// How the step of a key is said of the tasks a message names: a key acts
/// on the selection or the cursor's task, whichever tasks those are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// After these keys the key acts on exactly those tasks.
    Key(Before),
    /// It would act on others: the command of the key, after these keys, on
    /// the numbers of the rows the tasks have.
    Rows(Before, Vec<usize>),
    /// One of the tasks has no row, so no step is said.
    Away,
}

/// The steps that show a task no row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Show {
    keys: Before,
    gc: bool,
    switches: Vec<Hidden>,
}

impl Show {
    /// `gc` when `gc` or when no switch is named, so there is always a
    /// step; then each of `switches`, all after `keys`.
    #[must_use]
    pub const fn new(keys: Before, gc: bool, switches: Vec<Hidden>) -> Self {
        let gc = gc || switches.is_empty();
        Self { keys, gc, switches }
    }

    /// The keys that come first: an open line or field and VISUAL take
    /// neither `gc` nor a switch.
    #[must_use]
    pub const fn keys(&self) -> Before {
        self.keys
    }

    /// Whether `gc` is a step.
    #[must_use]
    pub const fn gc(&self) -> bool {
        self.gc
    }

    /// The switches to press.
    #[must_use]
    pub fn switches(&self) -> &[Hidden] {
        &self.switches
    }
}

/// What failed on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Opening the path or link.
    Open(String),
    /// Saving the theme.
    SaveTheme,
    /// Saving the session's state.
    SaveSession,
    /// Saving the settings of these keys.
    Save(String),
    /// The editor.
    Editor,
    /// Watching the file named.
    Watch(String),
}

/// Fixed words of the list on screen, and of `show`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Notice {
    Refused,
    DepRefused,
    Gone,
    DueToday,
    SomeDone,
    SomeArchived,
    PutBack,
    NoLink,
    NoLastVisual,
    VisualNotShown,
    NoJumpBack,
    NoUndo,
    NoRedo,
    NoFilters,
    FiltersCleared,
    Unreadable,
    Discarded,
    Alike,
    NoTags,
    NoBox,
    CopiedInstead,
    Cycle,
    NoPrerequisite,
    NothingMatches,
    TooSmall,
}

/// What the status line says of the files or of a new task, worded on the
/// spot and never a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// The file named went from its folder.
    Deleted(String),
    /// The file named is locked: the list is the last one read.
    LastRead(String),
    /// This many sync conflict copies are beside the files.
    Copies(usize),
    /// The new task will make the task named wait: the start of its
    /// text, cut to fit the status line by the screen that shows it.
    Blocks(String),
}

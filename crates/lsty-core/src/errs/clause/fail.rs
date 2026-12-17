//! Why a call failed, as data: each refusal by its kind, with the values
//! it gives. [`super::super::words`] turns it into text.

use std::{fmt, io, path::PathBuf};

use crate::priority::Priority;

/// The step that chose the todo file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundBy {
    /// An explicit path.
    File,
    /// `$TODO_FILE`.
    TodoFile,
    /// A `todo.txt` on the way up from the current folder.
    WalkUp,
    /// `$TODO_DIR/todo.txt`.
    TodoDir,
    /// `default_file` of the config.
    DefaultFile,
    /// `todo.txt` where a new list belongs.
    Fallback,
}

impl FoundBy {
    /// The name reported to the user: `--file`, `TODO_FILE`, `walk-up`,
    /// `TODO_DIR`, `default_file` or `fallback`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::File => "--file",
            Self::TodoFile => "TODO_FILE",
            Self::WalkUp => "walk-up",
            Self::TodoDir => "TODO_DIR",
            Self::DefaultFile => "default_file",
            Self::Fallback => "fallback",
        }
    }
}

impl fmt::Display for FoundBy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The words of an `io::Error` that carries no failure of lsty's: the
/// system's, or those of a library under lsty. Only [`Fail::of`] makes
/// one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Why(String);

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Fail {
    /// What `err` says: the failure of lsty's it carries, or its own words
    /// without Rust's ` (os error N)` and with a lower-case first letter.
    #[must_use]
    pub fn of(err: &io::Error) -> Self {
        let carried = err.get_ref().and_then(|e| e.downcast_ref::<Self>());
        if let Some(carried) = carried {
            return carried.clone();
        }
        let full = err.to_string();
        let text = err
            .raw_os_error()
            .and_then(|n| full.strip_suffix(&format!(" (os error {n})")))
            .unwrap_or(&full);
        let mut chars = text.chars();
        Self::System(Why(chars.next().map_or_else(String::new, |first| {
            first.to_lowercase().chain(chars).collect()
        })))
    }

    /// What failed, by its name as written, then why.
    #[must_use]
    pub fn at(what: impl Into<String>, why: impl Into<Self>) -> Self {
        Self::At(what.into(), Box::new(why.into()))
    }

    /// The entry `key` of `section`, then why.
    #[must_use]
    pub fn entry(section: Section, key: &str, why: impl Into<Self>) -> Self {
        Self::Entry(section, key.to_owned(), Box::new(why.into()))
    }
}

impl From<&io::Error> for Box<Fail> {
    fn from(err: &io::Error) -> Self {
        Self::new(Fail::of(err))
    }
}

/// The step of a file operation that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each is the word it is written as")]
pub enum Op {
    Open,
    Read,
    Write,
    Resolve,
    Lstat,
    Sync,
    Readdirent,
    Remove,
    Rename,
    Chmod,
    Lock,
    Unlock,
}

/// Reading or writing the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Reading it.
    Read,
    /// Writing it.
    Write,
}

/// What a line of text may not hold a break in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A task.
    Task,
    /// A tag.
    Tag,
    /// A term.
    Term,
}

/// What is wrong with a term of a filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each says what it is named")]
pub enum Filter {
    QuoteNotClosed,
    EmptyName,
    TextAfterName,
    BadEscape,
    NegatesNothing,
    EmptyAlternative,
    NamesNothing,
    NegatesInsideAlternative,
    QuoteInsideWord,
    EmptyPhrase,
    TextAfterPhrase,
    NotAState,
    NotAPriority,
    NoDateAfterOperator,
    NotADate,
}

/// A word of a filter that reads as an operator but is a plain word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each is the word")]
pub enum Operator {
    Not,
    Or,
    And,
}

/// A failed file's path, and the system call's when it is given.
type IoPaths = (PathBuf, Option<(Op, PathBuf)>);

/// Why a call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// The words of an `io::Error` that carries no failure of lsty's.
    System(Why),
    /// Why a value was refused, then the forms it may take.
    Accepts(Box<Self>, Vec<Accepted>),
    /// A file operation on a path failed, as the system call under it
    /// did when it is given, then why.
    Io(Op, Box<IoPaths>, Box<Self>),
    /// The rename of a file onto another failed, and why.
    Rename(PathBuf, PathBuf, Box<Self>),
    /// What failed, by its name as written, then why.
    At(String, Box<Self>),
    /// The option of lsty's command line, then why.
    Flag(String, Box<Self>),
    /// The file, then why.
    In(PathBuf, Box<Self>),
    /// The line of a file, then why.
    OnLine(usize, Box<Self>),
    /// An entry of a table of `config.toml`, then why.
    Entry(Section, String, Box<Self>),
    /// What the TOML parser says of a file.
    Toml(String),
    /// Why a line of todo.sh's config file is not read, then the line.
    Shell(Shell, String),
    /// A colon-line command refused a value, and why.
    Line(String, Box<Self>),
    /// The file is locked by another writer.
    Busy(String),
    /// The wait was called off.
    Canceled,
    /// The folder of a path is not there.
    FolderGone(PathBuf),
    /// The thread that takes a lock was lost.
    LockThread,
    /// `open` with the wrong arguments.
    OpenArgs,
    /// The task has no link.
    NoLink(String),
    /// The task has several links: they are listed.
    Links(String, Vec<String>),
    /// A link number outside the links: as typed, and how many there are.
    LinkRange(String, usize),
    /// `wait` on a reference that is not an id.
    WaitById(String),
    /// No task changed within the time given.
    NoChange(String),
    /// The terminal failed, and why.
    Terminal(Box<Self>),
    /// A reload failed, and why.
    Reload(Box<Self>),
    /// A program, a file or the clipboard of the system failed.
    Sys(Sys),
    /// A write refused the tasks it was given.
    Refusal(Refusal),
    /// A value is not of the form it takes.
    Invalid(Invalid),
    /// The command line of lsty is not one it takes.
    Usage(Usage),
    /// A command typed in the TUI, or a key it binds, is not one it takes.
    Tui(Tui),
}

/// Why a line of todo.sh's config file, which is shell, is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Shell {
    /// The text that cannot be worked out.
    WorkOut(String),
    /// The variable's name.
    NotSet(String),
    NoHome,
    Backslash,
    Quote,
    Command,
    TextAfter,
    NotAssignment,
    HereDocument,
    GoesOn,
}

/// A table of `config.toml` whose entries are named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each is the table")]
pub enum Section {
    Hints,
    Filters,
}

/// Each group of failures is a failure, and a message of one clause.
macro_rules! groups {
    ($($group:ident),*) => {$(
        impl From<$group> for Fail {
            fn from(failed: $group) -> Self {
                Self::$group(failed)
            }
        }

        impl From<$group> for super::super::Msg {
            fn from(failed: $group) -> Self {
                Fail::$group(failed).into()
            }
        }
    )*};
}

groups!(Sys, Refusal, Invalid, Usage, Tui);

/// A program, a file or the clipboard of the system failed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Sys {
    NoClipboard(Access),
    /// Reading or writing, the program, and why it failed.
    Clipboard(Access, String, Box<Fail>),
    /// A bare program name on no folder of the search path.
    NotOnPath(Vec<u8>),
    /// A bare program name found through a relative folder.
    FoundRelative(Vec<u8>),
    ForkExec(PathBuf, Box<Fail>),
    Exited(i32),
    /// The signal, and whether it left a core.
    Signal(String, bool),
    TimedOut,
    OutputLost,
    NoOutput,
    NoEditor,
    NoDisplay,
    NoPager,
    /// The editor, and why it failed.
    Editor(String, Box<Fail>),
    Open(PathBuf, Box<Fail>),
    /// The path the step chose, and the step.
    NoFile(PathBuf, FoundBy),
    IsFolder(PathBuf),
    NoFolder(PathBuf),
    LinkLoop(PathBuf),
    NotFound(PathBuf),
    NotThere(PathBuf),
    Executable(PathBuf),
    RandomBytes(Box<Fail>),
    /// The variable, the file it names, the path.
    SameFile(String, String, PathBuf),
    ReadEdited(PathBuf, Box<Fail>),
    /// The device, and why.
    WriteOutput(String, Box<Fail>),
    /// A path that cannot be resolved.
    Unresolved,
    /// A link, or not a folder (`true`) or a file.
    LinkOrNot(bool),
    /// The system's watch of the folder, when one is named, failed.
    Watch(Option<PathBuf>, Box<Fail>),
    WatchNotFound,
    WatchConfig,
    /// A sync conflict copy, by its name.
    ConflictCopy(String),
}

/// A write refused the tasks it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Refusal {
    /// The command.
    NeedsText(String),
    AddedAlone,
    SharedId,
    /// The priority the text has.
    HasPriority(Priority),
    /// The id typed in the text, and the one given.
    TwoIds(String, String),
    AgentKey(String),
    /// The task as typed, and the id.
    CantGiveId(String, String),
    AgentName,
    EmptyAgentName,
    AgentNameNotUtf8,
    WhoActs,
    StartNeedsIdentity,
    /// The reference, and the text expected of it.
    NoTaskExpected(String, Vec<u8>),
    OneTaskId,
    IdsOneFileAtATime,
    AgentIds,
    NoFreeId,
    BadId,
    OneLine(Piece),
    NewDone,
    NewLineDone,
    NewLinePriority(Priority),
    EmptyTask,
    NothingToPaste,
    OutsideYears,
}

/// A form a value may take, as a refusal of the value lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Accepted {
    DayWords,
    Weekday,
    Offset,
    Date,
    Duration,
    Id,
    Recurrence,
    /// An instant `LSTY_NOW` can stand for.
    Instant,
    /// A date `LSTY_TODAY` can stand for.
    Noon,
    /// An instant whose local date can be told.
    LocalDate,
    /// `YYYY-MM-DDTHHMMZ`.
    Stamp,
    /// `YYYY-MM-DD`.
    Day,
}

/// A value is not of the form it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Invalid {
    /// The field.
    BelowOne(String),
    NotAReference(String),
    NotAnId(String),
    NotARecurrence(String),
    NotATag(String),
    /// The field, the form, the value.
    NotOfForm(String, Accepted, String),
    /// The field, the value.
    OutOfRange(String, String),
    NotADuration(String),
    NotADate(String),
    NotALetter(String),
    /// The term, and what is wrong with it.
    Filter(String, Filter),
    OperatorWord(String, Operator),
    ExpectedString,
    ExpectedBool,
    ExpectedInteger,
    ExpectedList,
    ExpectedTable,
    /// The number, the least, the most.
    OutOfBounds(i64, u64, Option<u64>),
    /// The value, the names.
    NotOneOf(String, Vec<String>),
    NotOneLetter(String),
    NotADurationSuchAs(String),
    UnknownValue(String),
    UnknownSetting(String),
    /// An option only the home config sets.
    HomeOnly,
    /// The old name of an option or action, and its new name.
    Renamed(String, &'static str),
    Utf8Byte(u8),
    /// The number as written, and whether it is a float.
    NumberRange(String, bool),
    NotUtf8,
    /// A todo.sh flag that is neither `0` nor `1`, as set.
    NotFlag(String),
    /// A todo.sh level that is not an integer, as set.
    NotLevel(String),
    NotToml,
    WrongType,
    /// The key.
    TableNotValue(String),
    UnknownSlot(String),
    /// The value as written.
    BadColour(String),
    UnknownKey(String),
}

/// Where a value was set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetIn {
    /// The environment.
    Env,
    /// A file, by its name as shown.
    File(String),
    /// The config file of todo.sh, at the line.
    Config(String, usize),
}

/// The command line of lsty is not one it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Usage {
    NoTui,
    TuiOneFile,
    NotUtf8Argument(Vec<u8>),
    /// The command.
    NeedsTerminal(String),
    TuiNeedsTerminal,
    AgentsById,
    OnlySelected,
    ExpectNeedsText,
    /// The count of `--expect`, then of line references.
    ExpectCount(usize, usize),
    AgentNoCommand,
    NeedsAction,
    NotInTui(String),
    MissingCommand,
    UnknownCommand(String),
    AgentsByAnchor,
    PositionOrAnchor,
    PrintIdNeedsStart,
    /// `-n`, and where it was set when not on the command line.
    NoN(Option<SetIn>),
    UnknownOption(String),
    NeedsFile,
    TakesNoValue(String),
    NeedsValue(String),
    GivenTwice(String),
    /// The command, the option.
    DoesNotTake(String, String),
    NotTogether(String, String),
    MissingArgument,
    TooManyArguments,
    /// The command.
    OneReference(String),
    DelNeedsTerm,
}

/// A command typed in the TUI, or a key it binds, is not one it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the words say each")]
pub enum Tui {
    BadKey(String),
    KeyStartsWithDigit(String),
    /// As typed, and the key's name.
    KeyLetters(String, String),
    TakesNoArguments(String),
    /// The name, and the commands it matches.
    AmbiguousLine(String, Vec<String>),
    UnclosedQuote,
    SortOneField,
    ThemeOneName,
    SetNeedsOption,
    NotAList(String),
    TakesAValue(String),
    TakesAList(String),
    NoTheme(String),
    NotAtRunTime(String),
    NotAccepted,
    NoFilter(String),
    NotOneKey(String),
    /// The mode as written, when the words name it.
    UnknownMode(Option<String>),
    UnknownAction(String),
    ExpectedKeys,
    /// The mode's name, then why.
    InMode(&'static str, Box<Fail>),
    /// The action's name, then why.
    Bound(&'static str, Box<Fail>),
    /// The key as written, the action that had it, the one that wins.
    BoundTwice(String, &'static str, &'static str),
    /// The key as written, and the one that hides it.
    HiddenBy(String, String),
}

//! The error type and the code table.

use std::{
    collections::BTreeMap, fmt, io, num::NonZeroU32,
    os::unix::ffi::OsStrExt as _, path::Path,
};

mod clause;
#[cfg(any(test, feature = "fuzzing"))]
pub mod fuzzing;
mod id;
mod quote;
mod quote_table;
mod said;
mod words;

pub use clause::{
    Accepted, Access, Added, After, Back, Blocker, ById, Clause, Count, Did,
    Fail, Failed, File, Filter, First, Fixed, FoundBy, Hidden, Hint, Invalid,
    Notice, Of, Op, Operator, Pass, Phrase, Piece, Refusal, Role, Screen,
    Section, SetIn, Shell, Shown, Skip, Status, Sys, Tasks, Token, Tui, Usage,
    Verb, Waits, Way, Why, Words,
};
pub(crate) use id::ID_ALPHABET;
pub use id::{FoundId, Id};
pub use quote::{quote, shell_word, shown};
pub(crate) use said::{LineRef, Staged};
pub use said::{Lsty, Msg, Name, Place, render_all};
pub use words::{LIST_CHANGED, counted, pass_words};

#[cfg(test)]
mod id_tests;
#[cfg(test)]
mod quote_tests;

/// `path` as text, as [`lossy`] reads its bytes.
pub fn lossy_path(path: impl AsRef<Path>) -> String {
    lossy(path.as_ref().as_os_str().as_bytes())
}

/// `bytes` as text, with one U+FFFD for each byte that is not part of a
/// valid UTF-8 sequence.
pub fn lossy(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(chunk.invalid().iter().map(|_| '\u{fffd}'));
    }
    out
}

/// Collapses every run of whitespace to one space and trims both ends; a
/// byte that is not UTF-8 is part of a word.
pub(crate) fn squash_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut spaced = Vec::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            let c = if c.is_whitespace() { ' ' } else { c };
            spaced.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        spaced.extend_from_slice(chunk.invalid());
    }
    let words: Vec<&[u8]> = spaced
        .split(|b| *b == b' ')
        .filter(|w| !w.is_empty())
        .collect();
    words.join(&b' ')
}

/// Exit code of an I/O or internal error.
pub const EXIT_IO: u8 = 1;
/// Exit code of a wrong call.
pub const EXIT_USAGE: u8 = 2;
/// Exit code when the list disagrees with the call.
pub const EXIT_CONFLICT: u8 = 3;
/// Exit code of a lock timeout.
pub const EXIT_LOCK_TIMEOUT: u8 = 4;
/// Exit code of a wait that ran out of time.
pub const EXIT_TIMEOUT: u8 = 5;

/// The hint of a usage error that has no synopsis to give.
pub fn help_hint() -> Msg {
    Words::Help.into()
}

/// A stable error code, written as `error.code` in the JSON envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// The call is malformed.
    Usage,
    /// The command name is not known.
    UnknownCommand,
    /// An option or argument has a value outside the accepted forms.
    InvalidValue,
    /// The command needs a terminal and has none.
    NoTty,
    /// The write needs an identity and has none.
    NoIdentity,
    /// No todo file was found.
    NoFile,
    /// The reference names no task.
    NoTask,
    /// `--expect` does not match the task's text.
    ExpectMismatch,
    /// The task has an open prerequisite.
    Blocked,
    /// The change would create a dependency cycle.
    Cycle,
    /// Another actor is working on the task.
    Claimed,
    /// The task is in a state the command does not accept.
    WrongState,
    /// The id is already used by another task.
    IdTaken,
    /// The id is held by more than one task.
    Ambiguous,
    /// The file changed while it was being edited.
    EditConflict,
    /// The lock was not acquired in time.
    LockTimeout,
    /// A wait ran out of time.
    Timeout,
    /// An I/O or internal error.
    Io,
}

impl Code {
    /// Every code, in table order.
    pub const ALL: [Self; 18] = [
        Self::Usage,
        Self::UnknownCommand,
        Self::InvalidValue,
        Self::NoTty,
        Self::NoIdentity,
        Self::NoFile,
        Self::NoTask,
        Self::ExpectMismatch,
        Self::Blocked,
        Self::Cycle,
        Self::Claimed,
        Self::WrongState,
        Self::IdTaken,
        Self::Ambiguous,
        Self::EditConflict,
        Self::LockTimeout,
        Self::Timeout,
        Self::Io,
    ];

    /// The code as written in output, such as `unknown_command`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::UnknownCommand => "unknown_command",
            Self::InvalidValue => "invalid_value",
            Self::NoTty => "no_tty",
            Self::NoIdentity => "no_identity",
            Self::NoFile => "no_file",
            Self::NoTask => "no_task",
            Self::ExpectMismatch => "expect_mismatch",
            Self::Blocked => "blocked",
            Self::Cycle => "cycle",
            Self::Claimed => "claimed",
            Self::WrongState => "wrong_state",
            Self::IdTaken => "id_taken",
            Self::Ambiguous => "ambiguous",
            Self::EditConflict => "edit_conflict",
            Self::LockTimeout => "lock_timeout",
            Self::Timeout => "timeout",
            Self::Io => "io",
        }
    }

    /// The process exit code for this error.
    pub const fn exit(self) -> u8 {
        match self {
            Self::Usage
            | Self::UnknownCommand
            | Self::InvalidValue
            | Self::NoTty
            | Self::NoIdentity
            | Self::NoFile => EXIT_USAGE,
            Self::NoTask
            | Self::ExpectMismatch
            | Self::Blocked
            | Self::Cycle
            | Self::Claimed
            | Self::WrongState
            | Self::IdTaken
            | Self::Ambiguous
            | Self::EditConflict => EXIT_CONFLICT,
            Self::LockTimeout => EXIT_LOCK_TIMEOUT,
            Self::Timeout => EXIT_TIMEOUT,
            Self::Io => EXIT_IO,
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A task number: the 1-based physical line number in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Nr(NonZeroU32);

impl Nr {
    /// The NR of line `n`, or `None` for 0.
    pub fn new(n: u32) -> Option<Self> {
        NonZeroU32::new(n).map(Self)
    }

    /// The line number.
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The NR of the line at 0-based `index`, or `None` when it does not
    /// fit.
    pub fn from_index(index: usize) -> Option<Self> {
        let n = u32::try_from(index).ok()?.checked_add(1)?;
        Self::new(n)
    }

    /// The 0-based position of the line: its number minus one.
    pub fn index(self) -> usize {
        self.0.get() as usize - 1
    }
}

impl fmt::Display for Nr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The file a task lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// The todo file.
    Todo,
    /// The done file.
    Done,
}

impl Source {
    /// `todo` for the todo file, `done` for the done file.
    pub fn pick<T>(self, todo: T, done: T) -> T {
        match self {
            Self::Todo => todo,
            Self::Done => done,
        }
    }

    /// The source as written in output: `todo` or `done`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Done => "done",
        }
    }

    /// How a line number of this file is written in a reference and in
    /// messages: the number, with `done:` before a number of the done
    /// file.
    pub fn numbered(self, nr: impl fmt::Display) -> String {
        format!("{}{nr}", self.prefix())
    }

    /// What goes before a line number of this file: `done:` for the
    /// done file, nothing for the todo file.
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Todo => "",
            Self::Done => "done:",
        }
    }
}

/// A line of one of the two files: its source and its NR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct At {
    /// The file the line is in.
    pub source: Source,
    /// The line's number in that file.
    pub nr: Nr,
}

/// A reference to a task, written `{"nr", "source", "id"}` in JSON.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ref {
    /// The task's line number in its file.
    pub nr: Nr,
    /// The file the task lives in.
    pub source: Source,
    /// The task's `id:` when typing it finds that very task, as the list
    /// was read; none otherwise, even when the error is about that id.
    pub id: Option<String>,
}

/// The value of an extra field of an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    /// JSON `null`.
    Null,
    /// A number.
    Int(i64),
    /// A string.
    Str(String),
    /// A list of strings.
    Strs(Vec<String>),
    /// A reference to a task.
    Ref(Ref),
    /// A list of references to tasks.
    Refs(Vec<Ref>),
}

/// An lsty error: a code, a human message and the details of the code.
///
/// The fields live behind one box so that `Result<T, Error>` stays small.
#[derive(Debug)]
pub struct Error(Box<Inner>);

/// What an error is about: a task, or a line that has none. One at
/// most.
#[derive(Debug)]
enum About {
    Task(Ref),
    Line(i64, Source),
}

#[derive(Debug)]
struct Inner {
    code: Code,
    message: String,
    /// The message as data.
    said: Msg,
    /// The hint as data, for a caller that words commands its own way.
    hinted: Option<Msg>,
    multiline: bool,
    about: Option<About>,
    fields: BTreeMap<&'static str, Field>,
    source: Option<io::Error>,
}

/// A result whose error is an lsty [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// An `invalid_value` error for the rejected `value`: the `problem`,
    /// then the forms the caller `accepted`.
    pub fn invalid_value(
        problem: Fail,
        value: &str,
        accepted: &[Accepted],
    ) -> Self {
        let named: Vec<_> = accepted.iter().map(|a| a.words()).collect();
        let said = Fail::Accepts(problem.into(), accepted.to_vec());
        Self::invalid_named(said, value, &named)
    }

    /// An `invalid_value` error whose message is whole: it names the
    /// forms it `accepted` in its own words, or they are a grammar that
    /// only the JSON lists.
    pub fn invalid_named(
        said: impl Into<Msg>,
        value: &str,
        accepted: &[&str],
    ) -> Self {
        let accepted = accepted.iter().map(|s| (*s).to_owned()).collect();
        Self::new(Code::InvalidValue, said)
            .with_field("value", Field::Str(value.to_owned()))
            .with_field("accepted", Field::Strs(accepted))
    }

    /// An error with `code` that says `said`.
    pub fn new(code: Code, said: impl Into<Msg>) -> Self {
        let said = said.into();
        Self(Box::new(Inner {
            code,
            message: said.text(),
            said,
            hinted: None,
            multiline: false,
            about: None,
            fields: BTreeMap::new(),
            source: None,
        }))
    }

    /// The message as data.
    pub fn said(&self) -> &Msg {
        &self.0.said
    }

    /// Sets the hint printed after the message. An empty hint is no hint.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<Msg>) -> Self {
        let hint = hint.into();
        self.0.hinted = Some(hint).filter(|h| !h.cli().is_empty());
        self
    }

    /// Marks the message as several lines of lsty's own, which a person
    /// is shown one by one. Text from outside that is in the message
    /// must hold no line break.
    #[must_use]
    pub const fn with_lines(mut self) -> Self {
        self.0.multiline = true;
        self
    }

    /// Whether the message is several lines of lsty's own.
    pub const fn is_multiline(&self) -> bool {
        self.0.multiline
    }

    /// Sets the task the error is about.
    #[must_use]
    pub fn with_task(mut self, task: Ref) -> Self {
        self.0.about = Some(About::Task(task));
        self
    }

    /// Sets the place of a line that has no task (replacing any task),
    /// written where the task goes with a null `id`. Unlike a [`Ref`],
    /// the number can be any integer: a reference may name line 0 or a
    /// line beyond any file.
    #[must_use]
    pub(crate) fn with_place(mut self, nr: i64, source: Source) -> Self {
        self.0.about = Some(About::Line(nr, source));
        self
    }

    /// Sets an extra field of the code's row in the table.
    #[must_use]
    pub fn with_field(mut self, key: &'static str, value: Field) -> Self {
        self.0.fields.insert(key, value);
        self
    }

    /// The error's code.
    pub fn code(&self) -> Code {
        self.0.code
    }

    /// The process exit code for this error.
    pub fn exit(&self) -> u8 {
        self.0.code.exit()
    }

    /// The human message.
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// The hint, if there is one, with each command it gives started by
    /// `lsty`.
    pub fn hint(&self, lsty: &Lsty) -> Option<String> {
        let hint = self.0.hinted.as_ref();
        hint.map(|m| lossy(&m.render(Name::cli, lsty, false)))
    }

    /// The hint, if there is one, as data: the tasks and commands it names
    /// are written by the caller.
    pub fn hint_said(&self) -> Option<&Msg> {
        self.0.hinted.as_ref()
    }

    /// The tasks the message and the hint name, to change.
    pub(crate) fn names_mut(&mut self) -> impl Iterator<Item = &mut Name> {
        let Inner { said, hinted, .. } = &mut *self.0;
        std::iter::once(said).chain(hinted).flat_map(Msg::names_mut)
    }

    /// The task the error is about, if any.
    pub fn task(&self) -> Option<&Ref> {
        match self.0.about.as_ref() {
            Some(About::Task(task)) => Some(task),
            Some(About::Line(..)) | None => None,
        }
    }

    /// The place of a line that has no task, if one was set.
    pub fn place(&self) -> Option<(i64, Source)> {
        match self.0.about {
            Some(About::Line(nr, source)) => Some((nr, source)),
            Some(About::Task(_)) | None => None,
        }
    }

    /// The extra field `key`, if the error has one.
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.0.fields.get(key)
    }

    /// The text of the extra field `key`, if it is a string.
    pub fn text(&self, key: &str) -> Option<&str> {
        if let Field::Str(s) = self.field(key)? {
            Some(s)
        } else {
            None
        }
    }

    /// The extra fields, in key order.
    pub fn fields(&self) -> impl Iterator<Item = (&'static str, &Field)> {
        self.0.fields.iter().map(|(key, value)| (*key, value))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.message)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0
            .source
            .as_ref()
            .map(|e| e as &(dyn std::error::Error + 'static))
    }
}

/// An `io` error for `op` on `path`, worded
/// `open /x/todo.txt: no such file or directory`.
pub fn io(op: Op, path: &Path, err: io::Error) -> Error {
    let at = Box::new((path.to_owned(), None));
    with_source(Fail::Io(op, at, (&err).into()), err)
}

/// An `io` error with two layers, worded
/// `read /x/todo.txt: open /x/todo.txt: permission denied`: the step
/// `op path` that failed, and the system call `inner_op inner_path` under
/// it.
pub(crate) fn io_at(
    (op, path): (Op, &Path),
    (inner_op, inner_path): (Op, &Path),
    err: io::Error,
) -> Error {
    let at =
        Box::new((path.to_owned(), Some((inner_op, inner_path.to_owned()))));
    with_source(Fail::Io(op, at, (&err).into()), err)
}

/// An `io` error for a failed rename of `from` to `to`, worded
/// `rename a: rename a b: file exists`.
pub(crate) fn io_rename(from: &Path, to: &Path, err: io::Error) -> Error {
    let failed = Fail::Rename(from.to_owned(), to.to_owned(), (&err).into());
    with_source(failed, err)
}

fn with_source(failed: Fail, err: io::Error) -> Error {
    let mut e = Error::new(Code::Io, failed);
    e.0.source = Some(err);
    e
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        with_source(Fail::of(&err), err)
    }
}

#[cfg(test)]
mod tests {
    use rustix::io::Errno;

    use super::*;

    #[test]
    fn names_are_written_as_the_json_does() {
        for code in Code::ALL {
            assert_eq!(code.to_string(), code.as_str());
        }
        assert_eq!(Source::Todo.as_str(), "todo");
        assert_eq!(Source::Done.as_str(), "done");
    }

    #[test]
    fn line_numbers_are_written_with_the_file() {
        assert_eq!(Source::Todo.numbered(7), "7");
        assert_eq!(Source::Done.numbered(7), "done:7");
        assert_eq!(
            Source::Done.numbered(format_args!("{:03}", 7)),
            "done:007"
        );
    }

    #[test]
    fn the_code_table() {
        let rows = [
            (Code::Usage, "usage", 2),
            (Code::UnknownCommand, "unknown_command", 2),
            (Code::InvalidValue, "invalid_value", 2),
            (Code::NoTty, "no_tty", 2),
            (Code::NoIdentity, "no_identity", 2),
            (Code::NoFile, "no_file", 2),
            (Code::NoTask, "no_task", 3),
            (Code::ExpectMismatch, "expect_mismatch", 3),
            (Code::Blocked, "blocked", 3),
            (Code::Cycle, "cycle", 3),
            (Code::Claimed, "claimed", 3),
            (Code::WrongState, "wrong_state", 3),
            (Code::IdTaken, "id_taken", 3),
            (Code::Ambiguous, "ambiguous", 3),
            (Code::EditConflict, "edit_conflict", 3),
            (Code::LockTimeout, "lock_timeout", 4),
            (Code::Timeout, "timeout", 5),
            (Code::Io, "io", 1),
        ];
        assert_eq!(rows.map(|r| r.0), Code::ALL);
        for (i, (code, name, exit)) in rows.into_iter().enumerate() {
            assert_eq!(code as usize, i, "{code}");
            assert_eq!(code.as_str(), name);
            assert_eq!(code.exit(), exit, "{code}");
        }
    }

    #[test]
    fn two_layer_io_errors() {
        let err = io::Error::from(Errno::ACCESS);
        let t = Path::new("/x/t.txt");
        let at = io_at((Op::Read, t), (Op::Open, t), err);
        assert_eq!(
            at.message(),
            "read /x/t.txt: open /x/t.txt: permission denied"
        );
        assert_eq!(at.code(), Code::Io);
        assert!(std::error::Error::source(&at).is_some());
        let err = io::Error::from(Errno::EXIST);
        let rn = io_rename(Path::new("/x/.t"), Path::new("/x/t"), err);
        assert_eq!(
            rn.message(),
            "rename /x/.t: rename /x/.t /x/t: file exists"
        );
    }

    #[test]
    fn plain_io_error() {
        let err = Error::from(io::Error::other("disk on fire"));
        assert_eq!(err.code(), Code::Io);
        assert_eq!(err.exit(), 1);
        assert_eq!(err.message(), "disk on fire");
        // A failure of lsty's own that an `io::Error` carries stays typed.
        let err = Error::from(io::Error::other(Fail::LockThread));
        assert_eq!(err.said().clauses(), [Clause::Fail(Fail::LockThread)]);
    }

    #[test]
    fn io_error_names_the_operation_and_the_path() {
        let err = io(
            Op::Open,
            Path::new("/x/todo.txt"),
            io::Error::from(Errno::NOENT),
        );
        assert_eq!(
            err.message(),
            "open /x/todo.txt: no such file or directory"
        );
        assert!(std::error::Error::source(&err).is_some());
    }

    #[test]
    fn builder() {
        let task = Ref {
            nr: Nr::new(5).unwrap(),
            source: Source::Todo,
            id: Some("k3f9".to_owned()),
        };
        let said = Fail::of(&io::Error::other("5 is claimed by agent2"));
        let err = Error::new(Code::Claimed, said)
            .with_hint(Words::Takeover)
            .with_task(task.clone())
            .with_field("started", Field::Str("2026-09-29T0900Z".to_owned()))
            .with_field("owner", Field::Str("agent2".to_owned()));
        assert_eq!(err.exit(), 3);
        assert_eq!(err.hint(&Lsty::CLI).as_deref(), Some("use --takeover"));
        assert_eq!(err.task(), Some(&task));
        let keys: Vec<_> = err.fields().map(|(k, _)| k).collect();
        assert_eq!(keys, ["owner", "started"]);
    }

    #[test]
    fn an_empty_hint_is_no_hint() {
        let first = Hint::KeptIn("first".to_owned());
        let err = Error::new(Code::Io, Refusal::NoFreeId)
            .with_hint(first)
            .with_hint(Msg::default());
        assert_eq!(err.hint(&Lsty::CLI), None);
    }

    #[test]
    fn result_is_small() {
        assert_eq!(
            size_of::<Result<()>>(),
            size_of::<usize>(),
            "Error must stay one pointer wide"
        );
    }

    #[test]
    fn lossy_replaces_each_invalid_byte() {
        let rows: [(&[u8], &str); 5] = [
            (b"abc", "abc"),
            (b"caf\xe9", "caf\u{fffd}"),
            (b"a\xe2\x80b", "a\u{fffd}\u{fffd}b"),
            (b"\xff\xfe", "\u{fffd}\u{fffd}"),
            ("é☃".as_bytes(), "é☃"),
        ];
        for (bytes, want) in rows {
            assert_eq!(lossy(bytes), want, "{bytes:?}");
        }
    }

    #[test]
    fn nr_is_never_zero() {
        assert!(Nr::new(0).is_none());
        assert_eq!(Nr::new(12).map(Nr::get), Some(12));
        assert_eq!(Nr::from_index(0), Nr::new(1));
        assert_eq!(Nr::from_index(11).map(Nr::index), Some(11));
        assert_eq!(Nr::from_index(u32::MAX as usize), None);
    }
}

//! The error type and the code table.

use std::{
    borrow::Borrow, collections::BTreeMap, fmt, io, mem, ops::Deref,
    os::unix::ffi::OsStrExt as _, path::Path,
};

mod clause;
#[cfg(any(test, feature = "fuzzing"))]
pub mod fuzzing;
mod name;
mod quote;
mod quote_table;
mod said;
mod words;

pub use clause::{
    Accepted, Access, Added, After, Back, Before, Blocker, ById, Call, Clause,
    Count, Did, Fail, Failed, File, Filter, First, Fixed, FoundBy, Given,
    Hidden, Hint, Invalid, Losses, Notice, Of, Op, Operator, Pass, Phrase,
    Piece, Reach, Refusal, Role, Screen, Section, SetIn, Settle, Shell, Show,
    Shown, Skip, Status, Sys, TaskWords, Tasks, Token, Tui, Usage, Verb,
    Waits, Way, Why, Words,
};
pub(crate) use name::{LineRef, Staged, StagedRow};
pub use name::{Name, Place};
pub use quote::{Escapes, Guard, SHELL, quote, shown};
pub use said::{Lsty, Msg, render_all};
pub use words::{LIST_CHANGED, counted, pass_words};

pub use crate::todotxt::{FoundId, Id, Nr};

#[cfg(test)]
mod quote_tests;

/// `path` as text, as [`lossy`] reads its bytes.
pub fn lossy_path(path: impl AsRef<Path>) -> String {
    lossy(path.as_ref().as_os_str().as_bytes())
}

/// `bytes` as text, as [`lossy`] reads them, not copied when they are text.
pub(crate) fn text_of(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| lossy(e.as_bytes()))
}

/// `bytes` as text, with one U+FFFD for each byte that is not part of a
/// valid UTF-8 sequence.
pub fn lossy(bytes: &[u8]) -> String {
    if let Ok(text) = str::from_utf8(bytes) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(chunk.invalid().iter().map(|_| '\u{fffd}'));
    }
    out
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

    /// Whether the error refuses what the person read as not there now:
    /// a write that stopped, finished in the call, may be why.
    pub(crate) const fn stale(self) -> bool {
        match self {
            Self::ExpectMismatch | Self::EditConflict => true,
            Self::Usage
            | Self::UnknownCommand
            | Self::InvalidValue
            | Self::NoTty
            | Self::NoIdentity
            | Self::NoFile
            | Self::NoTask
            | Self::Blocked
            | Self::Cycle
            | Self::Claimed
            | Self::WrongState
            | Self::IdTaken
            | Self::Ambiguous
            | Self::LockTimeout
            | Self::Timeout
            | Self::Io => false,
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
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
    pub fn numbered(self, nr: impl Into<i64>) -> String {
        let mut digits = fmt::NumBuffer::new();
        [self.prefix(), nr.into().format_into(&mut digits)].concat()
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
    /// What the command did before it was refused: of a write that
    /// stopped, which it finished or gave up first.
    note: Option<Msg>,
    /// The hint as data, for a caller that words commands its own way.
    hinted: Option<Msg>,
    multiline: bool,
    about: Option<About>,
    fields: BTreeMap<&'static str, Field>,
    source: Option<io::Error>,
}

/// A result whose error is an lsty [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A hint as it is printed.
#[derive(Debug, Default)]
pub struct Drawn {
    /// The hint, with nothing between the quotes of a line's text.
    pub hint: String,
    /// The text of the line that it quotes, to be written as [`SHELL`]
    /// does.
    pub quoted: Option<Guard>,
}

impl Drawn {
    /// The hint up to the text it quotes, if any, and what follows that.
    pub fn parts(&self) -> [&str; 2] {
        // the last quotes are the guard's: only words follow them. A hint
        // that quotes nothing here can be as long as a line
        let last = |_| self.hint.rfind("''");
        let at = self.quoted.as_ref().and_then(last).map_or(0, |at| at + 1);
        self.hint.split_at_checked(at).unwrap_or_default().into()
    }
}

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
            note: None,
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
        // not drawn to tell, for it can quote a line: each clause has words
        self.0.hinted = Some(hint.into()).filter(|h| !h.clauses().is_empty());
        self
    }

    /// Puts `clause` before the message, which is made again; the error's
    /// source stays.
    #[must_use]
    pub(crate) fn led_by(mut self, clause: Clause) -> Self {
        self.0.said.clauses_mut().insert(0, clause);
        self.0.message = self.0.said.text();
        self
    }

    /// Sets what the command did before it was refused: of a write that
    /// stopped, which it finished or gave up first.
    #[must_use]
    pub(crate) fn with_note(mut self, note: Msg) -> Self {
        self.0.note = Some(note);
        self
    }

    /// What the error says before its message: what the command did before
    /// it. A write it finished is said only when the error refuses what
    /// the person read, which that may have changed, or when a file could
    /// not be read or written.
    pub fn note(&self) -> Option<&Msg> {
        let says = self.0.code.stale() || self.0.code == Code::Io;
        self.0
            .note
            .as_ref()
            .filter(|note| says || !note.says_finish())
    }

    /// Takes out what the command did before it was refused, said or not
    /// ([`Error::note`]): a caller that tries again says it of the retry.
    pub fn take_note(&mut self) -> Option<Msg> {
        self.0.note.take()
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
    pub fn hint(
        &self,
        lsty: impl Deref<Target: Borrow<Lsty>>,
    ) -> Option<String> {
        let hint = self.0.hinted.as_ref();
        hint.map(|m| text_of(m.render(Name::cli, lsty, false)))
    }

    /// Whether the hint gives a line's own text to give that line a new
    /// id: the hint that is as long as a line of the list.
    pub(crate) fn quotes_line(&self) -> bool {
        let hint = self.0.hinted.as_ref().and_then(Msg::clause);
        matches!(
            hint,
            Some(Clause::Hint(_, Hint::NewId(..) | Hint::RenewId(..)))
        )
    }

    /// The hint, as [`Self::hint`] gives it, taken out of the error: the
    /// text of a line it quotes is as long as that line, and is neither
    /// copied nor held twice.
    pub fn take_hint(
        &mut self,
        lsty: impl Deref<Target: Borrow<Lsty>>,
    ) -> Option<Drawn> {
        let quoted = match self.0.hinted.as_mut()?.clauses_mut().as_mut_slice()
        {
            [
                Clause::Hint(_, Hint::NewId(_, text) | Hint::RenewId(_, text)),
            ] => Some(mem::take(text)),
            _ => None,
        };
        let hint = self.hint(lsty)?;
        self.0.hinted = None;
        Some(Drawn { hint, quoted })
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
/// `write /x/todo.txt: rename /x/.todo.txt.tmp: permission denied`: the
/// step `op path` that failed, and the system call `inner_op inner_path`
/// under it, left out when it is on the same path.
pub(crate) fn io_at(
    (op, path): (Op, &Path),
    (inner_op, inner_path): (Op, &Path),
    err: io::Error,
) -> Error {
    let under =
        (inner_path != path).then(|| (inner_op, inner_path.to_owned()));
    let at = Box::new((path.to_owned(), under));
    with_source(Fail::Io(op, at, (&err).into()), err)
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
            Source::Done.numbered(i64::MIN),
            format!("done:{}", i64::MIN)
        );
    }

    #[test]
    fn the_code_table() {
        let rows = [
            (Code::Usage, "usage", 2, false),
            (Code::UnknownCommand, "unknown_command", 2, false),
            (Code::InvalidValue, "invalid_value", 2, false),
            (Code::NoTty, "no_tty", 2, false),
            (Code::NoIdentity, "no_identity", 2, false),
            (Code::NoFile, "no_file", 2, false),
            (Code::NoTask, "no_task", 3, false),
            (Code::ExpectMismatch, "expect_mismatch", 3, true),
            (Code::Blocked, "blocked", 3, false),
            (Code::Cycle, "cycle", 3, false),
            (Code::Claimed, "claimed", 3, false),
            (Code::WrongState, "wrong_state", 3, false),
            (Code::IdTaken, "id_taken", 3, false),
            (Code::Ambiguous, "ambiguous", 3, false),
            (Code::EditConflict, "edit_conflict", 3, true),
            (Code::LockTimeout, "lock_timeout", 4, false),
            (Code::Timeout, "timeout", 5, false),
            (Code::Io, "io", 1, false),
        ];
        assert_eq!(rows.map(|r| r.0), Code::ALL);
        for (i, (code, name, exit, stale)) in rows.into_iter().enumerate() {
            assert_eq!(code as usize, i, "{code}");
            assert_eq!(code.as_str(), name);
            assert_eq!(code.exit(), exit, "{code}");
            assert_eq!(code.stale(), stale, "{code}");
        }
    }

    #[test]
    fn two_layer_io_errors() {
        let err = io::Error::from(Errno::ACCESS);
        let t = Path::new("/x/t.txt");
        let at = io_at((Op::Read, t), (Op::Open, t), err);
        assert_eq!(at.message(), "read /x/t.txt: permission denied");
        assert_eq!(at.code(), Code::Io);
        assert!(std::error::Error::source(&at).is_some());
        let err = io::Error::from(Errno::EXIST);
        let temp = Path::new("/x/.t.txt.tmp");
        let rn = io_at((Op::Write, t), (Op::Rename, temp), err);
        assert_eq!(
            rn.message(),
            "write /x/t.txt: rename /x/.t.txt.tmp: file exists"
        );
        let led =
            rn.led_by(Clause::Stopped(vec!["a".into()], vec!["t".into()]));
        assert_eq!(
            led.message(),
            "a was written, t was not; \
             write /x/t.txt: rename /x/.t.txt.tmp: file exists"
        );
        assert!(std::error::Error::source(&led).is_some());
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
            assert_eq!(text_of(bytes.to_vec()), want, "{bytes:?}");
        }
    }
}

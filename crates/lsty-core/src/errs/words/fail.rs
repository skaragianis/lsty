//! The words of why a call failed.

use std::{fmt, path::Path};

use super::super::{
    clause::{
        Accepted, Access, Fail, Filter, Invalid, Op, Operator, Piece, Refusal,
        Section, SetIn, Shell, Sys, Tui, Usage,
    },
    lossy_path, quote, shown,
};

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&words(self))
    }
}

impl std::error::Error for Fail {}

impl fmt::Display for SetIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Env => f.write_str("the environment"),
            Self::File(file) => f.write_str(file),
            Self::Config(file, nr) => write!(f, "line {nr} of {file}"),
        }
    }
}

/// What a write that found the file locked says on the screen.
pub(super) fn busy(file: &str) -> String {
    let busy = words(&Fail::Busy(file.into()));
    format!("{busy} \u{2014} nothing changed, try again")
}

fn shell(why: &Shell) -> String {
    match why {
        Shell::WorkOut(text) => return format!("cannot work out {text}"),
        Shell::NotSet(name) => return format!("{name} is not set"),
        Shell::NoHome => "no home folder for ~",
        Shell::Backslash => "ends in a backslash",
        Shell::Quote => "quote not closed",
        Shell::Command => "cannot run a command",
        Shell::TextAfter => "text after the value",
        Shell::NotAssignment => "not an assignment",
        Shell::HereDocument => "stopped reading at a here-document",
        Shell::GoesOn => "stopped reading at a line that goes on",
    }
    .into()
}

impl Accepted {
    /// The words of the form, as the message and the JSON give it.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::DayWords => "today, tomorrow (tom), yesterday",
            Self::Weekday => "a weekday: monday … sunday, mon … sun",
            Self::Offset => "an offset: 3d, +2w, -1m, 1y, 5b",
            Self::Date => "a date: YYYY-MM-DD",
            Self::Duration => "a number and a unit: 2s, 500ms, 4h, 2d, 1h30m",
            Self::Id => {
                "letters, digits, - _ . (up to 64), starting with a letter \
                 or digit"
            }
            Self::Recurrence => "3d, 2w, 1m, 1y, 5b, +1m",
            Self::Instant => {
                "an instant from 0000-01-01T0000Z to 9999-12-30T2200Z"
            }
            Self::Noon => {
                "a date whose 12:00 local time is at most 9999-12-30T2200Z"
            }
            Self::LocalDate => {
                "an instant whose local date is in the years 0000 to 9999"
            }
            Self::Stamp => "YYYY-MM-DDTHHMMZ",
            Self::Day => "YYYY-MM-DD",
        }
    }
}

/// The words of `fail`.
#[expect(clippy::too_many_lines, reason = "every failure is listed")]
pub(in super::super) fn words(fail: &Fail) -> String {
    let p = |path: &Path| lossy_path(path);
    match fail {
        Fail::System(why) => why.to_string(),
        Fail::Io(op, at, why) => {
            let (path, under) = &**at;
            let under = under.as_ref().map_or_else(String::new, |(op, at)| {
                format!("{}: ", step(*op, at))
            });
            format!("{}: {under}{why}", step(*op, path))
        }
        Fail::Rename(from, to, why) => {
            format!("rename {0}: rename {0} {1}: {why}", p(from), p(to))
        }
        Fail::At(what, why) => format!("{what}: {why}"),
        Fail::Flag(name, why) => format!("--{name}: {why}"),
        Fail::In(path, why) => format!("{}: {why}", p(path)),
        Fail::OnLine(nr, why) => format!("line {nr}: {why}"),
        Fail::Entry(section, key, why) => {
            let section = match section {
                Section::Hints => "hints",
                Section::Filters => "filters",
            };
            format!("{section}.{}: {why}", shown(key))
        }
        Fail::Toml(message) => message.clone(),
        Fail::Shell(why, text) => format!("{}: {text}", shell(why)),
        Fail::Line(command, why) => format!(":{command}: {why}"),
        Fail::Busy(name) => {
            format!("{name} is busy (locked by another writer)")
        }
        Fail::Canceled => "context canceled".into(),
        Fail::Accepts(fail, forms) => {
            let forms: Vec<_> = forms.iter().map(|a| a.words()).collect();
            format!("{} \u{2014} {}", words(fail), forms.join("; "))
        }
        Fail::FolderGone(path) => {
            format!("fsio: folder does not exist: {}", p(path))
        }
        Fail::LockThread => "lock thread".into(),
        Fail::OpenArgs => "open takes a reference and a number".into(),
        Fail::NoLink(handle) => format!("{handle} has no link"),
        Fail::Links(handle, shown) => {
            let n = shown.len();
            let mut lines =
                vec![format!("{handle} has {n} links; pass a number")];
            let listed = shown.iter().zip(1..);
            lines.extend(listed.map(|(link, i)| format!("  {i} {link}")));
            lines.join("\n")
        }
        Fail::LinkRange(given, n) => {
            format!("link {given} is not between 1 and {n}")
        }
        Fail::WaitById(handle) => {
            format!("wait takes id: references, not {handle}")
        }
        Fail::NoChange(given) => format!("no task changed within {given}"),
        Fail::Terminal(why) => format!("terminal: {why}"),
        Fail::Reload(why) => format!("reload: {why}"),
        Fail::Sys(fail) => sys(fail),
        Fail::Refusal(fail) => refusal(fail),
        Fail::Invalid(fail) => invalid(fail),
        Fail::Usage(fail) => usage(fail),
        Fail::Tui(fail) => tui(fail),
    }
}

/// The words of `fail`.
#[expect(clippy::too_many_lines, reason = "every failure is listed")]
fn sys(fail: &Sys) -> String {
    let p = |path: &Path| lossy_path(path);
    match fail {
        Sys::NoClipboard(how) => {
            format!("no clipboard {} found", access(*how, "reader", "writer"))
        }
        Sys::Clipboard(how, name, why) => format!(
            "{} the clipboard with {name}: run {name}: {why}",
            access(*how, "read", "write")
        ),
        Sys::NotOnPath(name) => format!(
            "exec: {}: executable file not found in $PATH",
            quote(name)
        ),
        Sys::FoundRelative(name) => format!(
            "exec: {}: cannot run executable found relative to current \
             directory",
            quote(name)
        ),
        Sys::ForkExec(path, why) => format!("fork/exec {}: {why}", p(path)),
        Sys::Exited(code) => format!("exit status {code}"),
        Sys::Signal(name, core) => {
            let core = if *core { " (core dumped)" } else { "" };
            format!("signal: {name}{core}")
        }
        Sys::TimedOut => "timed out".into(),
        Sys::OutputLost => "the output was lost".into(),
        Sys::NoOutput => "no output".into(),
        Sys::NoEditor => "no editor".into(),
        Sys::NoDisplay => "no display".into(),
        Sys::NoPager => "no pager".into(),
        Sys::Editor(name, why) => format!("editor {name}: {why}"),
        Sys::Open(path, why) => format!("open {}: {why}", p(path)),
        Sys::NoFile(path, by) => {
            format!("no todo file at {} (chosen by {by})", p(path))
        }
        Sys::IsFolder(path) => format!("{} is a folder", p(path)),
        Sys::NoFolder(path) => format!("folder {} does not exist", p(path)),
        Sys::LinkLoop(path) => {
            format!("resolve {}: EvalSymlinks: too many links", p(path))
        }
        Sys::NotFound(path) => format!("{} not found", p(path)),
        Sys::NotThere(path) => format!("{} does not exist", p(path)),
        Sys::Executable(path) => {
            format!("won't open executable: {}", p(path))
        }
        Sys::RandomBytes(why) => format!("read random bytes: {why}"),
        Sys::SameFile(var, name, path) => {
            format!("{var} is the {name} file: {}", p(path))
        }
        Sys::ReadEdited(path, why) => {
            format!("read the edited text: open {}: {why}", p(path))
        }
        Sys::WriteOutput(device, why) => {
            format!("write output: write {device}: {why}")
        }
        Sys::Unresolved => "it cannot be resolved".into(),
        Sys::LinkOrNot(folder) => {
            let what = if *folder { "folder" } else { "file" };
            format!("is a link or not a {what}")
        }
        Sys::Watch(None, why) => format!("watch: {why}"),
        Sys::Watch(Some(path), why) => format!("watch {}: {why}", p(path)),
        Sys::WatchNotFound => "watch not found".into(),
        Sys::WatchConfig => "invalid configuration".into(),
        Sys::ConflictCopy(copy) => format!("sync conflict copy {copy}"),
    }
}

/// The words of `fail`.
fn refusal(fail: &Refusal) -> String {
    match fail {
        Refusal::NeedsText(command) => format!("{command} needs text"),
        Refusal::AddedAlone => {
            "a task that blocks another is added alone".into()
        }
        Refusal::SharedId => "several tasks can't share an id".into(),
        Refusal::HasPriority(own) => {
            format!("the text has priority ({own}) already")
        }
        Refusal::TwoIds(typed, chosen) => {
            format!("id:{typed} in the text and --id={chosen}")
        }
        Refusal::AgentKey(key) => {
            format!("an agent can't write {key}: in a new task")
        }
        Refusal::CantGiveId(raw, id) => {
            format!("can't give {raw} the id:{id}")
        }
        Refusal::AgentName => {
            "an agent name has no whitespace or colon".into()
        }
        Refusal::EmptyAgentName => "an agent name is not empty".into(),
        Refusal::AgentNameNotUtf8 => {
            "an agent name must be valid UTF-8".into()
        }
        Refusal::WhoActs => {
            "a write without a terminal must say who is acting".into()
        }
        Refusal::StartNeedsIdentity => "next --start needs an identity".into(),
        Refusal::NoTaskExpected(handle, text) => {
            format!("task {handle} does not exist, expected {}", quote(text))
        }
        Refusal::OneTaskId => "a chosen id takes one task".into(),
        Refusal::IdsOneFileAtATime => {
            "repair the ids of the todo file and of the done file in \
             separate calls"
                .into()
        }
        Refusal::AgentIds => "lsty gives agents their ids".into(),
        Refusal::NoFreeId => "no id is free".into(),
        Refusal::BadId => {
            "the source of ids gave an id that can't be used".into()
        }
        Refusal::OneLine(piece) => {
            format!("{} is one line", piece_words(*piece))
        }
        Refusal::NewDone => "a new task can't start as done".into(),
        Refusal::NewLineDone => "a new line can't start as done".into(),
        Refusal::NewLinePriority(p) => {
            format!("a new line can't carry pri:{p}")
        }
        Refusal::EmptyTask => "empty task".into(),
        Refusal::NothingToPaste => "nothing to paste".into(),
        Refusal::DoneUnlocked(action) => format!(
            "{action} changed the done file without locking it for writing"
        ),
        Refusal::OutsideYears => {
            "the next occurrence is outside the years 0000 to 9999".into()
        }
    }
}

/// The words of `fail`.
#[expect(clippy::too_many_lines, reason = "every failure is listed")]
fn invalid(fail: &Invalid) -> String {
    match fail {
        Invalid::BelowOne(field) => format!("{field} must be 1 or more"),
        Invalid::NotAReference(text) => {
            format!("{} is not a reference", quote(text))
        }
        Invalid::NotAnId(id) => format!("id {id} is not a valid id"),
        Invalid::NotARecurrence(value) => format!("not a recurrence: {value}"),
        Invalid::NotATag(arg) => format!("{} is not a tag", quote(arg)),
        Invalid::NotOfForm(field, form, value) => {
            format!("{field} must be {}: {value}", form.words())
        }
        Invalid::OutOfRange(f, v) => format!("{f} is out of range: {v}"),
        Invalid::NotADuration(s) => format!("not a duration: {s}"),
        Invalid::NotADate(s) => format!("not a date: {s}"),
        Invalid::NotALetter(text) => {
            format!("priority {text} is not a letter from A to Z")
        }
        Invalid::Filter(term, problem) => {
            format!("filter: {} {}", quote(term), filter_words(*problem))
        }
        Invalid::OperatorWord(word, op) => format!(
            "filter: {} is read as a word; {}",
            quote(word),
            operator_words(*op)
        ),
        Invalid::ExpectedString => "expected string".into(),
        Invalid::ExpectedBool => "expected bool".into(),
        Invalid::ExpectedInteger => "expected integer".into(),
        Invalid::ExpectedList => "expected list of strings".into(),
        Invalid::ExpectedTable => "expected table".into(),
        Invalid::OutOfBounds(n, least, None) => {
            format!("{n} must be {least} or more")
        }
        Invalid::OutOfBounds(n, least, Some(most)) => {
            format!("{n} must be {least} to {most}")
        }
        Invalid::NotOneOf(value, names) => {
            format!("{} is not one of {}", quote(value), names.join(", "))
        }
        Invalid::NotOneLetter(s) => {
            format!("{} must be one letter A-Z", quote(s))
        }
        Invalid::NotADurationSuchAs(s) => format!(
            "{} is not a duration such as 500ms, 2s, 4h or 2d",
            quote(s)
        ),
        Invalid::UnknownValue(w) => format!("unknown value {}", quote(w)),
        Invalid::UnknownSetting(n) => format!("unknown option {}", quote(n)),
        Invalid::HomeOnly => "only the home config sets it, ignored".into(),
        Invalid::Wrap => "wrap is now list_rows".into(),
        Invalid::Utf8Byte(byte) => format!("invalid UTF-8 byte: 0x{byte:02x}"),
        Invalid::NumberRange(number, float) => {
            let kind = if *float { "float64" } else { "int64" };
            format!("{number} is out of range for {kind}")
        }
        Invalid::NotUtf8 => "not UTF-8".into(),
        Invalid::NotFlag(set) => format!("expected 0 or 1, not \"{set}\""),
        Invalid::NotLevel(s) => format!("expected an integer, not \"{s}\""),
        Invalid::NotToml => "not valid TOML".into(),
        Invalid::WrongType => "an entry has the wrong type".into(),
        Invalid::TableNotValue(k) => format!("{k} is a table, not a value"),
        Invalid::UnknownSlot(name) => format!("unknown slot {}", quote(name)),
        Invalid::BadColour(value) => format!("bad colour {}", quote(value)),
        Invalid::UnknownKey(key) => format!("unknown key {}", quote(key)),
    }
}

/// The words of `fail`.
fn usage(fail: &Usage) -> String {
    match fail {
        Usage::NoTui => "the TUI is not built yet".into(),
        Usage::TuiOneFile => "tui takes at most one file".into(),
        Usage::NotUtf8Argument(arg) => {
            format!("argument {} is not valid UTF-8", quote(arg))
        }
        Usage::NeedsTerminal(name) => format!("{name} needs a terminal"),
        Usage::TuiNeedsTerminal => "the TUI needs a terminal".into(),
        Usage::AgentsById => "agents name tasks by id".into(),
        Usage::OnlySelected => "the selected tasks are the only tasks".into(),
        Usage::ExpectNeedsText => "--expect needs a text".into(),
        Usage::ExpectCount(expects, nrs) => {
            format!("{expects} --expect for {nrs} NR references")
        }
        Usage::AgentNoCommand => "help --agent takes no command".into(),
        Usage::NeedsAction => "command needs an action".into(),
        Usage::NotInTui(opt) => format!("--{opt} is not available in the TUI"),
        Usage::MissingCommand => "missing command".into(),
        Usage::UnknownCommand(name) => {
            format!("unknown command {}", quote(name))
        }
        Usage::AgentsByAnchor => "agents place tasks by anchor".into(),
        Usage::PositionOrAnchor => {
            "give a position or an anchor, not both".into()
        }
        Usage::PrintIdNeedsStart => "--print-id needs --start".into(),
        Usage::NoN(place) => {
            let no = "option -n is not supported: lsty always keeps line \
                      numbers";
            place.as_ref().map_or_else(
                || no.into(),
                |set| {
                    format!("{no} (TODOTXT_PRESERVE_LINE_NUMBERS=0 in {set})")
                },
            )
        }
        Usage::UnknownOption(token) => format!("unknown option {token}"),
        Usage::NeedsFile => "option -d needs a file".into(),
        Usage::TakesNoValue(name) => format!("option --{name} takes no value"),
        Usage::NeedsValue(name) => format!("option --{name} needs a value"),
        Usage::GivenTwice(name) => format!("option --{name} given twice"),
        Usage::DoesNotTake(command, opt) => {
            format!("{command} does not take --{opt}")
        }
        Usage::NotTogether(a, b) => {
            format!("--{a} and --{b} cannot be used together")
        }
        Usage::MissingArgument => "missing argument".into(),
        Usage::TooManyArguments => "too many arguments".into(),
        Usage::OneReference(command) => {
            format!("{command} takes one reference")
        }
        Usage::DelNeedsTerm => "del needs a term".into(),
    }
}

/// The words of `fail`.
fn tui(fail: &Tui) -> String {
    match fail {
        Tui::BadKey(key) => format!("invalid key {}", quote(key)),
        Tui::KeyStartsWithDigit(key) => {
            format!("invalid key {}: starts with a digit", quote(key))
        }
        Tui::KeyLetters(typed, name) => {
            let letters: Vec<String> =
                typed.chars().map(String::from).collect();
            format!(
                "{} reads as the keys {}; write {}",
                quote(typed),
                letters.join("-"),
                quote(format!("<{name}>")),
            )
        }
        Tui::TakesNoArguments(command) => {
            format!("{command} takes no arguments")
        }
        Tui::AmbiguousLine(name, hits) => {
            format!(":{name} is ambiguous: {}", hits.join(", "))
        }
        Tui::UnclosedQuote => "unclosed quote".into(),
        Tui::SortOneField => ":sort takes one field".into(),
        Tui::ThemeOneName => ":theme takes one name".into(),
        Tui::SetNeedsOption => ":set needs an option".into(),
        Tui::NotAList(name) => format!("{name} is not a list"),
        Tui::TakesAValue(name) => format!("{name} takes a value"),
        Tui::TakesAList(name) => format!("{name} takes a list"),
        Tui::NoTheme(name) => format!("no theme {}", quote(name)),
        Tui::NotAtRunTime(name) => {
            format!("{name} cannot be set at run time")
        }
        Tui::NotAccepted => "not accepted".into(),
        Tui::NoFilter(name) => {
            format!("start_filter: no filter {}", quote(name))
        }
        Tui::NotOneKey(key) => format!("{} is not one key", quote(key)),
        Tui::UnknownMode(None) => "unknown mode".into(),
        Tui::UnknownMode(Some(name)) => {
            format!("unknown mode {}", quote(format!("[{name}]")))
        }
        Tui::UnknownAction(name) => format!("unknown action {}", quote(name)),
        Tui::ExpectedKeys => "expected a list of keys".into(),
        Tui::InMode(mode, why) => format!("[{mode}] {why}"),
        Tui::Bound(action, why) => format!("{action}: {why}"),
        Tui::BoundTwice(key, owner, winner) => format!(
            "{} is bound to {owner} and {winner}; {winner} wins",
            quote(key)
        ),
        Tui::HiddenBy(key, by) => {
            format!("{} is hidden by {}", quote(key), quote(by))
        }
    }
}

/// `op path`, as the step of a file operation is written.
fn step(op: Op, path: &Path) -> String {
    let op = match op {
        Op::Open => "open",
        Op::Read => "read",
        Op::Write => "write",
        Op::Resolve => "resolve",
        Op::Lstat => "lstat",
        Op::Sync => "sync",
        Op::Readdirent => "readdirent",
        Op::Remove => "remove",
        Op::Rename => "rename",
        Op::Chmod => "chmod",
        Op::Lock => "lock",
        Op::Unlock => "unlock",
    };
    format!("{op} {}", lossy_path(path))
}

const fn access(
    how: Access,
    read: &'static str,
    write: &'static str,
) -> &'static str {
    match how {
        Access::Read => read,
        Access::Write => write,
    }
}

const fn piece_words(piece: Piece) -> &'static str {
    match piece {
        Piece::Task => "a task",
        Piece::Tag => "a tag",
        Piece::Term => "a term",
    }
}

/// The way out for a filter word read as a word, not as the operator `op`.
const fn operator_words(op: Operator) -> &'static str {
    match op {
        Operator::Not => "use --filter -a for not",
        Operator::Or => "use a|b for either, --filter -a for not",
        Operator::And => "terms already all have to match",
    }
}

const fn filter_words(problem: Filter) -> &'static str {
    match problem {
        Filter::QuoteNotClosed => "has a quote that is not closed",
        Filter::EmptyName => "has an empty name",
        Filter::TextAfterName => "has text after a quoted name",
        Filter::BadEscape => "has a bad escape",
        Filter::NegatesNothing => "negates nothing",
        Filter::EmptyAlternative => "has an empty alternative",
        Filter::NamesNothing => "names nothing a task can hold",
        Filter::NegatesInsideAlternative => "negates inside an alternative",
        Filter::QuoteInsideWord => "has a quote inside a word",
        Filter::EmptyPhrase => "has an empty phrase",
        Filter::TextAfterPhrase => "has text after a phrase",
        Filter::NotAState => "is not a state",
        Filter::NotAPriority => "is not a priority",
        Filter::NoDateAfterOperator => "has no date after the operator",
        Filter::NotADate => "is not a date",
    }
}

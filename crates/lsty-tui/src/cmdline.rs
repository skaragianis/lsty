//! The `:` line: the commands of the screen itself, and every command
//! of the command line run as one write or shown as a read.

use std::cell::OnceCell;

use lsty_cli::{
    Inline, Shown, inline_command, inline_names, run_inline, takes_no_tasks,
};
use lsty_core::{
    case::lower,
    dates::Clock,
    errs::{self, Code, Error, Fail, Invalid, Msg, Tui},
    keys::Action,
    list::{SortField, Task, TaskId},
    ops::{Env, Target, Unmarked},
    theme,
};

use crate::{
    actions::Left,
    counts::ids_of,
    focus::Focus,
    history::Way,
    line::{Line, LineKind},
    messages,
    model::Model,
    msg::Cmd,
    press::{Answer, Refusal, decide},
    prompt::summarize,
    rows::Row,
    words::split_words,
};

/// What a range names: rows, nothing because the list changed under it, or
/// nothing for the reason `gv` is dim.
pub(crate) enum NamedRows {
    Rows(usize, usize),
    Lost,
    Refused(Refusal),
}

/// A command of the screen itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Own {
    Quit,
    Keep,
    Sort,
    Theme,
    Set,
    Undo,
    Redo,
    Help,
}

/// The commands of the screen itself; the others run through the
/// command line parser. The quit names and `set` also take a `!`.
const OWN: [(&str, Own); 20] = [
    ("q", Own::Quit),
    ("quit", Own::Quit),
    ("qa", Own::Quit),
    ("qall", Own::Quit),
    ("quita", Own::Quit),
    ("quitall", Own::Quit),
    ("wq", Own::Quit),
    ("wqa", Own::Quit),
    ("wqall", Own::Quit),
    ("x", Own::Quit),
    ("xa", Own::Quit),
    ("xall", Own::Quit),
    ("exit", Own::Quit),
    ("w", Own::Keep),
    ("sort", Own::Sort),
    ("theme", Own::Theme),
    ("set", Own::Set),
    ("undo", Own::Undo),
    ("redo", Own::Redo),
    ("help", Own::Help),
];

/// The commands of the screen itself as the help lists them.
pub(crate) const OWN_HELP: [(&str, &str); 11] = [
    (":N", "Go to the task with number N"),
    (":q, :quit, :wq, :x, :exit", "Quit; each also with a !"),
    (
        ":qa, :qall, :quita, :quitall, :wqa, :wqall, :xa, :xall",
        "Quit; each also with a !",
    ),
    (":w", "Nothing: changes are written as they are made"),
    (
        ":sort [FIELD]",
        "Sort the view by FIELD, or as the file without one",
    ),
    (":theme [NAME]", "Switch to the theme NAME, or pick one"),
    (
        ":set WORD…",
        "Change options for this session: NAME, noNAME, NAME=VALUE, +=, -=, NAME?; :set! also writes them to config.toml",
    ),
    (":undo, :redo", "Undo or redo a change"),
    (":help [TEXT]", "Show this help, filtered by TEXT"),
    (":NAME", "Any unique start of a command name runs it"),
    (
        ":'<,'>NAME",
        "In VISUAL mode, : opens this: NAME runs on the selected tasks only",
    ),
];

/// The names of the commands of the screen itself.
pub(crate) fn own_names() -> impl Iterator<Item = &'static str> {
    OWN.iter().map(|(name, _)| *name)
}

impl Own {
    /// The full name of a command that takes no arguments.
    const fn alone(self) -> Option<&'static str> {
        match self {
            Self::Quit => Some("quit"),
            Self::Keep => Some("w"),
            Self::Undo => Some("undo"),
            Self::Redo => Some("redo"),
            Self::Sort | Self::Theme | Self::Set | Self::Help => None,
        }
    }

    fn of(name: &str) -> Option<Self> {
        let bare = name.strip_suffix('!');
        OWN.iter()
            .find(|(n, _)| *n == bare.unwrap_or(name))
            .map(|(_, own)| *own)
            .filter(|own| {
                bare.is_none() || matches!(own, Self::Quit | Self::Set)
            })
    }
}

/// What opens the `:` line in VISUAL: the selected tasks.
const RANGE: &str = "'<,'>";

/// The text after the range `text` starts with, the only one the line
/// accepts, with the space before it; none without one. The range aims a
/// `:` line at the selected tasks.
pub(crate) fn split_line(text: &str) -> Option<&str> {
    text.trim_start().strip_prefix(RANGE)
}

/// The full name that `word` runs: itself when it is a name or begins
/// none, else the one command whose name it begins.
pub(crate) fn full_name(word: &str) -> Result<String, Error> {
    let low = lower(word);
    let (name, bang) = low.strip_suffix('!').map_or((&*low, ""), |n| (n, "!"));
    let all = || own_names().chain(inline_names());
    if name.is_empty() || all().any(|n| n == name) {
        return Ok(low);
    }
    let command = |n: &&str| (Own::of(n).map(|o| o as u8), inline_command(n));
    let mut hits: Vec<&str> = all().filter(|n| n.starts_with(name)).collect();
    hits.sort_by_key(command);
    hits.dedup_by_key(|n| command(n));
    hits.sort_unstable();
    match hits.as_slice() {
        [] => Ok(word.to_owned()),
        [n] => Ok(format!("{n}{bang}")),
        _ => {
            let hits = hits.iter().map(|&h| h.into()).collect();
            Err(usage(Tui::AmbiguousLine(name.into(), hits)))
        }
    }
}

pub(crate) fn usage(failed: impl Into<Msg>) -> Error {
    Error::new(Code::Usage, failed)
}

/// The line a command line of one number goes to.
fn number_jump(words: &[String]) -> Option<usize> {
    match words {
        [only] if only.bytes().all(|b| b.is_ascii_digit()) => {
            Some(only.parse().unwrap_or(usize::MAX))
        }
        _ => None,
    }
}

/// The refusal of a value of the colon line's `command`.
pub(crate) fn invalid(command: &str, problem: Fail) -> Error {
    let failed = Fail::Line(command.into(), problem.into());
    Error::new(Code::InvalidValue, failed)
}

/// The tasks a `:` line over a range names, and why their key refuses them.
struct Range {
    targets: Vec<Target>,
    refusal: Option<Refusal>,
    /// The tasks it refused, once it did.
    refused: OnceCell<Vec<TaskId>>,
}

/// Whether a command wrote nothing.
fn no_op(inline: &Inline) -> bool {
    matches!(inline, Inline::Wrote(o) if o.no_op())
}

impl Model {
    /// `command_line`: opens the prompt of the `:` line.
    pub(crate) fn open_command_line(&mut self) {
        self.start_line(if self.visual.is_some() { RANGE } else { "" });
    }

    fn start_line(&mut self, text: &str) {
        self.line = Some(Line::new(LineKind::Command, text));
    }

    /// `execute` on the `:` line: runs what is typed. The prompt closes
    /// unless the line failed.
    pub(crate) fn execute_line(&mut self) -> Vec<Cmd> {
        let text = self
            .line
            .as_ref()
            .map_or_default(|l| l.field.text().to_owned());
        let cmds = self.run_line(&text);
        self.remember_command(&text);
        cmds
    }

    fn run_line(&mut self, text: &str) -> Vec<Cmd> {
        let after = split_line(text);
        let (range, rest) = (after.is_some(), after.unwrap_or(text));
        self.live.unranged = !range;
        let Some(mut words) = split_words(rest) else {
            self.fail_line(&usage(Tui::UnclosedQuote));
            return Vec::new();
        };
        let Some(first) = words.first() else {
            self.exit_visual();
            self.close_input();
            return Vec::new();
        };
        let first = match full_name(first) {
            Ok(name) => name,
            Err(e) => {
                self.fail_line(&e);
                return Vec::new();
            }
        };
        let own = Own::of(&first);
        if range && own.is_some() {
            self.fail_line(&takes_no_tasks(&first));
            return Vec::new();
        }
        words[0] = first;
        let (ids, tasks) = if range {
            let Some((ids, range)) = self.range_of(&words[0]) else {
                return Vec::new();
            };
            (ids, Some(range))
        } else {
            (Vec::new(), None)
        };
        let mut cmds = None;
        self.ending(&ids, |m| {
            cmds = m.run_words(&words, own, tasks.as_ref());
            cmds.is_some()
        });
        self.say_refused(tasks.as_ref());
        cmds.unwrap_or_default()
    }

    /// Says why the command over `range` was refused, if it was: once the
    /// selection is back, as the hint is of it.
    fn say_refused(&mut self, range: Option<&Range>) {
        if let Some(range) = range
            && let (Some(why), Some(of)) = (range.refusal, range.refused.get())
        {
            self.refuse(why, of);
        }
    }

    /// The tasks of the range the line named, for `command`.
    fn range_of(&mut self, command: &str) -> Option<(Vec<TaskId>, Range)> {
        let (lo, hi) = self.range_rows()?;
        let rows = self.rows_between(lo, hi);
        let at = |row: &Row| Target::at(row.source, i64::from(row.nr.get()));
        let range = Range {
            targets: rows.iter().map(at).collect(),
            refusal: self.range_refusal(command, lo, hi),
            refused: OnceCell::new(),
        };
        Some((ids_of(rows), range))
    }

    /// Runs the words of a line that parsed: the number jump, a command of
    /// the screen or one of the command line. The commands it hands back
    /// when it ran.
    fn run_words(
        &mut self,
        words: &[String],
        own: Option<Own>,
        tasks: Option<&Range>,
    ) -> Option<Vec<Cmd>> {
        let [first, args @ ..] = words else {
            return None;
        };
        if let Some(own) = own {
            return self.run_own(own, (args, first.ends_with('!')));
        }
        if tasks.is_none()
            && let Some(number) = number_jump(words)
        {
            self.set_focus(Focus::List);
            self.motion(Action::GoTop, number);
            self.close_input();
            return Some(Vec::new());
        }
        self.run_cli(words, tasks).then(Vec::new)
    }

    /// The rows a range names: the selection, or the last one as `gv`
    /// would bring it back. `None` after saying why there are none: the
    /// list changed under the selection, or `gv` is dim, which says why
    /// over the line.
    fn range_rows(&mut self) -> Option<(usize, usize)> {
        match self.named_rows() {
            NamedRows::Rows(lo, hi) => Some((lo, hi)),
            NamedRows::Lost => {
                self.close_input();
                self.say_changed();
                None
            }
            NamedRows::Refused(why) => {
                self.refuse(why, &[]);
                None
            }
        }
    }

    /// What a range names now, which the hint of `<CR>` and the run both
    /// read: the list changed under the selection; the selection; or the
    /// last one as `gv` brings it back, with its ends in order, else why
    /// not.
    pub(crate) fn named_rows(&self) -> NamedRows {
        if !self.lost.is_none() {
            return NamedRows::Lost;
        }
        if let Some((lo, hi)) = self.selected_rows() {
            return NamedRows::Rows(lo, hi);
        }
        match self.last_visual_rows() {
            Ok((a, c)) => NamedRows::Rows(a.min(c), a.max(c)),
            Err(why) => NamedRows::Refused(why),
        }
    }

    /// Why the key `action` refuses the rows `lo..=hi`.
    fn key_refuses(
        &self,
        action: Action,
        lo: usize,
        hi: usize,
    ) -> Option<Refusal> {
        let rows = self.rows_between(lo, hi);
        let summary = self.summary_of(lo, rows);
        let Answer::Refused(why) = decide(action, self, &summary) else {
            return None;
        };
        Some(why)
    }

    /// Why the command `name` is refused over the rows `lo..=hi` when it
    /// writes nothing there, as its key would be.
    fn range_refusal(
        &self,
        name: &str,
        lo: usize,
        hi: usize,
    ) -> Option<Refusal> {
        match inline_command(name)? {
            "wontdo" => self.key_refuses(Action::Wontdo, lo, hi),
            "do" => self.half_archived(lo, hi).then_some(Refusal::Closed),
            _ => None,
        }
    }

    /// Whether the rows `lo..=hi` show an unmarked line beside a task of
    /// the todo file. Where `:do` wrote nothing, that line is of the done
    /// file: an unmarked one of the todo file is open.
    fn half_archived(&self, lo: usize, hi: usize) -> bool {
        let rows = self.rows_between(lo, hi);
        let unmarked = |row: &Row| {
            let task = self.snap.task(row.id);
            task.is_some_and(|task| !self.snap.line(task).is_done())
        };
        rows.iter().any(|row| row.source == errs::Source::Todo)
            && rows.iter().any(unmarked)
    }

    /// Runs a command of the screen itself. The commands it hands back
    /// when it ran; `None` when it refused, the line staying open.
    fn run_own(
        &mut self,
        own: Own,
        (args, bang): (&[String], bool),
    ) -> Option<Vec<Cmd>> {
        if let (Some(name), false) = (own.alone(), args.is_empty()) {
            let failed = Tui::TakesNoArguments(format!(":{name}"));
            self.fail_line(&usage(failed));
            return None;
        }
        let done = match own {
            Own::Quit => {
                self.close_input();
                return Some(vec![Cmd::Quit]);
            }
            Own::Keep => Ok(()),
            Own::Sort => self.sort_line(args),
            Own::Theme => self.theme_line(args),
            Own::Set => self.set_line(args, bang),
            Own::Help => {
                self.close_input();
                self.open_help(&args.join(" "));
                return Some(Vec::new());
            }
            Own::Undo => return self.rewind_line(Way::Undo).then(Vec::new),
            Own::Redo => return self.rewind_line(Way::Redo).then(Vec::new),
        };
        match done {
            Ok(()) => self.close_input(),
            Err(e) => {
                self.fail_line(&e);
                return None;
            }
        }
        Some(Vec::new())
    }

    /// Runs a command of the command line as one write, or shows what
    /// a read printed. A write that changed nothing says why in the
    /// alert tone.
    ///
    /// The `tasks` selected are the only ones it acts on. Tells whether it
    /// ran.
    fn run_cli(&mut self, words: &[String], range: Option<&Range>) -> bool {
        let tasks = range.map(|r| &*r.targets);
        let home = self.deps.home.clone();
        let shown = Shown {
            places: self.lines(),
            tasks,
        };
        let result = self.attempt(|env| {
            let env = Env {
                aimed: tasks.unwrap_or_default(),
                unmarked: if tasks.is_some() {
                    Unmarked::PassOver
                } else {
                    Unmarked::Complete
                },
                ..env.clone()
            };
            run_inline(&env, home.as_deref(), words, &shown)
        });
        match result {
            Err(e) => {
                self.fail_line(&e);
                false
            }
            Ok(shown) => {
                // A line that did nothing says what its key says, with the
                // reading it ran on taken.
                let refusal =
                    range.and_then(|r| r.refusal).filter(|_| no_op(&shown.0));
                if let (Some(_), (Inline::Wrote(out), clock)) =
                    (refusal, &shown)
                {
                    self.accept_read(out.read(), clock);
                    let chosen: Vec<_> = out
                        .tasks_before()
                        .filter_map(|t| self.snap.at(t.source(), t.nr()))
                        .map(Task::task_id)
                        .collect();
                    range.map(|r| r.refused.set(chosen));
                    return false;
                }
                self.show_inline(shown, words, tasks.map(<[_]>::len));
                self.close_input();
                true
            }
        }
    }

    /// Shows what a command of the line did. Over a range it counts the
    /// tasks it passed over as a key does.
    fn show_inline(
        &mut self,
        (mut inline, clock): (Inline, Clock),
        words: &[String],
        chosen: Option<usize>,
    ) {
        let none = no_op(&inline);
        let mut left = None;
        if let (Inline::Wrote(outcome), Some(chosen)) = (&mut inline, chosen) {
            left = (!none).then(|| Left::of(outcome));
            summarize(outcome, chosen);
        }
        let left = left.filter(|l| !l.why.is_empty());
        match inline {
            Inline::Wrote(outcome) => {
                let said = self.adopt(*outcome, clock, left.is_some());
                if let Some(left) = left {
                    self.reword(&said, None, left.tail());
                }
            }
            Inline::Read(lines) => {
                self.open_output(&words.join(" "), &lines);
            }
        }
        if none {
            self.message.tone = messages::Tone::Alert;
        }
    }

    /// Shows an error above the prompt, which stays open with its text
    /// unless the list it was aimed at changed.
    fn fail_line(&mut self, e: &Error) {
        self.fail(e);
        if self.message.looks() {
            self.close_input();
        }
    }

    /// `:undo` and `:redo`: the keys' own steps. A step that met a busy
    /// lock leaves the line open with its text, to try it again.
    fn rewind_line(&mut self, way: Way) -> bool {
        let text = self
            .line
            .as_ref()
            .map_or_default(|l| l.field.text().to_owned());
        self.close_input();
        let busy = self.step(way);
        if busy {
            self.start_line(&text);
        }
        !busy
    }

    /// `:sort [FIELD]`: orders the view; without a field, as the file.
    fn sort_line(&mut self, args: &[String]) -> errs::Result<()> {
        let field = match args {
            [] => "manual",
            [one] => one.as_str(),
            _ => return Err(usage(Tui::SortOneField)),
        };
        let Some(sort) = SortField::parse(field) else {
            let names = SortField::NAMES.map(String::from).to_vec();
            let why = Invalid::NotOneOf(field.into(), names).into();
            return Err(invalid("sort", why));
        };
        self.sort = sort;
        self.reshow();
        Ok(())
    }

    /// `:theme NAME`: switches the colours at once. Without a name it
    /// opens the theme picker.
    fn theme_line(&mut self, args: &[String]) -> errs::Result<()> {
        let name = match args {
            [] => {
                self.open_themes();
                return Ok(());
            }
            [name] => name,
            _ => return Err(usage(Tui::ThemeOneName)),
        };
        let (themes, cwd) = (&self.deps.themes, &self.deps.cwd);
        let no_config = self.deps.config.no_config;
        if !theme::names(themes, cwd, no_config).contains(name) {
            return Err(invalid("theme", Tui::NoTheme(name.clone()).into()));
        }
        self.show_theme(name);
        self.deps.config.theme.clone_from(name);
        self.say_alike();
        Ok(())
    }
}

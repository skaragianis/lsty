//! The command table: names, aliases and the options each command
//! takes.

use std::{cell::Cell, path::Path};

use lsty_core::{
    case::lower,
    errs::{self, Error},
    list::Snapshot,
    ops::{self, Outcome, Target, Toggle},
    query::Query,
};

use crate::{
    env::Env,
    inline::Places,
    output::Output,
    paint::Painter,
    parse::{Opt, Opts, Parsed, Scope},
    task_json::TaskJson,
};

/// What a handler of `help` or `tui` gets: no list is involved.
pub(crate) struct Bare<'a, 'e> {
    /// The process's streams, variables and hooks.
    pub env: &'a mut Env<'e>,
    /// The command line.
    pub parsed: &'a Parsed,
}

/// What a handler of a command that uses a list gets once the shared
/// steps have succeeded.
pub(crate) struct Call<'a> {
    /// The command being run; `action` and messages use its name.
    pub command: &'static Command,
    /// The home folder, for shortening paths.
    pub home: Option<&'a Path>,
    /// The command line.
    pub parsed: &'a Parsed,
    /// What operations run against: the files, the configuration, the
    /// clock and who is acting.
    pub ops: ops::Env<'a>,
    /// Colours the human output; off when stdout is not coloured.
    pub paint: Painter,
    /// The places of the tasks of the list a caller shows, which numbers
    /// stand for; none for the command line, whose numbers are file lines.
    pub places: Option<&'a Places>,
    /// The tasks a caller selected, which are the command's only tasks;
    /// `None` when it selected none, as the command line does, and never
    /// an empty list.
    pub tasks: Option<&'a [Target]>,
    /// Whether `TODOTXT_VERBOSE` not above 0 leaves out confirmations.
    pub quiet: bool,
    /// The refusal of an agent's number, when an id finds each task, with
    /// the list it was read from: told only when the call meets no other.
    pub by_number: Cell<Option<(Snapshot, Error)>>,
}

impl Call<'_> {
    /// Whether the option was given.
    pub(crate) fn has(&self, opt: Opt) -> bool {
        self.parsed.opts.has(opt)
    }

    /// On when `on` was given, off when `off` was, and the
    /// configuration's when neither.
    pub(crate) fn toggle(&self, on: Opt, off: Opt) -> Toggle {
        if self.has(on) {
            Toggle::On
        } else if self.has(off) {
            Toggle::Off
        } else {
            Toggle::Config
        }
    }

    /// The first value of the option.
    pub(crate) fn option(&self, opt: Opt) -> Option<&str> {
        self.parsed.opts.first(opt)
    }

    /// Whether the output is the JSON envelope.
    pub(crate) fn json(&self) -> bool {
        self.has(Opt::Json)
    }

    /// Reads both files under shared locks.
    pub(crate) fn load(&self) -> errs::Result<Snapshot> {
        self.ops.load()
    }

    /// Renders the tasks of a snapshot as JSON objects and facts.
    pub(crate) fn task_json<'a>(&'a self, snap: &'a Snapshot) -> TaskJson<'a> {
        TaskJson {
            snap,
            home: self.home,
        }
    }

    pub(crate) fn parse_query(&self, args: &[String]) -> errs::Result<Query> {
        let filter = match self.option(Opt::Filter) {
            Some(text) => Query::parse(text)?,
            None => Query::default(),
        };
        Ok(Query::and([filter, Query::parse_args(args)?]))
    }
}

/// The function of a command that hands back only what it prints.
type ReadHandler = fn(&Call<'_>) -> errs::Result<Output>;

/// What a write did, and what it prints.
pub(crate) struct Written {
    /// What the command prints.
    pub output: Output,
    /// What the operation did.
    pub outcome: Outcome,
}

/// The function of a command that also hands back the `Outcome`.
type WriteHandler = fn(&Call<'_>) -> errs::Result<Written>;

/// The function of a command that needs the process's editor, opener or
/// terminal.
type TtyHandler = fn(&Call<'_>, &Env<'_>) -> errs::Result<Output>;

/// The function of a command that touches no list.
pub(crate) type BareHandler = fn(&mut Bare<'_, '_>) -> errs::Result<Output>;

/// Runs one command after the shared steps.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Handler {
    /// Hands back only what it prints.
    Read(ReadHandler),
    /// Also hands back the `Outcome` of the operation.
    Write(WriteHandler),
    /// Needs the process's hooks, so only the process runs it.
    Tty(TtyHandler),
    /// Needs the process's watch on the files, but no terminal.
    Watch(TtyHandler),
    /// A command that touches no list.
    Bare(BareHandler),
    /// The TUI, which the binary supplies.
    Tui,
}

/// One row of the command table.
#[derive(Debug)]
pub(crate) struct Command {
    /// The canonical name, which `action` and messages use.
    pub name: &'static str,
    /// Other names the command answers to.
    pub aliases: &'static [&'static str],
    /// Whether the shared guards treat the command as a write (`--create`,
    /// an identity without a terminal, ids for agents); `next --start` is
    /// checked on its own through `writes_with`.
    pub writes: bool,
    /// Whether the command acts on tasks named by references, which a
    /// caller can also give as typed targets.
    pub tasks: bool,
    /// The text after `lsty ` in `usage: lsty …`.
    pub synopsis: &'static str,
    /// One sentence on what the command does.
    pub about: &'static str,
    /// The options beyond the common ones.
    pub opts: &'static [Opt],
    /// What runs the command.
    pub handler: Handler,
}

impl Command {
    /// The name and the aliases.
    pub(crate) fn names(&self) -> impl Iterator<Item = &'static str> {
        [self.name].into_iter().chain(self.aliases.iter().copied())
    }

    /// Whether a caller that is not the process can run it: it needs no
    /// editor, opener, pager or terminal of its own.
    pub(crate) const fn inline(&self) -> bool {
        matches!(self.handler, Handler::Read(_) | Handler::Write(_))
    }

    /// Whether the command writes for these options: it is a write, or
    /// `next` with `--start`.
    pub(crate) fn writes_with(&self, opts: &Opts) -> bool {
        self.writes || opts.has(Opt::Start)
    }

    /// Whether the command accepts `--option`.
    pub(crate) fn takes(&self, option: Opt) -> bool {
        match option.scope() {
            Scope::Always => true,
            Scope::Json => {
                self.inline() || matches!(self.handler, Handler::Watch(_))
            }
            Scope::Identity => {
                !matches!(self.handler, Handler::Bare(_) | Handler::Tui)
            }
            Scope::Create => self.writes || self.opts.contains(&Opt::Start),
            Scope::Own => self.opts.contains(&option),
        }
    }
}

const ADD: &[Opt] = &[
    Opt::Top,
    Opt::After,
    Opt::Before,
    Opt::Blocks,
    Opt::Pri,
    Opt::Date,
    Opt::NoDate,
    Opt::IfAbsent,
    Opt::Id,
    Opt::PrintId,
    Opt::Expect,
];
const DO: &[Opt] = &[
    Opt::Expect,
    Opt::Takeover,
    Opt::IgnoreBlocked,
    Opt::Archive,
    Opt::NoArchive,
];
const LIST: &[Opt] = &[Opt::Filter, Opt::Sort, Opt::Raw];
const LISTED: &[Opt] = &[Opt::Filter];

/// The `writes` column: `WRITE` for a command the shared guards treat as
/// a write, `UNGUARDED` for one they let pass.
const WRITE: bool = true;
const UNGUARDED: bool = false;

/// The name of the `command` row, which parsing looks for.
pub(crate) const COMMAND: &str = "command";

/// Every command, in the order `lsty help` lists them.
pub(crate) static COMMANDS: [Command; 42] = [
    Command {
        name: "add",
        aliases: &["a"],
        writes: WRITE,
        tasks: false,
        synopsis: "add TEXT…",
        about: "Adds a task at the end of the list.",
        opts: ADD,
        handler: Handler::Write(crate::add::add),
    },
    Command {
        name: "addm",
        aliases: &[],
        writes: WRITE,
        tasks: false,
        synopsis: "addm TEXT…",
        about: "Adds one task per line of the text, in one write.",
        opts: ADD,
        handler: Handler::Write(crate::add::addm),
    },
    Command {
        name: "append",
        aliases: &["app"],
        writes: WRITE,
        tasks: true,
        synopsis: "append REFS TEXT…",
        about: "Adds text at the end of each task, before an id that ends it.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::append),
    },
    Command {
        name: "prepend",
        aliases: &["prep"],
        writes: WRITE,
        tasks: true,
        synopsis: "prepend REFS TEXT…",
        about: "Adds text at the beginning of each task.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::prepend),
    },
    Command {
        name: "replace",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "replace REFS TEXT…",
        about: "Gives each task new text; keeps its id and claim.",
        opts: &[Opt::Expect, Opt::Takeover],
        handler: Handler::Write(crate::edit::replace),
    },
    Command {
        name: "del",
        aliases: &["rm"],
        writes: WRITE,
        tasks: true,
        synopsis: "del REFS [TERM…]",
        about: "Deletes tasks, or a whole-word term in them.",
        opts: &[Opt::Expect, Opt::Takeover],
        handler: Handler::Write(crate::edit::del),
    },
    Command {
        name: "do",
        aliases: &["done"],
        writes: WRITE,
        tasks: true,
        synopsis: "do REFS…",
        about: "Marks tasks as done; recurring ones spawn the next.",
        opts: DO,
        handler: Handler::Write(crate::lifecycle::finish),
    },
    Command {
        name: "wontdo",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "wontdo REFS…",
        about: "Marks tasks as decided against; agents only when told to.",
        opts: &[Opt::Expect, Opt::Takeover, Opt::Archive, Opt::NoArchive],
        handler: Handler::Write(crate::lifecycle::wontdo),
    },
    Command {
        name: "pri",
        aliases: &["p"],
        writes: WRITE,
        tasks: true,
        synopsis: "pri REFS PRIORITY [REFS PRIORITY…]",
        about: "Sets the priority of tasks.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::pri),
    },
    Command {
        name: "depri",
        aliases: &["dp"],
        writes: WRITE,
        tasks: true,
        synopsis: "depri REFS…",
        about: "Removes the priority of tasks.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::depri),
    },
    Command {
        name: "ls",
        aliases: &["list"],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "ls [TERM…]",
        about: "Lists the tasks.",
        opts: LIST,
        handler: Handler::Read(crate::read::ls),
    },
    Command {
        name: "lsa",
        aliases: &["listall"],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "lsa [TERM…]",
        about: "Lists every task, done ones and the done file too.",
        opts: LIST,
        handler: Handler::Read(crate::read::lsa),
    },
    Command {
        name: "lsp",
        aliases: &["listpri"],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "lsp [PRIORITIES] [TERM…]",
        about: "Lists the tasks that have a priority.",
        opts: LIST,
        handler: Handler::Read(crate::read::lsp),
    },
    Command {
        name: "lsc",
        aliases: &["listcon"],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "lsc [TERM…]",
        about: "Lists the contexts in use.",
        opts: LISTED,
        handler: Handler::Read(crate::read::lsc),
    },
    Command {
        name: "lsprj",
        aliases: &["listproj"],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "lsprj [TERM…]",
        about: "Lists the projects in use.",
        opts: LISTED,
        handler: Handler::Read(crate::read::lsprj),
    },
    Command {
        name: "archive",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "archive [REFS…]",
        about: "Moves the named or all done tasks to the done file.",
        opts: &[],
        handler: Handler::Write(crate::lifecycle::archive),
    },
    Command {
        name: "report",
        aliases: &[],
        writes: WRITE,
        tasks: false,
        synopsis: "report",
        about: "Archives, then logs the task counts to report.txt when they changed.",
        opts: &[],
        handler: Handler::Write(crate::lifecycle::report),
    },
    Command {
        name: "deduplicate",
        aliases: &[],
        writes: WRITE,
        tasks: false,
        synopsis: "deduplicate",
        about: "Blanks the later copies of identical tasks.",
        opts: &[],
        handler: Handler::Write(crate::lifecycle::deduplicate),
    },
    Command {
        name: "help",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "help [COMMAND…|TOPIC]",
        about: "Describes the commands, or a topic: keys, themes.",
        opts: &[Opt::Agent],
        handler: Handler::Bare(crate::help::help),
    },
    Command {
        name: "completions",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "completions SHELL",
        about: "Prints the completion script of bash, zsh or fish.",
        opts: &[],
        handler: Handler::Bare(crate::completions::completions),
    },
    Command {
        name: "shorthelp",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "shorthelp",
        about: "Prints the usage, as lsty -h does.",
        opts: &[],
        handler: Handler::Bare(crate::help::shorthelp),
    },
    Command {
        name: COMMAND,
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "command ACTION [ARGS…]",
        about: "Runs the built-in ACTION.",
        opts: &[],
        handler: Handler::Bare(crate::help::command),
    },
    Command {
        name: "listaddons",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "listaddons",
        about: "Prints nothing: there are no add-ons.",
        opts: &[],
        handler: Handler::Bare(|_| Ok(Output::default())),
    },
    Command {
        name: "reopen",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "reopen REFS…",
        about: "Returns done tasks to whoever finished them.",
        opts: &[Opt::Expect, Opt::Takeover],
        handler: Handler::Write(crate::lifecycle::reopen),
    },
    Command {
        name: "id",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "id REFS [ID]",
        about: "Gives a task an id, or checks the one it has.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::id),
    },
    Command {
        name: "due",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "due REFS DATE",
        about: "Sets the due date of tasks.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::due),
    },
    Command {
        name: "tag",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "tag REFS TAG…",
        about: "Sets tags on tasks.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::tag),
    },
    Command {
        name: "untag",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "untag REFS TAG…",
        about: "Removes tags from tasks.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::edit::untag),
    },
    Command {
        name: "up",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "up REFS [N]",
        about: "Moves tasks up the list.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::moves::up),
    },
    Command {
        name: "down",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "down REFS [N]",
        about: "Moves tasks down the list.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::moves::down),
    },
    Command {
        name: "reorder",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "reorder REFS POS | --after REF | --before REF",
        about: "Moves tasks to a position, or next to another task.",
        opts: &[Opt::Expect, Opt::After, Opt::Before],
        handler: Handler::Write(crate::moves::reorder),
    },
    Command {
        name: "restore",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "restore REFS…",
        about: "Brings archived tasks back to the todo file.",
        opts: &[Opt::Expect, Opt::Takeover],
        handler: Handler::Write(crate::lifecycle::restore),
    },
    Command {
        name: "edit",
        aliases: &[],
        writes: WRITE,
        tasks: false,
        synopsis: "edit REF",
        about: "Edits one task in $EDITOR.",
        opts: &[Opt::Expect, Opt::Takeover],
        handler: Handler::Tty(crate::editor::edit),
    },
    Command {
        name: "open",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "open REF [N]",
        about: "Opens a file: link, relative to the todo file's folder, or a URL.",
        opts: &[Opt::Expect],
        handler: Handler::Tty(crate::open::open),
    },
    Command {
        name: "show",
        aliases: &[],
        writes: UNGUARDED,
        tasks: true,
        synopsis: "show REFS…",
        about: "Shows tasks with their facts.",
        opts: &[Opt::Raw, Opt::Expect],
        handler: Handler::Read(crate::show::show),
    },
    Command {
        name: "dep",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "dep REFS on REFS",
        about: "Makes tasks wait for the prerequisites.",
        opts: &[Opt::Expect, Opt::Id],
        handler: Handler::Write(crate::deps::dep),
    },
    Command {
        name: "undep",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "undep REFS on REFS",
        about: "Removes prerequisites from tasks.",
        opts: &[Opt::Expect],
        handler: Handler::Write(crate::deps::undep),
    },
    Command {
        name: "start",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "start REFS…",
        about: "Claims tasks: they are underway and yours.",
        opts: &[Opt::Expect, Opt::Takeover],
        handler: Handler::Write(crate::lifecycle::start),
    },
    Command {
        name: "stop",
        aliases: &[],
        writes: WRITE,
        tasks: true,
        synopsis: "stop REFS…",
        about: "Ends a claim.",
        opts: &[Opt::Expect, Opt::Takeover],
        handler: Handler::Write(crate::lifecycle::stop),
    },
    Command {
        name: "next",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "next [--start]",
        about: "Shows the task to work on; --start claims it.",
        opts: &[Opt::Start, Opt::Filter, Opt::Sort, Opt::PrintId],
        handler: Handler::Read(crate::next::next),
    },
    Command {
        name: "wait",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "wait IDS…",
        about: "Returns when one of the tasks changes, or at once if one is done; check them before acting.",
        opts: &[Opt::Timeout],
        handler: Handler::Watch(crate::wait::wait),
    },
    Command {
        name: "tui",
        aliases: &[],
        writes: UNGUARDED,
        tasks: false,
        synopsis: "tui [FILE]",
        about: "Opens the list in the TUI.",
        opts: &[],
        handler: Handler::Tui,
    },
];

/// The `tui` row, the last of the table.
pub(crate) static TUI: &Command = &COMMANDS[COMMANDS.len() - 1];

/// The row of `table` whose name or alias is `name`, in any case.
pub(crate) fn find_in<'a>(
    table: &'a [Command],
    name: &str,
) -> Option<&'a Command> {
    let name = lower(name);
    table
        .iter()
        .find(|c| c.name == name || c.aliases.contains(&name.as_str()))
}

/// The command `name` stands for, in any case.
pub(crate) fn find(name: &str) -> Option<&'static Command> {
    find_in(&COMMANDS, name)
}

//! Commands run for a caller that shows the result itself, as the `:`
//! line of the TUI does: the human acts, nothing is printed, and a write
//! hands back what the operation did.

use std::{collections::HashMap, io::BufRead, path::Path};

use lsty_core::{
    errs::{At, Code, Error, Field, Result, quote},
    ops::{self, Actor, Outcome, Target},
};

use crate::{
    commands::{self, Call, Handler},
    identity,
    output::Output,
    paint::Painter,
    parse::{self, Opt, Opts},
};

/// The options that say how the process prints or who acts, which a
/// caller that does both itself refuses.
const REFUSED: [Opt; 11] = [
    Opt::Owner,
    Opt::Human,
    Opt::Json,
    Opt::Raw,
    Opt::PrintId,
    Opt::File,
    Opt::NoConfig,
    Opt::Color,
    Opt::Create,
    Opt::Help,
    Opt::Version,
];

/// The place each task a caller shows has in its list, by its line: what
/// its numbers mean, in place of file lines.
pub type Places = HashMap<At, usize>;

/// What the caller shows.
#[derive(Debug, Default)]
pub struct Shown<'a> {
    /// The place of each task.
    pub places: Places,
    /// The tasks it selected, never none of them: a command that takes
    /// tasks acts on these alone, and a command that takes none refuses
    /// them.
    pub tasks: Option<&'a [Target]>,
}

/// What a command run inline did.
#[derive(Debug)]
pub enum Inline {
    /// A read: what it prints, one line each, as bytes.
    Read(Vec<Vec<u8>>),
    /// A write: what the operation did.
    Wrote(Box<Outcome>),
}

/// The commands that run inline, each with its aliases.
pub fn inline_names() -> Vec<&'static str> {
    let inline = commands::COMMANDS.iter().filter(|c| c.inline());
    inline.flat_map(commands::Command::names).collect()
}

/// The name of the command that runs inline and that `name`, or one of
/// its aliases, stands for.
pub fn inline_command(name: &str) -> Option<&'static str> {
    commands::find(name).filter(|c| c.inline()).map(|c| c.name)
}

/// The synopsis and summary of every command that runs inline.
pub fn inline_commands() -> impl Iterator<Item = (&'static str, &'static str)>
{
    commands::COMMANDS
        .iter()
        .filter(|c| c.inline())
        .map(|c| (c.synopsis, c.about))
}

/// The options, as written, that the command called `name` takes when it
/// runs inline.
pub fn inline_options(name: &str) -> Vec<String> {
    let Some(command) = commands::find(name) else {
        return Vec::new();
    };
    if !command.inline() {
        return Vec::new();
    }
    command
        .opts
        .iter()
        .filter(|opt| !REFUSED.contains(opt))
        .map(|opt| format!("--{}", opt.name()))
        .collect()
}

/// The words after its name of a command that takes no selected tasks.
pub(crate) const TAKES_NO_TASKS: &str = " takes no selected tasks";

/// The refusal of selected tasks by a command that takes none.
pub fn takes_no_tasks(name: &str) -> Error {
    Error::new(Code::Usage, format!("{name}{TAKES_NO_TASKS}"))
}

/// Runs the command given as `words` as the human, with the files, the
/// configuration, the clock and the way to wait for the lock of `env`.
/// It prints nothing. A bare number it is given is the place of a task in
/// `shown.places`, and the tasks it shows are numbered by their place. The
/// `shown.tasks` are the only tasks of a command that takes tasks.
///
/// # Errors
///
/// A usage error for an option that is not available, or for what the
/// parser, the command or its operation refuses.
pub fn run_inline(
    env: &ops::Env<'_>,
    home: Option<&Path>,
    words: &[String],
    shown: &Shown<'_>,
) -> Result<Inline> {
    let (parsed, parsing) = parse::parse(words);
    refuse_options(&parsed.opts)?;
    parsing?;
    let Some(command) = parsed.command else {
        return Err(unknown_first(&parsed.args));
    };
    identity::refuse_start(&parsed.opts)?;
    match shown.tasks {
        Some([]) => return Err(parse::needs()),
        Some(_) if !command.tasks => return Err(takes_no_tasks(command.name)),
        _ => {}
    }
    let call = Call {
        command,
        home,
        parsed: &parsed,
        ops: ops::Env {
            actor: Actor::Human,
            ..env.clone()
        },
        paint: Painter::off(),
        places: Some(&shown.places),
        tasks: shown.tasks,
        quiet: false,
    };
    let result = match command.handler {
        Handler::Read(handler) => {
            handler(&call).map(|r| Inline::Read(lines_of(r)))
        }
        Handler::Write(handler) => {
            handler(&call).map(|w| Inline::Wrote(Box::new(w.outcome)))
        }
        Handler::Tty(_)
        | Handler::Watch(_)
        | Handler::Bare(_)
        | Handler::Tui => Err(unknown(command.name)),
    };
    result.map_err(|e| parse::with_generic_synopsis(e, command))
}

fn refuse_options(opts: &Opts) -> Result<()> {
    match REFUSED.iter().find(|opt| opts.has(**opt)) {
        Some(opt) => Err(Error::new(
            Code::Usage,
            format!("--{} is not available in the TUI", opt.name()),
        )),
        None => Ok(()),
    }
}

fn unknown_first(args: &[String]) -> Error {
    match args.first() {
        Some(name) => unknown(name),
        None => Error::new(Code::Usage, "missing command"),
    }
}

pub(crate) const UNKNOWN_COMMAND: &str = "unknown command ";

pub(crate) fn unknown(name: &str) -> Error {
    Error::new(
        Code::UnknownCommand,
        format!("{UNKNOWN_COMMAND}{}", quote(name)),
    )
    .with_field("command", Field::Str(name.to_owned()))
}

/// The lines of an output, with those of its stream read into memory.
fn lines_of(output: Output) -> Vec<Vec<u8>> {
    let mut lines = output.lines;
    if let Some(stream) = output.stream {
        let mut text = Vec::new();
        // A vector takes every write.
        stream(&mut text).ok();
        lines.extend(BufRead::split(&text[..], b'\n').map_while(Result::ok));
    }
    lines
}

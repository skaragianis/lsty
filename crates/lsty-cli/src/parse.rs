//! The command line: options, arguments and the first command.

use std::collections::BTreeMap;

use lsty_core::{
    errs::{
        Code, Error, Fail, Field, Hint, Invalid, Lsty, Msg, Result, Usage,
        help_hint, shell_word,
    },
    list::SortField,
};

use crate::{
    commands::{self, Command},
    tty::ColorMode,
};

/// How an option takes its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    /// No value.
    Nothing,
    /// The next token, whatever it starts with, or `=value`.
    Value,
    /// `=value` only.
    Attached,
}

/// Which commands take an option.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Scope {
    /// Every command.
    Always,
    /// The commands that print JSON.
    Json,
    /// The commands that act as someone.
    Identity,
    /// The commands that write.
    Create,
    /// Only the commands that list it.
    Own,
}

/// Declares [`Opt`], one variant per long option with its name, how it takes
/// a value, its usage tail, its sentence and which commands take it. The
/// variants are in alphabetical order of the names.
macro_rules! options {
    ($(
        $variant:ident => (
            $name:literal, $takes:ident, $tail:literal, $about:literal,
            $scope:ident
        );
    )*) => {
        /// A long option.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum Opt {
            $(
                #[doc = concat!("`--", $name, "`")]
                $variant,
            )*
        }

        impl Opt {
            /// Every option, in alphabetical order of the names.
            pub(crate) const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The name after the dashes.
            pub(crate) const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// What follows the name in the usage text.
            pub(crate) const fn tail(self) -> &'static str {
                match self {
                    $(Self::$variant => $tail,)*
                }
            }

            /// What the option does.
            pub(crate) const fn about(self) -> &'static str {
                match self {
                    $(Self::$variant => $about,)*
                }
            }

            /// Which commands take the option.
            pub(crate) const fn scope(self) -> Scope {
                match self {
                    $(Self::$variant => Scope::$scope,)*
                }
            }

            /// How the option takes its value.
            pub(crate) const fn takes(self) -> Takes {
                match self {
                    $(Self::$variant => Takes::$takes,)*
                }
            }
        }
    };
}

options! {
    After => ("after", Value, " REF", "place after this task", Own);
    Agent => ("agent", Nothing, "", "print the guide for LLM agents", Own);
    Archive => ("archive", Nothing, "", "move the done task to the done file", Own);
    Before => ("before", Value, " REF", "place before this task", Own);
    Blocks => ("blocks", Value, " REF", "make this task wait for the new one", Own);
    Color => ("color", Value, " MODE", "auto, always or never", Always);
    Create => ("create", Nothing, "", "create the todo file when it is missing", Create);
    Date => ("date", Nothing, "", "stamp the creation date", Own);
    Expect => ("expect", Value, " TEXT", "refuse unless the task holds TEXT", Own);
    File => ("file", Value, " PATH", "use this todo file", Always);
    Filter => ("filter", Value, " QUERY", "keep the tasks that match", Own);
    Help => ("help", Nothing, ", -h", "print this help", Always);
    Human => ("human", Nothing, "", "act as the human", Identity);
    Id => ("id", Attached, "[=ID]", "give the task an id; only the human chooses ID", Own);
    IfAbsent => ("if-absent", Nothing, "", "add only when no open task has the text", Own);
    IgnoreBlocked => ("ignore-blocked", Nothing, "", "go on although the task is blocked", Own);
    Json => ("json", Nothing, "", "print the result as JSON", Json);
    NoArchive => ("no-archive", Nothing, "", "leave the done task in the todo file", Own);
    NoConfig => ("no-config", Nothing, "", "ignore config.toml and the config file of todo.sh", Always);
    NoDate => ("no-date", Nothing, "", "do not stamp the creation date", Own);
    Owner => ("owner", Value, " NAME", "act as this agent", Identity);
    Pri => ("pri", Value, " LETTER", "give the new task this priority", Own);
    PrintId => ("print-id", Nothing, "", "print only the id, one per line; the rest goes to stderr", Own);
    Raw => ("raw", Nothing, "", "print the lines as they are in the file, control characters included", Own);
    Sort => ("sort", Value, " FIELD", "order the tasks by this field", Own);
    Start => ("start", Nothing, "", "claim the task", Own);
    Takeover => ("takeover", Nothing, "", "act on a task that another actor holds", Own);
    Timeout => ("timeout", Value, " DURATION", "stop waiting after DURATION (default 1h, 0: no limit)", Own);
    Top => ("top", Nothing, "", "place at the top of the list", Own);
    Version => ("version", Nothing, ", -V", "print the version", Always);
}

impl Opt {
    /// The option called `name`.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|o| o.name() == name)
    }
}

/// The short option that takes the next word: the config file of todo.sh.
pub(crate) const CONFIG_SHORT: char = 'd';

/// The parts of a listing line that `-@`, `-+` and `-P` hide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hide {
    pub contexts: bool,
    pub projects: bool,
    pub priority: bool,
}

/// What the short options before the command ask for; the last of a
/// pair wins.
#[derive(Default)]
struct Shorts {
    archive: Option<bool>,
    date: Option<bool>,
    color: Option<bool>,
    hide: Hide,
    config: Option<String>,
}

const EXCLUSIVE: [[Opt; 2]; 5] = [
    [Opt::Archive, Opt::NoArchive],
    [Opt::Date, Opt::NoDate],
    [Opt::Owner, Opt::Human],
    [Opt::Json, Opt::Raw],
    [Opt::Json, Opt::PrintId],
];
const POSITIONS: [Opt; 3] = [Opt::Top, Opt::After, Opt::Before];

/// The options of a command line: option to values, `""` for a flag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Opts(BTreeMap<Opt, Vec<String>>);

impl Opts {
    /// Whether the option was given.
    pub(crate) fn has(&self, opt: Opt) -> bool {
        self.0.contains_key(&opt)
    }

    /// The first value of the option; `Some("")` for a flag.
    pub(crate) fn first(&self, opt: Opt) -> Option<&str> {
        self.0.get(&opt)?.first().map(String::as_str)
    }

    /// Every value of the option, in order.
    pub(crate) fn all(&self, opt: Opt) -> &[String] {
        self.0.get(&opt).map_or(&[], Vec::as_slice)
    }

    /// The options given, in alphabetical order of their names.
    pub(crate) fn given(&self) -> impl Iterator<Item = Opt> {
        self.0.keys().copied()
    }
}

/// A command line split into command, arguments and options.
#[derive(Clone, Debug)]
pub(crate) struct Parsed {
    /// The command; `None` when the first argument is not one.
    pub command: Option<&'static Command>,
    /// The positional arguments, without the command.
    pub args: Vec<String>,
    /// The options.
    pub opts: Opts,
    /// `--color`; `auto` when it is not given.
    pub color: ColorMode,
    /// What `-@`, `-+` and `-P` hide in a plain listing.
    pub hide: Hide,
    /// `-d`: the config file of todo.sh.
    pub config: Option<String>,
    /// What the last token is.
    pub last: Last,
}

impl Parsed {
    /// The options of the line that choose its list (`--file`, `-d` and
    /// `--no-config`), as words: what another call needs to reach it.
    pub(crate) fn list_words(&self) -> Vec<String> {
        let mut words = Vec::new();
        if let Some(file) = self.opts.first(Opt::File) {
            words.extend(["--file".into(), file.to_owned()]);
        }
        if let Some(config) = &self.config {
            words.extend([format!("-{CONFIG_SHORT}"), config.clone()]);
        }
        if self.opts.has(Opt::NoConfig) {
            words.push("--no-config".into());
        }
        words
    }

    /// How a command lsty suggests starts, so that it runs as printed:
    /// `lsty `, then the options of the line that choose its list and, when
    /// its command takes them, its actor (`--owner`, `--human`).
    pub(crate) fn lsty(&self) -> Lsty {
        #[cfg(test)]
        SPELLED.with(|n| n.set(n.get() + 1));
        let mut words = self.list_words();
        if self.command.is_some_and(|c| c.takes(Opt::Owner)) {
            if let Some(owner) = self.opts.first(Opt::Owner) {
                words.extend(["--owner".into(), owner.to_owned()]);
            }
            if self.opts.has(Opt::Human) {
                words.push("--human".into());
            }
        }
        Lsty::cli(words.iter().map(|w| shell_word(w) + " ").collect())
    }
}

#[cfg(test)]
thread_local! {
    /// How many times the start of a command was spelled, so that a test
    /// can hold a write that says no command to none.
    pub(crate) static SPELLED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// What the last token of a line is.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum Last {
    /// A positional word.
    #[default]
    Word,
    /// A word starting with `-`, before any `--`.
    Flag,
    /// A word that looks like an option, after `--`: text.
    Text,
    /// The value of a long option, from this byte of the token.
    Opt(Opt, usize),
    /// The file of `-d`, from this byte of the token.
    Config(usize),
}

/// A usage error with the generic hint.
pub(crate) fn usage(said: impl Into<Msg>) -> Error {
    Error::new(Code::Usage, said).with_hint(help_hint())
}

/// The usage error of a command that lacks an argument.
pub(crate) fn needs() -> Error {
    usage(Usage::MissingArgument)
}

/// The usage error of a command that has an argument too many.
pub(crate) fn too_many() -> Error {
    usage(Usage::TooManyArguments)
}

/// A usage error takes the synopsis of `command` as its hint.
pub(crate) fn with_synopsis(err: Error, command: &Command) -> Error {
    if err.code() == Code::Usage {
        err.with_hint(Hint::Usage(command.synopsis))
    } else {
        err
    }
}

/// Like [`with_synopsis`], but keeps a hint the error has of its own.
pub(crate) fn with_generic_synopsis(err: Error, command: &Command) -> Error {
    if err.hint_said() == Some(&help_hint()) {
        with_synopsis(err, command)
    } else {
        err
    }
}

/// Splits `tokens` into a [`Parsed`]. On error it returns what it read
/// with the first error.
pub(crate) fn parse(tokens: &[String]) -> (Parsed, Result<()>) {
    let mut scan = Scanner::default();
    scan.scan(tokens);
    let shorts = std::mem::take(&mut scan.shorts);
    if let Some(always) = shorts.color
        && !scan.opts.has(Opt::Color)
    {
        let mode = if always { "always" } else { "never" };
        scan.opts.0.insert(Opt::Color, vec![mode.to_owned()]);
    }
    let color = scan
        .opts
        .first(Opt::Color)
        .and_then(ColorMode::parse)
        .unwrap_or(ColorMode::Auto);
    let mut command = scan.args.first().and_then(|a| commands::find(a));
    let mut lead = usize::from(command.is_some());
    if command.is_some_and(|c| c.name == commands::COMMAND) {
        // `command ACTION …` runs the built-in; with no built-in to run,
        // the `command` row stays and refuses.
        let action = scan.args.get(1).and_then(|a| commands::find(a));
        if let Some(action) = action.filter(|c| c.name != commands::COMMAND) {
            command = Some(action);
            lead = 2;
        }
    }
    let mut parsed = Parsed {
        command,
        args: scan.args,
        opts: scan.opts,
        color,
        hide: shorts.hide,
        config: shorts.config,
        last: scan.last,
    };
    if let Some(c) = command {
        // A short option reaches only a command that takes the long one.
        let pairs = [
            (shorts.archive, Opt::Archive, Opt::NoArchive),
            (shorts.date, Opt::Date, Opt::NoDate),
        ];
        for (set, yes, no) in pairs {
            let opt = if set == Some(true) { yes } else { no };
            if set.is_some()
                && c.takes(opt)
                && !parsed.opts.has(yes)
                && !parsed.opts.has(no)
            {
                parsed.opts.0.insert(opt, vec![String::new()]);
            }
        }
    }
    let result = scan
        .error
        .map_or(Ok(()), Err)
        .and_then(|()| {
            command.map_or(Ok(()), |c| check_taken(c, &parsed.opts))
        })
        .and_then(|()| check_common(&parsed.opts))
        .map_err(|e| command.into_iter().fold(e, with_synopsis));
    parsed.args.drain(..lead);
    (parsed, result)
}

#[derive(Default)]
struct Scanner {
    args: Vec<String>,
    opts: Opts,
    only_args: bool,
    last: Last,
    shorts: Shorts,
    error: Option<Error>,
}

impl Scanner {
    fn fail(&mut self, failed: impl Into<Msg>) {
        if self.error.is_none() {
            self.error = Some(usage(failed));
        }
    }

    fn scan(&mut self, tokens: &[String]) {
        let mut at = 0;
        while let Some(token) = tokens.get(at) {
            at += 1;
            let dash = token.starts_with('-');
            self.last = match (dash, self.only_args) {
                (false, _) => Last::Word,
                (true, false) => Last::Flag,
                (true, true) => Last::Text,
            };
            let word = token.len() < 2
                || !dash
                || (!self.args.is_empty()
                    && !token.starts_with("--")
                    && token != "-h");
            if self.only_args || word {
                self.args.push(token.clone());
            } else if token == "--" {
                self.only_args = true;
            } else if let Some(body) = token.strip_prefix("--") {
                at += self.long(body, tokens.get(at));
            } else {
                at += self.short(token, tokens.get(at));
            }
        }
    }

    /// Reads `-` and letters. Before the command the letters combine, as
    /// in `-ft`; after it `scan` passes only `-h`, any other word is text.
    /// Returns how many following tokens it took.
    fn short(&mut self, token: &str, next: Option<&String>) -> usize {
        let letters = &token[1..];
        for (at, c) in letters.char_indices() {
            let s = &mut self.shorts;
            match c {
                'A' | 'a' => s.archive = Some(c == 'A'),
                't' | 'T' => s.date = Some(c == 't'),
                'c' | 'p' => s.color = Some(c == 'c'),
                '@' => s.hide.contexts ^= true,
                '+' => s.hide.projects ^= true,
                'P' => s.hide.priority ^= true,
                'f' | 'N' | 'v' | 'x' => {}
                'n' => {
                    self.fail(Usage::NoN(None));
                    return 0;
                }
                CONFIG_SHORT => {
                    return self.config_file(&letters[at + 1..], at + 2, next);
                }
                'h' => self.add(Opt::Help, String::new()),
                'V' => self.add(Opt::Version, String::new()),
                _ => {
                    self.fail(Usage::UnknownOption(token.into()));
                    return 0;
                }
            }
        }
        0
    }

    /// The file of `-d`: the rest of the word, else the next one. Returns
    /// how many following tokens it took.
    fn config_file(
        &mut self,
        rest: &str,
        from: usize,
        next: Option<&String>,
    ) -> usize {
        match (rest, next) {
            ("", None) => self.fail(Usage::NeedsFile),
            ("", Some(file)) => {
                self.last = Last::Config(0);
                self.shorts.config = Some(file.clone());
                return 1;
            }
            _ => {
                self.last = Last::Config(from);
                self.shorts.config = Some(rest.to_owned());
            }
        }
        0
    }

    /// Reads a long option; returns how many following tokens it took.
    fn long(&mut self, body: &str, next: Option<&String>) -> usize {
        let (name, value) = match body.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (body, None),
        };
        let Some(opt) = Opt::from_name(name) else {
            self.fail(Usage::UnknownOption(format!("--{name}")));
            return 0;
        };
        match (opt.takes(), value) {
            (Takes::Nothing, Some(_)) => {
                self.fail(Usage::TakesNoValue(name.into()));
            }
            (Takes::Value, None) => {
                let Some(next) = next else {
                    self.fail(Usage::NeedsValue(name.into()));
                    return 0;
                };
                self.last = Last::Opt(opt, 0);
                self.add(opt, next.clone());
                return 1;
            }
            (Takes::Value, Some(value)) => {
                self.last = Last::Opt(opt, name.len() + 3);
                self.add(opt, value.to_owned());
            }
            (_, value) => self.add(opt, value.unwrap_or("").to_owned()),
        }
        0
    }

    fn add(&mut self, opt: Opt, value: String) {
        if self.opts.has(opt) && opt != Opt::Expect {
            self.fail(Usage::GivenTwice(opt.name().into()));
            return;
        }
        self.opts.0.entry(opt).or_default().push(value);
    }
}

/// The checks that need no command: conflicts and accepted values.
fn check_common(opts: &Opts) -> Result<()> {
    check_conflicts(opts)?;
    check_one_of(opts, Opt::Color, &ColorMode::ALL.map(ColorMode::as_str))?;
    check_one_of(opts, Opt::Sort, &SortField::NAMES)
}

/// Fails on the first option, in alphabetical order, that `command` does
/// not take.
pub(crate) fn check_taken(command: &Command, opts: &Opts) -> Result<()> {
    for opt in opts.given() {
        let create_only_writing =
            opt == Opt::Create && !command.writes_with(opts);
        if !command.takes(opt) || create_only_writing {
            let (name, opt) = (command.name.into(), opt.name().into());
            return Err(usage(Usage::DoesNotTake(name, opt)));
        }
    }
    Ok(())
}

fn check_conflicts(opts: &Opts) -> Result<()> {
    for pair in EXCLUSIVE {
        conflict(opts, &pair)?;
    }
    conflict(opts, &POSITIONS)
}

fn conflict(opts: &Opts, among: &[Opt]) -> Result<()> {
    let mut given = among.iter().filter(|&&o| opts.has(o));
    match (given.next(), given.next()) {
        (Some(a), Some(b)) => {
            Err(usage(Usage::NotTogether(a.name().into(), b.name().into())))
        }
        _ => Ok(()),
    }
}

fn check_one_of(opts: &Opts, opt: Opt, accepted: &[&str]) -> Result<()> {
    let name = opt.name();
    let Some(value) = opts.first(opt) else {
        return Ok(());
    };
    if accepted.contains(&value) {
        return Ok(());
    }
    let names = accepted.iter().map(|&a| a.into()).collect();
    let failed = Invalid::NotOneOf(value.into(), names).into();
    let failed = Fail::Flag(name.into(), Box::new(failed));
    Err(Error::invalid_named(failed, value, accepted)
        .with_field("field", Field::Str(format!("--{name}"))))
}

//! `lsty X`: the shared steps of a command, and what runs when the first
//! argument is not a command.

use std::{
    cell::{Cell, LazyCell},
    ffi::OsString,
    fs,
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
};

use lsty_core::{
    config::{self, Config, Paths, Warning},
    conflicts,
    dates::Clock,
    discover::{self, FileState, Found, FoundBy},
    errs::{self, Code, Drawn, Error, Lsty, Msg, Result, Sys, Usage, Words},
    ops::{self, Actor},
    theme::{self, Profile, Theme},
    todosh::Todosh,
};

use crate::{
    commands::{self, Bare, BareHandler, Call, Command, Handler},
    env::{Env, Stream, TuiArgs},
    help, identity, inline,
    output::{
        self, ENVELOPE_VERSION, Field, Json, Output, Streamer, write_object,
        write_quoted, write_stream,
    },
    paint::Painter,
    parse::{self, Opt, Parsed},
    settings,
    tty::Terminals,
};

/// The text of `lsty -h` and of bare `lsty` without a terminal.
pub(crate) const USAGE_TEXT: &str = "\
lsty (\"listy\"): a todo list you and your agents share.

usage: lsty [FILE]                 open the list in the TUI
       lsty COMMAND [ARGS…]        run a command
       lsty help [COMMAND…]        describe the commands
       lsty help --agent           a guide for LLM agents";

/// Runs one lsty command line and returns the exit code. It never exits
/// and never reads the process except through `env`.
pub fn run(env: Env<'_>) -> u8 {
    let mut session = Session::new(env);
    session.execute()
}

/// The config, and the todo file: its error waits until the warnings are
/// printed.
struct Loaded {
    config: Config,
    found: Result<Found>,
}

struct Session<'a> {
    env: Env<'a>,
    terminals: Terminals,
    parsed: Parsed,
    parse_error: Option<Error>,
    found: Option<Found>,
    /// The painter of a command's output, once a command loaded the theme
    /// and the output's stream is coloured.
    out_painter: Option<Painter>,
    /// The painter of errors and warnings, once it is known.
    err_painter: Option<Painter>,
    /// What todo.sh's config file sets; nothing until a command reads it.
    todosh: Todosh,
    /// `TODOTXT_VERBOSE` not above 0: no confirmations, no footer.
    quiet: bool,
    /// What a refused command read, when its hint quotes a line: let go
    /// once the refusal is printed, under `--json` too.
    read: ops::Kept,
}

impl<'a> Session<'a> {
    fn new(env: Env<'a>) -> Self {
        let terminals = Terminals::new(env.is_tty, env.vars);
        let (parsed, parse_error) = parse_args(&env.args);
        Self {
            env,
            terminals,
            parsed,
            parse_error,
            found: None,
            out_painter: None,
            err_painter: None,
            todosh: Todosh::default(),
            quiet: false,
            read: ops::Kept::default(),
        }
    }

    fn has(&self, option: Opt) -> bool {
        self.parsed.opts.has(option)
    }

    fn execute(&mut self) -> u8 {
        if self.has(Opt::Version) {
            let line = format!("lsty {}", self.env.version);
            return self.print(&line);
        }
        if self.has(Opt::Help) {
            return self.print_help();
        }
        if let Some(err) = self.parse_error.take() {
            return self.refuse(err, &Lsty::CLI);
        }
        self.dispatch()
    }

    /// `--help`: the usage text, or the help of the command it was given
    /// to.
    fn print_help(&mut self) -> u8 {
        let Some(command) = self.parsed.command else {
            return self.print(USAGE_TEXT);
        };
        match help::command_page(&mut self.env, command) {
            Ok(()) => 0,
            Err(e) => self.fail(e),
        }
    }

    fn print(&mut self, line: &str) -> u8 {
        self.env
            .out(&[line.as_bytes()])
            .map_or(errs::EXIT_IO, |()| 0)
    }

    fn dispatch(&mut self) -> u8 {
        if let Some(command) = self.parsed.command {
            return self.run_command(command);
        }
        let args = self.parsed.args.clone();
        match args.as_slice() {
            [] => self.open_checked(true, None),
            [one] if looks_like_file(&self.env.cwd, one) => {
                self.open_checked(false, Some(one))
            }
            [first, ..] => self.fail(unknown_command(first)),
        }
    }

    fn open_checked(&mut self, bare: bool, file: Option<&str>) -> u8 {
        let tui = commands::TUI;
        if let Err(e) = parse::check_taken(tui, &self.parsed.opts) {
            return self.refuse(parse::with_synopsis(e, tui), &Lsty::CLI);
        }
        if bare && !self.terminals.can_run_tui() {
            let wrote = self.env.err(&[USAGE_TEXT.as_bytes()]);
            if wrote.is_err() {
                return errs::EXIT_IO;
            }
        }
        self.open_tui(file)
    }

    fn run_command(&mut self, command: &'static Command) -> u8 {
        let result = match command.handler {
            Handler::Tui => return self.run_tui_command(),
            Handler::Bare(handler) => self.run_bare(handler),
            Handler::Read(handler) => {
                self.run_list(command, |c, _| handler(c))
            }
            Handler::Write(handler) => {
                self.run_list(command, |c, _| handler(c).map(|w| w.output))
            }
            Handler::Tty(handler) => self
                .check_terminals(command.name)
                .and_then(|()| self.run_list(command, handler)),
            Handler::Watch(handler) => self.run_list(command, handler),
        };
        match result {
            Ok(output) => self.emit(output),
            Err(e) => self.fail(parse::with_generic_synopsis(e, command)),
        }
    }

    fn check_terminals(&self, name: &str) -> Result<()> {
        if !self.terminals.has_terminals() {
            return Err(no_tty(Usage::NeedsTerminal(name.into())));
        }
        Ok(())
    }

    fn run_list(
        &mut self,
        command: &'static Command,
        handler: impl FnOnce(&Call<'_>, &Env<'_>) -> Result<Output>,
    ) -> Result<Output> {
        let (config, clock, actor, found) = self.prepare(command)?;
        let paint = self.output_painter(&config, &clock);
        let mut ops = ops::Env::new(&found, &config, &clock);
        ops.create = self.has(Opt::Create);
        ops.actor = actor;
        ops.kept = Some(&self.read);
        let call = Call {
            paint,
            by_number: Cell::default(),
            command,
            home: self.env.home.as_deref(),
            parsed: &self.parsed,
            ops,
            places: None,
            tasks: None,
            quiet: self.quiet,
        };
        handler(&call, &self.env)
    }

    fn run_bare(&mut self, handler: BareHandler) -> Result<Output> {
        handler(&mut Bare {
            env: &mut self.env,
            parsed: &self.parsed,
        })
    }

    /// The clock. A refused `LSTY_NOW` or `LSTY_TODAY` is only reported
    /// by a command that needs the time.
    fn clock(&self) -> Result<Clock> {
        Clock::new(self.env.vars, self.env.now, self.env.zone.clone())
    }

    /// The shared steps 2 to 5: config, clock, who is acting, files,
    /// missing file.
    fn prepare(
        &mut self,
        command: &Command,
    ) -> Result<(Config, Clock, Actor, Found)> {
        let Loaded { config, found } = self.load_config(None)?;
        let clock = self.clock()?;
        let stdin_tty = self.terminals.is_tty(Stream::Stdin);
        let actor = identity::identify(
            command,
            &self.parsed.opts,
            self.env.vars,
            stdin_tty,
        )?;
        let found = found?;
        self.found = Some(found.clone());
        self.check_file(&found)?;
        Ok((config, clock, actor, found))
    }

    fn explicit_file(&self) -> Option<&str> {
        self.parsed.opts.first(Opt::File).filter(|f| !f.is_empty())
    }

    fn config_paths(&self) -> Paths {
        config::find_paths(self.env.vars, self.env.home.as_deref())
    }

    fn read_config(&self, paths: &Paths) -> (Config, Vec<Warning>) {
        config::load(paths, &self.env.cwd, self.has(Opt::NoConfig))
    }

    /// The config of lsty (the project's over the home one, once the todo
    /// file is found) with what todo.sh's variables and config file set
    /// over it, the warnings of all, and the todo file.
    fn read_settings(
        &mut self,
        explicit: Option<&str>,
    ) -> Result<(Loaded, Vec<Warning>)> {
        if !self.has(Opt::NoConfig) {
            self.todosh = Todosh::read(
                self.parsed.config.as_deref().map(Path::new),
                self.env.vars,
                self.env.home.as_deref(),
                &self.env.cwd,
            )?;
        }
        let todosh = &self.todosh;
        let mut warnings: Vec<Warning> = todosh
            .warnings
            .iter()
            .map(|w| Warning::new(&todosh.source, w.clone()))
            .collect();
        let paths = self.config_paths();
        let (mut config, from_toml) = self.read_config(&paths);
        warnings.extend(from_toml);
        let explicit = explicit.or_else(|| self.explicit_file());
        let input = self.input(explicit, &config);
        let chosen = input.choose();
        let found = discover::find_chosen(&input, chosen.clone());
        let file = found
            .as_ref()
            .ok()
            .and_then(|_| self.project_file(&input, &chosen.0, &paths));
        if let Some(file) = file {
            warnings.extend(config::layer_project(
                &mut config,
                &file,
                &self.env.cwd,
            ));
        }
        let (applied, printing) =
            settings::apply(&mut config, todosh, self.env.vars)?;
        warnings.extend(applied);
        if printing.plain {
            self.terminals.plain();
        }
        self.quiet = printing.quiet;
        Ok((Loaded { config, found }, warnings))
    }

    /// The project's `.lsty/config.toml` for the todo file. A named config
    /// file (`LSTY_CONFIG`, `-d`) and `--no-config` leave the home config
    /// alone.
    fn project_file(
        &self,
        input: &discover::Input<'_>,
        chosen: &Path,
        paths: &Paths,
    ) -> Option<PathBuf> {
        let named = paths.explicit || self.parsed.config.is_some();
        if self.has(Opt::NoConfig) || named {
            return None;
        }
        discover::project_config(input, chosen)
    }

    /// The config, with its warnings, the theme's and the sync conflict
    /// copies' printed, and the todo file.
    fn load_config(&mut self, explicit: Option<&str>) -> Result<Loaded> {
        let (loaded, mut warnings) = self.read_settings(explicit)?;
        warnings.extend(self.set_theme(&loaded.config));
        if let Ok(found) = &loaded.found {
            warnings.extend(conflicts::warnings(found));
        }
        self.print_warnings(&warnings)?;
        Ok(loaded)
    }

    /// The config for the TUI, which loads its own theme: only the
    /// config's warnings are printed.
    fn load_tui_config(&mut self, explicit: Option<&str>) -> Result<Loaded> {
        let (loaded, warnings) = self.read_settings(explicit)?;
        self.print_warnings(&warnings)?;
        Ok(loaded)
    }

    fn print_warnings(&mut self, warnings: &[Warning]) -> Result<()> {
        if warnings.is_empty() {
            return Ok(());
        }
        let painter = self.error_painter();
        let lines: Vec<Vec<u8>> =
            warnings.iter().map(|w| painter.warning_line(w)).collect();
        self.err_painter = Some(painter);
        self.env.err(&lines)
    }

    fn color_on(&self, stream: Stream) -> bool {
        self.terminals.color_on(self.parsed.color, stream)
    }

    fn profile(&self) -> Profile {
        let var = |name| {
            (self.env.vars)(name).map_or_default(|v| errs::lossy(v.as_bytes()))
        };
        Profile::detect(&var("TERM"), &var("COLORTERM"))
    }

    fn read_theme(&self, config: &Config) -> (Theme, Vec<Warning>) {
        let paths = self.config_paths();
        let (theme, warnings) = theme::load(
            &config.theme,
            &paths.themes_dir,
            &self.env.cwd,
            self.has(Opt::NoConfig),
            self.profile(),
        );
        (theme, config.theme_warnings(warnings))
    }

    /// Loads the theme once, when stdout or stderr is coloured, and
    /// returns its warnings.
    fn set_theme(&mut self, config: &Config) -> Vec<Warning> {
        let err_color = self.color_on(Stream::Stderr);
        if !err_color && !self.color_on(Stream::Stdout) {
            return Vec::new();
        }
        let (theme, warnings) = self.read_theme(config);
        let painter = Painter::new(&theme, self.profile());
        if err_color {
            self.err_painter = Some(painter.clone());
        }
        if self.color_on(self.output_stream()) {
            self.out_painter = Some(painter);
        }
        warnings
    }

    /// The stream of a command's output: stdout, or stderr when
    /// `--print-id` moves that output there.
    fn output_stream(&self) -> Stream {
        if self.has(Opt::PrintId) {
            Stream::Stderr
        } else {
            Stream::Stdout
        }
    }

    /// Takes the painter for errors and warnings. When no command loaded
    /// the theme yet, the config and the theme are read again, without
    /// their warnings.
    fn error_painter(&mut self) -> Painter {
        let loaded = self.err_painter.take();
        loaded.unwrap_or_else(|| self.build_error_painter())
    }

    fn build_error_painter(&self) -> Painter {
        if !self.color_on(Stream::Stderr) {
            return Painter::off();
        }
        let (config, _) = self.read_config(&self.config_paths());
        let (theme, _) = self.read_theme(&config);
        Painter::new(&theme, self.profile())
    }

    /// The painter of a command's output on its stream.
    fn output_painter(&self, config: &Config, clock: &Clock) -> Painter {
        self.out_painter
            .clone()
            .map_or_else(Painter::off, |painter| {
                painter.with_dates(clock.today(), config.upcoming_days)
            })
    }

    fn input<'s>(
        &'s self,
        explicit: Option<&'s str>,
        config: &'s Config,
    ) -> discover::Input<'s> {
        discover::Input {
            explicit: explicit.map(Path::new),
            vars: self.env.vars,
            cwd: &self.env.cwd,
            home: self.env.home.as_deref(),
            default_file: config.default_file.as_deref(),
            todosh: Some(&self.todosh),
        }
    }

    fn check_file(&self, found: &Found) -> Result<()> {
        let create = self.has(Opt::Create);
        match found.state {
            FileState::Exists => Ok(()),
            FileState::DirMissing if create => {
                let dir = found.todo.parent().unwrap_or_else(|| Path::new(""));
                Err(Error::new(Code::Io, Sys::NoFolder(dir.to_owned())))
            }
            FileState::Missing | FileState::DirMissing if create => Ok(()),
            FileState::Missing | FileState::DirMissing => {
                let hint = no_file_hint(found.found_by);
                Err(hint.into_iter().fold(found.no_file(), Error::with_hint))
            }
        }
    }

    fn run_tui_command(&mut self) -> u8 {
        if self.parsed.args.len() > 1 {
            let err = parse::usage(Usage::TuiOneFile);
            return self.fail(parse::with_synopsis(err, commands::TUI));
        }
        let file = self.parsed.args.first().cloned();
        self.open_tui(file.as_deref())
    }

    fn open_tui(&mut self, explicit: Option<&str>) -> u8 {
        match self.try_open_tui(explicit) {
            Ok(code) => code,
            Err(e) => self.fail(e),
        }
    }

    fn try_open_tui(&mut self, explicit: Option<&str>) -> Result<u8> {
        if !self.terminals.can_run_tui() {
            return Err(no_tty(Usage::TuiNeedsTerminal));
        }
        let Some(run_tui) = self.env.run_tui else {
            return Err(Error::new(Code::Io, Usage::NoTui));
        };
        let explicit = explicit.filter(|f| !f.is_empty());
        let Loaded { config, found } = self.load_tui_config(explicit)?;
        Ok(run_tui(TuiArgs {
            found: found?,
            config,
        }))
    }

    fn header(&self) -> Vec<Field> {
        let path = |p: &Path| Json::bytes(p.as_os_str().as_bytes());
        let (file, done) = match &self.found {
            Some(f) => (path(&f.todo), path(&f.done)),
            None => (Json::null(), Json::null()),
        };
        let today = self.clock().ok().map(|c| c.today().to_string());
        vec![
            Field::int("version", i64::from(ENVELOPE_VERSION)),
            Field::new("file", file),
            Field::new("done_file", done),
            Field::opt_string("today", today.as_deref()),
        ]
    }

    fn emit(&mut self, output: Output) -> u8 {
        let written = if self.has(Opt::Json) {
            self.write_envelope(&output.fields, output.stream)
        } else {
            self.env
                .out(&output.lines)
                .and_then(|()| {
                    write_stream(self.env.stdout, "/dev/stdout", output.stream)
                })
                .and_then(|()| self.env.err(&output.notes))
        };
        written.map_or(errs::EXIT_IO, |()| 0)
    }

    /// Prints `err`, each command it gives started as the call was, so that
    /// it runs as printed.
    fn fail(&mut self, mut err: Error) -> u8 {
        let hint = err.take_hint(LazyCell::new(|| self.parsed.lsty()));
        self.refused(&err, hint.as_ref())
    }

    /// Prints `err`, each command it gives started by `lsty`: the bare
    /// program for a refusal of the call's options.
    fn refuse(&mut self, mut err: Error, lsty: &Lsty) -> u8 {
        let hint = err.take_hint(lsty);
        self.refused(&err, hint.as_ref())
    }

    /// Prints `err` with its `hint`, last of all. A long line that this
    /// quotes is written as it is quoted, and held once.
    fn refused(&mut self, err: &Error, hint: Option<&Drawn>) -> u8 {
        let written = if self.has(Opt::Json) {
            let error = output::error_fields(err, hint);
            let mut all = self.header();
            all.push(Field::new("error", Json::object(&error)));
            let device = "/dev/stdout";
            output::write_whole(self.env.stdout, device, |w| {
                write_object(w, device, &all, |w| write_quoted(hint, w))
            })
        } else {
            let painter = self.error_painter();
            let device = "/dev/stderr";
            output::write_whole(self.env.stderr, device, |w| {
                painter
                    .write_refusal(err, hint, w)
                    .map_err(|e| output::write_error(device, &e))
            })
        };
        written.map_or(errs::EXIT_IO, |()| err.exit())
    }

    fn write_envelope(
        &mut self,
        fields: &[Field],
        stream: Option<Streamer>,
    ) -> Result<()> {
        let mut all = self.header();
        all.extend_from_slice(fields);
        write_object(self.env.stdout, "/dev/stdout", &all, |w| {
            stream.map_or(Ok(()), |stream| stream(w))
        })
    }
}

/// What `handler` makes of the list of the line in `env`, after the steps
/// `command` shares with every command.
pub(crate) fn with_list(
    env: Env<'_>,
    command: &'static Command,
    handler: impl FnOnce(&Call<'_>) -> Result<Output>,
) -> Result<Output> {
    Session::new(env).run_list(command, |call, _| handler(call))
}

/// Parses the arguments, with each invalid byte of a non-UTF-8 argument
/// read as U+FFFD, so that `--json`, `-V` and `-h` are still seen. A
/// non-UTF-8 argument is a usage error once the parse found no other.
fn parse_args(args: &[OsString]) -> (Parsed, Option<Error>) {
    let tokens: Vec<String> =
        args.iter().map(|a| errs::lossy(a.as_bytes())).collect();
    let (parsed, result) = parse::parse(&tokens);
    let bad = args.iter().find(|a| a.to_str().is_none());
    let error = match (result.err(), bad) {
        (Some(e), _) => Some(e),
        (None, Some(arg)) => {
            let failed = Usage::NotUtf8Argument(arg.as_bytes().to_vec());
            let err = parse::usage(failed);
            Some(parsed.command.into_iter().fold(err, parse::with_synopsis))
        }
        (None, None) => None,
    };
    (parsed, error)
}

fn looks_like_file(cwd: &Path, arg: &str) -> bool {
    arg.as_bytes().ends_with(b".txt")
        || fs::metadata(cwd.join(arg)).is_ok_and(|m| !m.is_dir())
}

pub(crate) fn unknown_command(name: &str) -> Error {
    inline::unknown(name).with_hint(Words::HelpCommands)
}

fn no_tty(failed: impl Into<Msg>) -> Error {
    Error::new(Code::NoTty, failed)
}

/// Where to look when the file this step chose is missing; walking up
/// has nothing to add.
pub(crate) const fn no_file_hint(found_by: FoundBy) -> Option<Words> {
    match found_by {
        FoundBy::File => Some(Words::CheckFile),
        FoundBy::TodoFile => Some(Words::CheckTodoFile),
        FoundBy::TodoDir => Some(Words::CheckTodoDir),
        FoundBy::DefaultFile => Some(Words::CheckDefaultFile),
        FoundBy::Fallback => Some(Words::NoTodoFound),
        FoundBy::WalkUp => None,
    }
}

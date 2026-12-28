//! Helpers of the unit tests.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use jiff::{Timestamp, tz::TimeZone};
use lsty_core::{
    clip::Pasteboard,
    config::{Config, Hidden},
    dates::Clock,
    discover::{self, FileState, Found, FoundBy, Input},
    errs::{self, Code, Lsty, Nr, Source},
    keys::{self, Action, Keymap, Stroke, parse_keys},
    list::{Params, Snapshot, TaskId},
    lock,
    ops::{self, IdSource, Outcome},
    theme::{self, Profile, Theme},
    todotxt::File,
    visible::is_raw,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
};
use tempfile::TempDir;

use crate::{
    Deps, Start,
    hint::Hint,
    hints::dim,
    live::Load,
    model::Model,
    msg::{Button, Cmd, Gesture, Mouse, Msg},
    press::{Answer, Command},
    said::shown,
    track::Place,
};

/// Presses and releases the left button at cell `x`, `y`; the commands of
/// both gestures.
pub(crate) fn click(model: &mut Model, x: u16, y: u16) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    for gesture in [Gesture::Down(Button::Left), Gesture::Up] {
        let shift = false;
        cmds.extend(model.update(Msg::Mouse(Mouse {
            gesture,
            at: Position::new(x, y),
            shift,
        })));
    }
    cmds
}

/// What comes between the keys of a row: a paste, a gesture or a resize.
pub(crate) type Between = Option<fn() -> Msg>;

/// A gesture at cell 5, 5: it hits the text of an open field, and nothing
/// with a `:` line open.
pub(crate) fn gesture(gesture: Gesture) -> Msg {
    Msg::Mouse(Mouse {
        gesture,
        at: Position::new(5, 5),
        shift: false,
    })
}

/// Draws the ids `t001`, `t002` and so on.
#[derive(Default)]
struct Counter(Cell<usize>);

impl IdSource for Counter {
    fn next(&self, length: usize) -> errs::Result<String> {
        self.0.set(self.0.get() + 1);
        let digits = length.saturating_sub(1);
        Ok(format!("t{:0digits$}", self.0.get()))
    }
}

/// Holds the exclusive lock of the todo file in `dir`, as another writer
/// would, until it is released.
pub(crate) fn held_lock(dir: &Path) -> lock::Held {
    let want = lock::Want {
        file: dir.join("todo.txt"),
        mode: lock::Mode::Exclusive,
    };
    lock::acquire(&[want], Duration::from_secs(1), &lock::Cancel::new())
        .unwrap_or_else(|e| panic!("{}", e.message()))
}

/// 2026-09-29 09:00 UTC.
pub(crate) const NOW: &str = "2026-09-29T09:00:00Z";

pub(crate) const SAMPLE: &str = "(A) Call client +work\nBuy milk +home\n";

pub(crate) fn instant(text: &str) -> Timestamp {
    text.parse().unwrap_or(Timestamp::UNIX_EPOCH)
}

/// A folder with a todo file, unless `todo` is empty. Its path has no
/// symlinks, as the path of a todo file never has.
pub(crate) fn workdir(todo: impl AsRef<[u8]>) -> TempDir {
    let tmp = fs::canonicalize(std::env::temp_dir())
        .unwrap_or_else(|e| panic!("{e}"));
    let dir = TempDir::new_in(tmp).unwrap_or_else(|e| panic!("{e}"));
    let todo = todo.as_ref();
    if !todo.is_empty() {
        fs::write(dir.path().join("todo.txt"), todo)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    dir
}

/// A folder with `todo` and the key bindings `toml`.
pub(crate) fn bound(todo: &str, toml: &str) -> TempDir {
    let dir = workdir(todo);
    fs::write(dir.path().join("keys.toml"), toml)
        .unwrap_or_else(|e| panic!("{e}"));
    dir
}

/// A started model of a new folder holding `todo`, and the folder, which
/// must outlive the model: keys that save session state write there.
pub(crate) fn workdir_model(todo: &str, config: Config) -> (TempDir, Model) {
    let dir = workdir(todo);
    let model = started(deps(dir.path(), config));
    (dir, model)
}

thread_local! {
    /// The built-in default theme, which no file changes.
    static THEME: Theme = theme::load(
        theme::DEFAULT_NAME,
        Path::new("themes"),
        Path::new("."),
        true,
        Profile::TrueColor,
    )
    .0;
    /// The key map of each `keys.toml` and leader loaded so far: a walk
    /// starts a thousand models over a handful of files.
    static KEYMAPS: RefCell<HashMap<KeysOf, Keymap>> = RefCell::default();
}

/// The text of a `keys.toml`, if it can be read, and the leader.
type KeysOf = (Option<Vec<u8>>, String);

/// `keys::load` of `dir`'s `keys.toml`, once for each text of it. A file
/// that cannot be read gives the defaults, as a missing one does.
fn keymap(dir: &Path, leader: &str) -> Keymap {
    let path = dir.join("keys.toml");
    let text = fs::read(&path).ok();
    KEYMAPS.with_borrow_mut(|maps| {
        maps.entry((text, leader.to_owned()))
            .or_insert_with(|| keys::load(&path, dir, false, leader).0)
            .clone()
    })
}

/// The dependencies of a model of `dir`'s todo file, with the default
/// config and keys and the built-in default theme.
pub(crate) fn deps(dir: &Path, config: Config) -> Deps {
    let keymap = keymap(dir, &config.leader);
    let theme = THEME.with(Theme::clone);
    let themes = dir.join("themes");
    let now = Rc::new(Cell::new(instant(NOW)));
    Deps {
        version: "9.9.9",
        config,
        keys: keymap,
        theme,
        profile: Profile::TrueColor,
        ids: Box::new(Counter::default()),
        clipboard: Box::new(Board::default()),
        now: Box::new(move || now.get()),
        zone: TimeZone::UTC,
        home: Some(dir.to_path_buf()),
        themes,
        config_file: Some(dir.join("config.toml")),
        cwd: dir.to_path_buf(),
        editor: None,
        opener: Box::new(|_| Ok(())),
        run_editor: Box::new(|_| Ok(())),
    }
}

/// The default config with done tasks showing: the tests draw and change
/// done tasks, they do not test the default of `hidden_tasks`.
pub(crate) fn plain() -> Config {
    Config {
        hidden_tasks: vec![Hidden::Later, Hidden::Archive],
        ..Config::default()
    }
}

/// [`plain`] with the sidebar and the detail panel off: the list alone.
pub(crate) fn alone() -> Config {
    Config {
        show_sidebar: false,
        show_detail: false,
        ..plain()
    }
}

/// The folder the models of `start` keep their session state in.
pub(crate) fn state_of(dir: &Path) -> PathBuf {
    dir.join("state").join("lsty")
}

/// The files of the `explicit` path, found from `cwd`.
pub(crate) fn found_at(cwd: &Path, explicit: &Path) -> Found {
    let vars = |_: &str| None;
    discover::find(&Input {
        explicit: Some(explicit),
        vars: &vars,
        cwd,
        home: Some(cwd),
        default_file: None,
        todosh: None,
    })
    .unwrap_or_else(|e| panic!("{}", e.message()))
}

/// How a model of the `todo.txt` in `dir` starts: no warnings.
pub(crate) fn start(dir: &Path) -> Start {
    Start {
        found: found_at(dir, Path::new("todo.txt")),
        warnings: Vec::new(),
        watch: None,
        state_dir: Some(state_of(dir)),
    }
}

/// A started model of 80 by 24 cells, of the `todo.txt` in the folder
/// of `deps`.
pub(crate) fn started(deps: Deps) -> Model {
    started_from(start(&deps.cwd), deps)
}

/// A model of the folder `dir` that shows the list alone.
pub(crate) fn model_of(dir: &Path) -> Model {
    model_with(dir, alone())
}

/// A model of the folder `dir` run with `config`.
pub(crate) fn model_with(dir: &Path, config: Config) -> Model {
    started(deps(dir, config))
}

/// A model started from `start`, of 80 by 24 cells.
pub(crate) fn started_from(start: Start, deps: Deps) -> Model {
    let mut model =
        Model::new(start, deps).unwrap_or_else(|e| panic!("{}", e.message()));
    model.update(Msg::Resize(80, 24));
    model
}

/// Presses one key for each character of `text`; the commands of the
/// last press come back, without the timer that clears its message.
pub(crate) fn press(model: &mut Model, text: &str) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    for c in text.chars() {
        cmds = model.update(Msg::Key(Stroke::char(c)));
    }
    cmds.retain(|c| {
        !matches!(
            c,
            Cmd::After {
                msg: Msg::Expire(_),
                ..
            }
        )
    });
    cmds
}

/// Sends the keys of `notation`, none when it is empty, and returns the
/// commands of the last one, as they are. A notation that does not parse
/// panics.
pub(crate) fn keys(model: &mut Model, notation: &str) -> Vec<Cmd> {
    let mut last = Vec::new();
    each_key(model, notation, |cmds| last = cmds);
    last
}

/// Sends the keys of `notation` as [`keys()`] does, and hands `took` the
/// commands of each.
pub(crate) fn each_key(
    model: &mut Model,
    notation: &str,
    mut took: impl FnMut(Vec<Cmd>),
) {
    let strokes = Some(notation)
        .filter(|n| !n.is_empty())
        .map_or(Ok(Vec::new()), |n| parse_keys(n, None))
        .unwrap_or_else(|e| panic!("{notation}: {e:?}"));
    for stroke in strokes {
        took(model.update(Msg::Key(stroke)));
    }
}

/// The keys of the step the message `said` ends with, typed as printed: what
/// comes before ` {does}`, a command run.
pub(crate) fn step_of(said: &str, does: &str) -> String {
    let step = said.rsplit_once(" — ").map(|(_, step)| step);
    let step = step.and_then(|s| s.split_once(&format!(" {does}")));
    let (step, _) = step.unwrap_or_else(|| panic!("nothing {does}: {said}"));
    let run = if step.contains(':') { "<CR>" } else { "" };
    step.replace(", then ", "") + run
}

/// The line above the status line.
pub(crate) fn above(model: &Model) -> String {
    let lines = screen(model, 80, 24);
    lines
        .get(lines.len().saturating_sub(2))
        .cloned()
        .unwrap_or_default()
}

/// The screen as lines of text.
pub(crate) fn screen(model: &Model, w: u16, h: u16) -> Vec<String> {
    let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
    model.draw(&mut buf);
    let raw = buf.content().iter().find(|c| c.symbol().contains(is_raw));
    assert!(raw.is_none(), "a raw character in a cell: {raw:?}");
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

/// The snapshot of `todo` and `done` as of `now`.
pub(crate) fn snapshot(todo: &str, done: &str, now: &str) -> Snapshot {
    let vars = |name: &str| (name == "LSTY_NOW").then(|| now.into());
    let clock = Clock::new(&vars, Timestamp::UNIX_EPOCH, TimeZone::UTC)
        .unwrap_or_else(|e| panic!("{}", e.message()));
    let found = Found {
        todo: PathBuf::from("/x/todo.txt"),
        done: PathBuf::from("/x/done.txt"),
        report_file: None,
        found_by: FoundBy::File,
        state: FileState::Exists,
    };
    let params = Params {
        clock,
        stale_after: Duration::from_hours(4),
    };
    Snapshot::build(
        found,
        File::parse(todo.as_bytes()),
        File::parse(done.as_bytes()),
        &params,
    )
}

/// What the todo and the done file in `dir` hold, empty when missing.
pub(crate) fn files(dir: &Path) -> [Vec<u8>; 2] {
    ["todo.txt", "done.txt"]
        .map(|name| fs::read(dir.join(name)).unwrap_or_default())
}

/// Checks that the status line says the refusal `e`: its message, its
/// hint, and the tasks of both named by the places the list shows.
pub(crate) fn assert_says(model: &Model, e: &errs::Error, name: &str) {
    let places = model.lines();
    let mut said = model.placed([e.said().clone()], &places);
    said.extend(Hint::of(e).map(|h| model.hint_tail(&h, places)));
    let want =
        errs::render_all(&said, shown, &Lsty::TUI, model.visual.is_some());
    assert_eq!(model.message.text(), Some(&*errs::lossy(&want)), "{name}");
}

/// The hint of `action` is `fresh`, what a list that read the files says;
/// without one, lit.
pub(crate) fn hint_is(
    model: &Model,
    action: Action,
    fresh: Option<Answer>,
    name: &str,
) {
    let now = model.answers()(action);
    match fresh {
        Some(fresh) => assert_eq!(now, fresh, "{name}: hint"),
        None => assert!(!dim(now), "{name}: lit now"),
    }
}

/// What the todo file in `dir` holds. A missing one fails the test, so that
/// a check that a text is gone from it cannot pass for want of the file.
pub(crate) fn todo_of(dir: &Path) -> String {
    fs::read_to_string(dir.join("todo.txt")).unwrap_or_else(|e| panic!("{e}"))
}

/// What a [`Board`] holds, what was written to it and why a write
/// fails.
#[derive(Default)]
struct BoardState {
    text: Option<Vec<u8>>,
    written: Vec<Vec<u8>>,
    failing: Option<&'static str>,
}

/// A clipboard the test fills by hand, or that the model writes to.
#[derive(Clone, Default)]
pub(crate) struct Board(Rc<RefCell<BoardState>>);

impl Board {
    pub(crate) fn set(&self, text: &str) {
        self.0.borrow_mut().text = Some(text.as_bytes().to_vec());
    }

    /// Makes every write fail with `why`.
    pub(crate) fn fail_writes(&self, why: &'static str) {
        self.0.borrow_mut().failing = Some(why);
    }

    /// What the model wrote, one text for each write.
    pub(crate) fn written(&self) -> Vec<Vec<u8>> {
        self.0.borrow().written.clone()
    }

    /// How many times the model wrote to it.
    pub(crate) fn copies(&self) -> usize {
        self.0.borrow().written.len()
    }

    /// Takes what a terminal takes of the commands of an update.
    pub(crate) fn take(&self, cmds: &[Cmd]) {
        for cmd in cmds {
            if let Cmd::Copy(text) = cmd {
                self.0.borrow_mut().text = Some(text.clone());
            }
        }
    }
}

impl Pasteboard for Board {
    fn read(&self) -> errs::Result<Vec<u8>> {
        self.0.borrow().text.clone().ok_or_else(|| {
            errs::Error::new(
                Code::Io,
                errs::Fail::of(&io::Error::other("empty")),
            )
        })
    }

    fn write(&self, text: &[u8]) -> errs::Result<()> {
        let mut state = self.0.borrow_mut();
        if let Some(why) = state.failing {
            return Err(errs::Error::new(
                Code::Io,
                errs::Fail::of(&io::Error::other(why)),
            ));
        }
        state.written.push(text.to_vec());
        Ok(())
    }
}

/// The place of line `nr` of a file.
pub(crate) fn at(source: Source, nr: u32) -> Place {
    let nr = Nr::new(nr).unwrap_or_else(|| panic!("line 0"));
    Place { source, nr }
}

/// The reading that the commands ask for. Panics when there is none.
pub(crate) fn load_of(cmds: Vec<Cmd>) -> Box<Load> {
    for cmd in cmds {
        if let Cmd::Load(load) = cmd {
            return load;
        }
    }
    panic!("no load was asked for");
}

/// A reload with its reading done at once; what the model asks for
/// after the reading comes back.
pub(crate) fn reload(model: &mut Model) -> Vec<Cmd> {
    let msg = load_of(model.update(Msg::Reload)).read();
    model.update(msg)
}

/// The line of the task under the cursor.
pub(crate) fn cursor_text(model: &Model) -> String {
    model.cursor_task().map_or_default(|i| {
        String::from_utf8_lossy(model.snap.line(i).raw()).into_owned()
    })
}

/// The message timer among `cmds`.
pub(crate) fn expiry(cmds: &[Cmd]) -> Option<Msg> {
    cmds.iter().find_map(|c| match c {
        Cmd::After {
            delay,
            msg: Msg::Expire(n),
        } if *delay == Duration::from_secs(2) => Some(Msg::Expire(*n)),
        Cmd::Quit
        | Cmd::After { .. }
        | Cmd::Copy(_)
        | Cmd::Edit(_)
        | Cmd::Load(_) => None,
    })
}

/// The timer that refilters the list after a panel step, among `cmds`.
pub(crate) fn refiltering(cmds: &[Cmd]) -> Option<Msg> {
    cmds.iter().find_map(|c| match c {
        Cmd::After {
            delay,
            msg: Msg::Refilter(n),
        } if *delay == Duration::from_millis(50) => Some(Msg::Refilter(*n)),
        Cmd::Quit
        | Cmd::After { .. }
        | Cmd::Copy(_)
        | Cmd::Edit(_)
        | Cmd::Load(_) => None,
    })
}

/// Sends `keys` and then the timer of the last panel step among their
/// commands, as the list refilters when the 50 ms have passed.
pub(crate) fn settled(model: &mut Model, notation: &str) {
    let cmds = keys(model, notation);
    if let Some(msg) = refiltering(&cmds) {
        model.update(msg);
    }
}

pub(crate) type Ran = errs::Result<(Outcome, Clock)>;

/// Runs `command` over `tasks` of `model`, as a press does.
pub(crate) fn named(model: &Model, command: Command, tasks: &[TaskId]) -> Ran {
    model.attempt(|env| model.perform(env, command, tasks))
}

/// What a press says of the tasks it passed over, the `lines` of them: a
/// count for each reason, none when it passed over none or cannot.
pub(crate) fn already_tail(
    command: Command,
    lines: &[&str],
) -> Option<String> {
    let (splits, rest) = match command {
        Command::Do | Command::Wontdo => (true, "already done"),
        Command::Due => (true, "already due"),
        Command::Start => (false, "already underway"),
        Command::Stop => (false, "not underway"),
        Command::Reopen | Command::Delete | Command::Step { .. } => {
            return None;
        }
    };
    // `x`, `T` and `gD` call a done task done, a won't do task so.
    let count = |wont: bool| {
        let is =
            |l: &&&str| l.starts_with("x ") && l.contains("wontdo") == wont;
        lines.iter().filter(is).count() * usize::from(splits)
    };
    let (done, wont) = (count(false), count(true));
    let part = |(n, w): (usize, &str)| match n {
        0 => String::new(),
        n => format!("; {} {w}", ops::counted(n, "task")),
    };
    let tail = part((done, "already done"))
        + &part((wont, "already won't do"))
        + &part((lines.len() - done - wont, rest));
    (!lines.is_empty()).then_some(tail)
}

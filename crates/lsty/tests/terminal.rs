//! Process tests of the terminal interface on a pseudo-terminal: the
//! list is read before the screen is taken over, and the terminal is
//! given back when the program is asked to stop. A change of the files
//! by another process is shown without a key press.
#![expect(
    clippy::disallowed_methods,
    reason = "tests build paths of their own, which are UTF-8"
)]

use std::{
    fs::{self, File},
    io::{Read, Write},
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use libtest_mimic::{Arguments, Failed, Trial};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Pid, Signal, kill_process},
    termios::{Winsize, tcsetwinsize},
};

#[path = "terminal/soak.rs"]
mod soak;

type Check = Result<(), Failed>;

const ENTER: &str = "\x1b[?1049h";
const LEAVE: &str = "\x1b[?1049l";
/// The size of the terminal.
const ROWS: usize = 24;
const COLS: usize = 80;
const LIMIT: Duration = Duration::from_secs(5);
/// How long one read of the terminal waits.
const SLICE: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 100_000_000,
};
/// How long to wait between two looks at the program.
const PAUSE: Duration = Duration::from_millis(10);
/// The text of the task another writer adds to `LIST`.
const ADDED: &str = "Walk the dog";
const LIST: &str = "(A) Call client +work\nBuy milk +home\n";

/// What a terminal that does not clear the alternate screen shows there.
const OLD: char = '\u{2592}';

/// What the program wrote to its terminal.
struct Screen {
    seen: Vec<u8>,
    /// The text on the screen, for the tests that read it as rows.
    grid: Grid,
    master: File,
}

impl Screen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen).into_owned()
    }

    /// Presses the keys, all at once.
    fn type_keys(&mut self, keys: &[u8]) -> Check {
        self.master.write_all(keys)?;
        Ok(())
    }

    /// Reads until `needle` has been written.
    fn wait_for(&mut self, needle: &str) -> Check {
        self.wait_until(&format!("{needle:?}"), |text| text.contains(needle))
    }

    /// Reads until `done` holds of everything written so far.
    fn wait_until(
        &mut self,
        what: &str,
        done: impl Fn(&str) -> bool,
    ) -> Check {
        let end = Instant::now() + LIMIT;
        while !done(&self.text()) {
            if Instant::now() > end || !self.pull() {
                return Err(format!("no {what} in {:?}", self.text()).into());
            }
        }
        Ok(())
    }

    /// Waits for the program to end, reading what it writes meanwhile: an
    /// unread terminal blocks the program once it is full, and macOS drops
    /// what is unread when the program closes it. What it wrote last is read
    /// before this returns.
    fn ends_with(&mut self, child: &mut Child, want: i32) -> Check {
        ended(child, want, || {
            if !self.pull() {
                thread::sleep(PAUSE);
            }
        })?;
        self.finish();
        Ok(())
    }

    /// Reads until the terminal is closed.
    fn finish(&mut self) {
        let end = Instant::now() + LIMIT;
        while Instant::now() < end && self.pull() {}
    }

    /// Reads what is written within one slice; `false` once the terminal
    /// is closed.
    fn pull(&mut self) -> bool {
        let mut fds = [PollFd::new(&self.master, PollFlags::IN)];
        if !matches!(poll(&mut fds, Some(&SLICE)), Ok(1..)) {
            return true;
        }
        let mut buf = [0_u8; 4096];
        let Ok(n @ 1..) = self.master.read(&mut buf) else {
            return false;
        };
        self.seen.extend_from_slice(&buf[..n]);
        self.grid.feed(&buf[..n]);
        true
    }
}

/// Where an escape sequence of the terminal stands.
enum Mode {
    Text,
    Esc,
    /// The parameters read of a control sequence.
    Csi(String),
}

/// The text on the screen of a terminal, as far as the list draws it: text
/// put where the cursor is, which `CSI row ; column H` moves; any other
/// control sequence is skipped. A string sequence (`OSC`) is not: its body
/// is put as text, and the soak sends none.
struct Grid {
    cells: Vec<Vec<char>>,
    at: (usize, usize),
    mode: Mode,
    /// The start of a character not whole yet.
    held: Vec<u8>,
}

impl Grid {
    fn new() -> Self {
        Self {
            cells: vec![vec![' '; COLS]; ROWS],
            at: (0, 0),
            mode: Mode::Text,
            held: Vec::new(),
        }
    }

    /// Takes in what the program wrote; a byte that is no text becomes
    /// U+FFFD. A character cut off at the end of a read is held for the
    /// next one, unless an invalid byte comes before it in the same read:
    /// the program draws no invalid byte, so that is not handled.
    fn feed(&mut self, bytes: &[u8]) {
        self.held.extend_from_slice(bytes);
        let cut = match std::str::from_utf8(&self.held) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => self.held.len(),
        };
        let tail = self.held.split_off(cut);
        let text = String::from_utf8_lossy(&self.held).into_owned();
        self.held = tail;
        text.chars().for_each(|c| self.take(c));
    }

    fn take(&mut self, c: char) {
        match std::mem::replace(&mut self.mode, Mode::Text) {
            Mode::Esc if c == '[' => self.mode = Mode::Csi(String::new()),
            Mode::Csi(mut params) if !('@'..='~').contains(&c) => {
                params.push(c);
                self.mode = Mode::Csi(params);
            }
            Mode::Csi(params) if matches!(c, 'H' | 'J' | 'h') => {
                self.finish(&params, c);
            }
            Mode::Text if c == '\x1b' => self.mode = Mode::Esc,
            Mode::Text if !c.is_control() => {
                let (row, col) = self.at;
                if col < COLS {
                    self.cells[row][col] = c;
                }
                self.at.1 = col + 1;
            }
            Mode::Esc | Mode::Csi(_) | Mode::Text => {}
        }
    }

    /// A control sequence of the program: `H` moves the cursor, `J`
    /// erases the screen, and the switch to the alternate screen shows
    /// [`OLD`] cells, as a terminal that does not clear it.
    fn finish(&mut self, params: &str, last: char) {
        match last {
            'J' => self.cells = vec![vec![' '; COLS]; ROWS],
            'h' if params == "?1049" => {
                self.cells = vec![vec![OLD; COLS]; ROWS];
            }
            'H' => {
                let mut n = params
                    .split(';')
                    .map(|p| p.parse::<usize>().map_or(0, |n| n.max(1) - 1));
                let (row, col) =
                    (n.next().unwrap_or(0), n.next().unwrap_or(0));
                self.at = (row.min(ROWS - 1), col.min(COLS - 1));
            }
            _ => {}
        }
    }

    fn rows(&self) -> Vec<String> {
        self.cells.iter().map(|r| r.iter().collect()).collect()
    }
}

struct Work {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Work {
    fn new() -> Result<Self, Failed> {
        let tmp = tempfile::tempdir()?;
        let root = fs::canonicalize(tmp.path())?;
        fs::write(root.join("todo.txt"), LIST)?;
        Ok(Self { _tmp: tmp, root })
    }

    fn config(self, toml: &str) -> Result<Self, Failed> {
        let dir = self.root.join(".config").join("lsty");
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("config.toml"), toml)?;
        Ok(self)
    }

    /// Makes a lock wait outlast `LIMIT`, so a program that ends in time
    /// did not merely give up waiting.
    fn patient(self) -> Result<Self, Failed> {
        self.config("lock_timeout = \"10m\"\n")
    }
}

fn open_pty() -> Result<(File, OwnedFd), Failed> {
    let (master, tty) = lsty_scripttest::open_pty()?;
    let size = Winsize {
        ws_row: u16::try_from(ROWS)?,
        ws_col: u16::try_from(COLS)?,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // Set on the terminal side: macOS refuses the size on the master.
    tcsetwinsize(&tty, size)?;
    Ok((File::from(master), tty))
}

/// Starts `lsty` with a terminal for its three streams.
fn start(root: &Path) -> Result<(Child, Screen), Failed> {
    start_with(root, &[], &[])
}

/// Like [`start`], with more variables in the environment.
fn start_with(
    root: &Path,
    vars: &[(&str, &Path)],
    args: &[&str],
) -> Result<(Child, Screen), Failed> {
    let (master, tty) = open_pty()?;
    let child = spawn(root, vars, args, tty)?;
    let screen = Screen {
        seen: Vec::new(),
        grid: Grid::new(),
        master,
    };
    Ok((child, screen))
}

/// `lsty` run in `root` with a clean environment.
fn command(root: &Path) -> Command {
    let mut cmd =
        lsty_scripttest::list_command(env!("CARGO_BIN_EXE_lsty"), root);
    cmd.current_dir(root);
    cmd
}

/// Starts `lsty` in `root` with `tty` for its three streams.
fn spawn(
    root: &Path,
    vars: &[(&str, &Path)],
    args: &[&str],
    tty: OwnedFd,
) -> Result<Child, Failed> {
    let mut cmd = command(root);
    cmd.args(args)
        .env("TERM", "xterm-256color")
        .envs(vars.iter().copied())
        .stdin(tty.try_clone()?)
        .stdout(tty.try_clone()?)
        .stderr(tty);
    let child = cmd.spawn()?;
    // The terminal closes once the child's copies are the only ones.
    drop(cmd);
    Ok(child)
}

/// Sends `sig` to `child`.
fn signal(child: &Child, sig: Signal) -> Check {
    kill_process(Pid::from_child(child), sig)?;
    Ok(())
}

/// Waits for a program whose terminal is not read to end and checks its
/// exit code.
fn ends_with(child: &mut Child, want: i32) -> Check {
    ended(child, want, || thread::sleep(PAUSE))
}

/// Waits for the program to end, calling `idle` between looks, and checks
/// its exit code.
fn ended(child: &mut Child, want: i32, mut idle: impl FnMut()) -> Check {
    let end = Instant::now() + LIMIT;
    loop {
        if let Some(status) = child.try_wait()? {
            let code = status.code().unwrap_or(-1);
            if code != want {
                return Err(format!("exit {code}").into());
            }
            return Ok(());
        }
        if Instant::now() > end {
            child.kill()?;
            return Err("the program did not end".into());
        }
        idle();
    }
}

fn busy_list_never_opens_the_screen() -> Check {
    let work = Work::new()?.config("lock_timeout = \"200ms\"\n")?;
    let folder = File::open(&work.root)?;
    folder.lock()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.ends_with(&mut child, 4)?;
    let text = screen.text();
    if !text.contains("busy") {
        return Err(format!("no error in {text:?}").into());
    }
    if text.contains(ENTER) || text.contains(LEAVE) {
        return Err(format!("the screen was taken over: {text:?}").into());
    }
    Ok(())
}

fn stop_by(sig: Signal) -> Check {
    let work = Work::new()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("sort(manual)")?;
    signal(&child, sig)?;
    screen.ends_with(&mut child, 0)?;
    let text = screen.text();
    if !text.contains(&format!(
        "\x1b[?1004l\x1b[?2004l\x1b[?1006l\x1b[?1002l{LEAVE}"
    )) {
        return Err(format!("not restored: {text:?}").into());
    }
    if fs::read_to_string(work.root.join("todo.txt"))? != LIST {
        return Err("the file changed".into());
    }
    Ok(())
}

/// Replaces the todo file as another writer would: a temporary file,
/// renamed.
fn replace_list(root: &Path) -> Check {
    let staged = root.join("todo.txt.tmp");
    fs::write(&staged, format!("{LIST}{ADDED} +pets\n"))?;
    fs::rename(&staged, root.join("todo.txt"))?;
    Ok(())
}

fn another_writer_is_shown_without_a_key() -> Check {
    let work = Work::new()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("Buy milk")?;
    replace_list(&work.root)?;
    screen.wait_for(ADDED)?;
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)
}

/// A signal while `trigger` makes the program wait for a lock that stays
/// held ends it at once. The file then holds `want`.
fn stop_while_locked(
    trigger: fn(&Work, &mut Screen) -> Check,
    want: &str,
) -> Check {
    let work = Work::new()?.patient()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("Buy milk")?;
    let folder = File::open(&work.root)?;
    folder.lock()?;
    trigger(&work, &mut screen)?;
    // Waiting for the lock cannot be seen from outside (it polls), so a
    // slow machine only makes this pass without testing the busy wait.
    thread::sleep(Duration::from_millis(400));
    signal(&child, Signal::TERM)?;
    screen.ends_with(&mut child, 0)?;
    if !screen.text().contains(LEAVE) {
        return Err("the terminal was not given back".into());
    }
    if fs::read_to_string(work.root.join("todo.txt"))? != want {
        return Err("the file is not as the last write left it".into());
    }
    Ok(())
}

/// A signal while a reload waits for the lock ends the program at once.
/// The debounce is 50 ms, which the sleep of the helper outlasts.
fn stop_during_a_busy_reload() -> Check {
    stop_while_locked(
        |work, _| replace_list(&work.root),
        &format!("{LIST}{ADDED} +pets\n"),
    )
}

/// A signal while a write waits for the lock ends the program at once:
/// the loop is busy with the write, so only the wait itself can be
/// cancelled.
fn stop_during_a_busy_write() -> Check {
    stop_while_locked(|_, screen| screen.type_keys(b"x"), LIST)
}

/// A second `t` that finds the file busy says so; it makes no new claim
/// once the lock is free. A slow machine only passes without testing.
fn busy_put_back_makes_no_new_claim() -> Check {
    const CLAIM: &str = "Call started:2026-09-29T0800Z owner:agent1\n";
    let work = Work::new()?.config("lock_timeout = \"200ms\"\n")?;
    let todo = work.root.join("todo.txt");
    fs::write(&todo, CLAIM)?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("Call")?;
    screen.type_keys(b"t")?;
    screen.wait_for("stopped")?;
    let folder = File::open(&work.root)?;
    folder.lock()?;
    screen.type_keys(b"t")?;
    thread::sleep(Duration::from_millis(300));
    folder.unlock()?;
    thread::sleep(Duration::from_millis(300));
    let list = fs::read_to_string(&todo)?;
    signal(&child, Signal::TERM)?;
    screen.ends_with(&mut child, 0)?;
    if list != "Call\n" && list != CLAIM {
        return Err(format!("a new claim: {list:?}").into());
    }
    Ok(())
}

/// A signal while the first reading waits for the lock ends the process
/// at once, before any screen is open.
fn signal_during_the_first_read() -> Check {
    let work = Work::new()?.patient()?;
    let folder = File::open(&work.root)?;
    folder.lock()?;
    let (mut child, _screen) = start(&work.root)?;
    // Give the child time to start reading. Waiting for the lock cannot
    // be seen from outside (it polls), so on a slow machine the signal may
    // arrive earlier and end the child by default: the test then passes
    // without testing the wait.
    thread::sleep(Duration::from_millis(400));
    signal(&child, Signal::TERM)?;
    // -1: ended by the signal itself, as by default.
    ends_with(&mut child, -1)
}

/// An end of file typed while the first reading waits does not hold the
/// screen back once the list is read.
fn eof_before_the_screen_opens() -> Check {
    let work = Work::new()?;
    let folder = File::open(&work.root)?;
    folder.lock()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.type_keys(b"\x04q")?;
    // Let the line discipline take the bytes in cooked mode; without the
    // wait the test can pass without testing anything.
    thread::sleep(Duration::from_millis(100));
    folder.unlock()?;
    screen.ends_with(&mut child, 0)
}

/// A terminal that goes away while the screen is open ends the program,
/// though the system sends no SIGHUP: the test's terminal is not the
/// program's controlling one. It exits 1, not 0: the screen cannot be
/// given back, so standard output is never flushed, or reading the
/// terminal fails first.
fn a_closed_terminal_ends_the_program() -> Check {
    let work = Work::new()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("sort(manual)")?;
    drop(screen);
    ends_with(&mut child, 1)?;
    if fs::read_to_string(work.root.join("todo.txt"))? != LIST {
        return Err("the file changed".into());
    }
    Ok(())
}

fn q_quits_and_restores() -> Check {
    let work = Work::new()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("sort(manual)")?;
    screen.wait_for(env!("CARGO_PKG_VERSION"))?;
    // The first frame leaves nothing of what the screen held.
    let rows = screen.grid.rows();
    if rows.iter().any(|r| r.contains(OLD)) {
        return Err(format!("old cells kept: {rows:#?}").into());
    }
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)?;
    let text = screen.text();
    if !text.contains(LEAVE) {
        return Err(format!("not restored: {text:?}").into());
    }
    Ok(())
}

/// A terminal sends 0x08 for Ctrl-H: it deletes a character.
fn ctrl_h_deletes_a_character() -> Check {
    let work = Work::new()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("sort(manual)")?;
    screen.type_keys(b":set nomousee\x08\r")?;
    screen.wait_for("\x1b[?1006l\x1b[?1002l")?;
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)
}

/// A digit is drawn as it is typed, with no other key after it.
fn a_digit_shows_at_once() -> Check {
    let work = Work::new()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("sort(manual)")?;
    screen.seen.clear();
    screen.type_keys(b"7531")?;
    // The digits may come in separate frames, each writing only its own.
    screen.wait_for("1 ")?;
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)
}

/// At 16 colours a lit hint is bold in the terminal's own text colour: no
/// colour stands between the bold and the key, and the word is not bold.
fn a_hint_at_16_colours_is_in_the_terminals_own() -> Check {
    let work = Work::new()?;
    let term = [("TERM", Path::new("xterm"))];
    let (mut child, mut screen) = start_with(&work.root, &term, &[])?;
    screen.wait_for("\x1b[1mx")?;
    screen.wait_for("\x1b[22mdone")?;
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)
}

/// Mouse reports are asked for unless `mouse` is off, and `:set` changes
/// that at once.
fn mouse_reports_follow_the_option() -> Check {
    const ON: &str = "\x1b[?1002h";
    let work = Work::new()?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for(ON)?;
    screen.type_keys(b":set nomouse\r")?;
    screen.wait_for("\x1b[?1006l\x1b[?1002l")?;
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)?;
    let work = Work::new()?.config("mouse = false\n")?;
    let (mut child, mut screen) = start(&work.root)?;
    screen.wait_for("sort(manual)")?;
    screen.type_keys(b":set mouse\r")?;
    screen.wait_for(ON)?;
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)?;
    let text = screen.text();
    if text.find("sort(manual)") > text.find(ON) {
        return Err(format!("reports asked too early: {text:?}").into());
    }
    Ok(())
}

/// Waits until `path` exists.
fn wait_for_file(path: &Path) -> Check {
    let end = Instant::now() + LIMIT;
    while !path.exists() {
        if Instant::now() > end {
            return Err(format!("no {} in time", path.display()).into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// A work folder whose only task links `notes.md`, and an editor that
/// writes `ran` and then waits for `release`, or for the folder to go
/// or a minute to pass.
fn with_held_editor() -> Result<(Work, PathBuf), Failed> {
    use std::os::unix::fs::PermissionsExt as _;
    let work = Work::new()?;
    fs::write(work.root.join("todo.txt"), "Read file:notes.md\n")?;
    fs::write(work.root.join("notes.md"), "hello\n")?;
    let editor = work.root.join("editor.sh");
    fs::write(
        &editor,
        "#!/bin/sh\nd=$(dirname \"$0\")\ntouch \"$d/ran\"\nn=0\n\
         while [ -d \"$d\" ] && [ ! -f \"$d/release\" ] && [ $n -lt 3000 ]\n\
         do sleep 0.02; n=$((n+1)); done\n",
    )?;
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755))?;
    Ok((work, editor))
}

/// The text after the second entry of the screen.
fn taken_back(text: &str) -> &str {
    text.split(ENTER).nth(2).unwrap_or_default()
}

/// `gx` on a text file gives the terminal to the editor, and the screen
/// is taken back, drawn in full, when the editor ends. With `interrupt`,
/// SIGINT, which `^C` sends to every process of the terminal's group
/// while the editor has it, reaches lsty too and must not end it (the
/// test has no controlling terminal, so it sends the signal itself).
fn editor_round_trip(interrupt: bool) -> Check {
    let (work, editor) = with_held_editor()?;
    let (mut child, mut screen) =
        start_with(&work.root, &[("EDITOR", &editor)], &[])?;
    screen.wait_for("sort(manual)")?;
    screen.type_keys(b"gx")?;
    wait_for_file(&work.root.join("ran"))?;
    screen.wait_for(LEAVE)?;
    if interrupt {
        signal(&child, Signal::INT)?;
        thread::sleep(Duration::from_millis(300));
        if child.try_wait()?.is_some() {
            return Err(format!("ended: {:?}", screen.text()).into());
        }
    }
    fs::write(work.root.join("release"), "")?;
    // The screen is entered twice: the text after the second entry is
    // the one taken back.
    screen.wait_until("screen taken back", |text| {
        taken_back(text).contains("sort(manual)")
    })?;
    if !taken_back(&screen.text()).contains("\x1b[?1002h") {
        return Err("the mouse was not asked for again".into());
    }
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)
}

/// With no display the opener is not started: `gx` on a URL says why
/// and copies it.
fn gx_on_a_url_without_a_display() -> Check {
    let work = Work::new()?;
    fs::write(work.root.join("todo.txt"), "Read https://x.org/a\n")?;
    let (mut child, mut screen) =
        start_with(&work.root, &[("DISPLAY", Path::new(""))], &[])?;
    screen.wait_for("sort(manual)")?;
    screen.type_keys(b"gx")?;
    screen.wait_for("can't open https://x.org/a: no display; copied it")?;
    // The terminal is asked to copy it: OSC 52, then the URL in base64.
    let text = screen.text();
    if !text.contains("\x1b]52;c;aHR0cHM6Ly94Lm9yZy9h\x07") {
        return Err(format!("not copied in {text:?}").into());
    }
    screen.type_keys(b"q")?;
    screen.ends_with(&mut child, 0)
}

/// `lsty open` of a file that is not text fails like any opener that
/// cannot start, when there is no display.
fn open_without_a_display() -> Check {
    let work = Work::new()?;
    fs::write(work.root.join("pic.bin"), [0_u8, 1, 2])?;
    fs::write(work.root.join("todo.txt"), "Look file:pic.bin\n")?;
    let (mut child, mut screen) = start_with(&work.root, &[], &["open", "1"])?;
    screen.ends_with(&mut child, 1)?;
    if !screen.text().contains("pic.bin: no display") {
        return Err(format!("no reason in {:?}", screen.text()).into());
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    let trials = vec![
        Trial::test(
            "a busy list never opens the screen",
            busy_list_never_opens_the_screen,
        ),
        Trial::test(
            "an end of file before the screen opens",
            eof_before_the_screen_opens,
        ),
        Trial::test("SIGTERM restores the terminal", || stop_by(Signal::TERM)),
        Trial::test("SIGHUP restores the terminal", || stop_by(Signal::HUP)),
        Trial::test("q restores the terminal", q_quits_and_restores),
        Trial::test("ctrl-h deletes a character", ctrl_h_deletes_a_character),
        Trial::test("a digit shows at once", a_digit_shows_at_once),
        Trial::test("16-colour", a_hint_at_16_colours_is_in_the_terminals_own),
        Trial::test(
            "mouse reports follow the option",
            mouse_reports_follow_the_option,
        ),
        // Only Linux opens the master so that no child inherits it.
        Trial::test(
            "a closed terminal ends the program",
            a_closed_terminal_ends_the_program,
        )
        .with_ignored_flag(cfg!(not(target_os = "linux"))),
        Trial::test(
            "a signal during the first reading ends the process",
            signal_during_the_first_read,
        ),
        Trial::test(
            "another writer is shown without a key",
            another_writer_is_shown_without_a_key,
        ),
        Trial::test("the list keeps up with other writers", soak::keeps_up),
        Trial::test(
            "a stop signal ends a busy reload",
            stop_during_a_busy_reload,
        ),
        Trial::test("a signal ends a busy write", stop_during_a_busy_write),
        Trial::test("a busy put back", busy_put_back_makes_no_new_claim),
        // Only xdg-open needs a display: open on macOS is always started.
        Trial::test(
            "gx on a url without a display",
            gx_on_a_url_without_a_display,
        )
        .with_ignored_flag(cfg!(target_os = "macos")),
        Trial::test("open without a display", open_without_a_display)
            .with_ignored_flag(cfg!(target_os = "macos")),
        Trial::test("the editor gets the terminal", || {
            editor_round_trip(false)
        }),
        Trial::test("SIGINT in the editor does not end the program", || {
            editor_round_trip(true)
        }),
    ];
    libtest_mimic::run(&Arguments::from_args(), trials).exit_code()
}

//! The real terminal: raw mode, the alternate screen, and crossterm's
//! events turned into the loop's input.

use std::{
    fs::File,
    io::{self, IsTerminal as _, Write},
    os::fd::{AsFd as _, OwnedFd},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use lsty_core::{
    case::simple_upper,
    clip::osc52,
    keys::{Mods, Named, Stroke},
    lock::Cancel,
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    crossterm::{
        event::{
            self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
            MouseButton, MouseEvent, MouseEventKind,
        },
        terminal::{disable_raw_mode, enable_raw_mode},
    },
    layout::{Position, Rect},
};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
};
use signal_hook::{
    SigId,
    consts::{SIGHUP, SIGINT},
};

use crate::{
    model::Model,
    msg::{Button, Gesture, Mouse},
    run::{Feed, Input, Screen},
    signals::Stop,
};

/// Alternate screen, cleared to the default background (some terminals
/// show what it held, and the first frame never writes a blank cell),
/// bracketed paste, focus reports, hidden cursor.
pub(crate) const ENTER: &[u8] =
    b"\x1b[?1049h\x1b[0m\x1b[2J\x1b[?2004h\x1b[?1004h\x1b[?25l";
/// Cell-motion mouse reporting with SGR coordinates.
pub(crate) const MOUSE_ON: &[u8] = b"\x1b[?1002h\x1b[?1006h";
pub(crate) const MOUSE_OFF: &[u8] = b"\x1b[?1006l\x1b[?1002l";
/// Undoes [`ENTER`] and [`MOUSE_ON`], in reverse; harmless when the mouse
/// was never asked for.
pub(crate) const LEAVE: &[u8] =
    b"\x1b[?25h\x1b[?1004l\x1b[?2004l\x1b[?1006l\x1b[?1002l\x1b[?1049l";

/// Whether a screen holds the process's terminal, from raw mode on;
/// see [`restore_after_panic`].
pub(crate) static TAKEN: AtomicBool = AtomicBool::new(false);

/// The longest the reader waits for input before it looks whether it
/// is to end.
pub(crate) const SLICE: Duration = Duration::from_millis(100);
const SLICE_POLL: Timespec = Timespec {
    tv_sec: SLICE.as_secs().cast_signed(),
    tv_nsec: SLICE.subsec_nanos() as _,
};

/// The longest ending the reader waits for its thread. Once the terminal
/// is gone, crossterm's read can keep reading nothing without returning;
/// the thread is then left to end with the process.
const END_WAIT: Duration = Duration::from_millis(500);

/// What `poll` reports of a terminal that is gone.
const GONE: PollFlags = PollFlags::HUP.union(PollFlags::ERR);

/// The terminal of the process, in raw mode on the alternate screen,
/// with mouse reporting on. Dropping it puts the terminal back.
pub struct CrosstermScreen {
    terminal: Terminal<CrosstermBackend<Out>>,
    stop: Stop,
    reader: Option<Reader>,
    /// Where the reader hands input to, once it has started.
    feed: Option<Feed>,
    /// The handler that keeps `^C` from ending us while a program owns
    /// the terminal.
    interrupt: Option<SigId>,
    /// The terminal crossterm reads, picked while it is open: once it
    /// hangs up it no longer reads as a terminal.
    tty: OwnedFd,
    /// Whether the terminal has been asked for mouse reports.
    mouse: bool,
}

/// The thread that reads the terminal's events, and the one that
/// watches for the terminal to go away.
struct Reader {
    over: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    /// Disconnected once `thread` has ended.
    ended: Receiver<()>,
    watch: JoinHandle<()>,
}

impl Reader {
    fn start(tty: OwnedFd, feed: Feed) -> io::Result<Self> {
        let over = Arc::new(AtomicBool::new(false));
        let (alive, ended) = mpsc::channel::<()>();
        let flag = Arc::clone(&over);
        let thread = thread::Builder::new()
            .name("terminal".to_owned())
            .spawn(move || {
                let _alive = alive;
                read_events(&feed, &flag);
            })?;
        let flag = Arc::clone(&over);
        let watch = thread::Builder::new()
            .name("hangup".to_owned())
            .spawn(move || watch_hangup(&tty, &flag))
            .inspect_err(|_| over.store(true, Ordering::Relaxed))?;
        Ok(Self {
            over,
            thread,
            ended,
            watch,
        })
    }

    fn end(self) {
        self.over.store(true, Ordering::Relaxed);
        // The threads have nothing to report.
        drop(self.watch.join());
        match self.ended.recv_timeout(END_WAIT) {
            Err(RecvTimeoutError::Disconnected) => drop(self.thread.join()),
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Raises SIGHUP once the terminal hangs up, so the screen's signal
/// watch, which must be installed, stops the loop: a terminal that is
/// not the controlling one sends none when it goes, and crossterm reads
/// on without telling. `poll` reports a hangup even for no events, so
/// this never takes input from the reader.
fn watch_hangup(tty: &OwnedFd, over: &AtomicBool) {
    while !over.load(Ordering::Relaxed) {
        let mut fds = [PollFd::new(tty, PollFlags::empty())];
        match poll(&mut fds, Some(&SLICE_POLL)) {
            Ok(0) | Err(Errno::INTR) => {}
            Ok(_) => {
                let [fd] = &fds;
                if fd.revents().intersects(GONE) {
                    drop(signal_hook::low_level::raise(SIGHUP));
                }
                // Otherwise the system cannot poll the terminal (POLLNVAL),
                // and there is nothing to watch.
                return;
            }
            Err(_) => return,
        }
    }
}

/// The terminal crossterm reads: standard input if it is one, else
/// `/dev/tty`.
fn input_terminal() -> io::Result<OwnedFd> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        stdin.as_fd().try_clone_to_owned()
    } else {
        File::open("/dev/tty").map(OwnedFd::from)
    }
}

/// Hands the terminal's events to `feed` until `over` is set or the
/// loop has ended.
fn read_events(feed: &Feed, over: &AtomicBool) {
    while !over.load(Ordering::Relaxed) {
        match event::poll(SLICE) {
            Ok(false) => {}
            Ok(true) => match event::read() {
                Ok(event) => {
                    if let Some(input) = input_of(&event)
                        && !feed.send(input)
                    {
                        return;
                    }
                }
                Err(e) => return feed.fail(e),
            },
            Err(e) => return feed.fail(e),
        }
    }
}

impl CrosstermScreen {
    /// Stops the reader, then gives the terminal back.
    fn release(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.end();
        }
        give_back(self.terminal.backend_mut());
    }

    fn start_reader(&mut self) -> io::Result<()> {
        if let Some(feed) = self.feed.clone() {
            let tty = self.tty.try_clone()?;
            self.reader = Some(Reader::start(tty, feed)?);
        }
        Ok(())
    }

    /// Takes over the terminal on stdout. SIGHUP and SIGTERM
    /// end the loop like a quit.
    ///
    /// # Errors
    ///
    /// The terminal cannot be found, switched to raw mode or drawn on.
    pub fn open() -> io::Result<Self> {
        let tty = input_terminal()?;
        let stop = Stop::new()?;
        let mut terminal =
            Terminal::new(CrosstermBackend::new(Out(io::stdout())))?;
        // crossterm picks the terminal it reads on its first poll; make
        // that now too, not on the reader thread once it may be gone. In
        // raw mode only: a cooked terminal with a pending end of file
        // would block the poll.
        enter(terminal.backend_mut())
            .and_then(|()| event::poll(Duration::ZERO).map(drop))
            .inspect_err(|_| give_back(terminal.backend_mut()))?;
        Ok(Self {
            terminal,
            stop,
            reader: None,
            feed: None,
            interrupt: None,
            tty,
            mouse: false,
        })
    }
}

/// Takes the terminal: raw mode, held from then on (so a panic gives it
/// back), then the screen modes.
fn enter(out: &mut impl Write) -> io::Result<()> {
    enable_raw_mode()?;
    TAKEN.store(true, Ordering::SeqCst);
    out.write_all(ENTER)?;
    out.flush()
}

/// Gives the terminal back if a screen holds it. A release build aborts
/// on a panic without dropping the screen, so the binary's panic hook
/// calls this.
pub fn restore_after_panic() {
    give_back(&mut io::stdout());
}

/// Gives the terminal back through `out` once, if a screen holds it;
/// errors cannot be dealt with here.
fn give_back(out: &mut impl Write) {
    if TAKEN.swap(false, Ordering::SeqCst) {
        drop(disable_raw_mode());
        drop(out.write_all(LEAVE));
        drop(out.flush());
    }
}

impl Drop for CrosstermScreen {
    fn drop(&mut self) {
        self.release();
    }
}

/// The screen's output. While the screen does not hold the terminal, a
/// failed write is as good as done: nothing is left to tell about it.
/// Dropping the terminal shows the cursor again; on a terminal that has
/// gone away the write fails, and ratatui then prints to standard error,
/// which panics when that is the same terminal.
struct Out<W = io::Stdout>(W);

impl<W: Write> Write for Out<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.0.write(buf) {
            Err(_) if !TAKEN.load(Ordering::SeqCst) => Ok(buf.len()),
            other => other,
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0.flush() {
            Err(_) if !TAKEN.load(Ordering::SeqCst) => Ok(()),
            other => other,
        }
    }
}

impl Screen for CrosstermScreen {
    fn size(&mut self) -> io::Result<(u16, u16)> {
        let size = self.terminal.size()?;
        Ok((size.width, size.height))
    }

    fn cancel(&self) -> Cancel {
        self.stop.cancel()
    }

    fn draw(&mut self, model: &Model) -> io::Result<()> {
        let want = model.deps.config.mouse;
        if want != self.mouse {
            let out = self.terminal.backend_mut();
            out.write_all(if want { MOUSE_ON } else { MOUSE_OFF })?;
            out.flush()?;
            self.mouse = want;
        }
        self.terminal
            .draw(|frame| {
                model.draw(frame.buffer_mut());
                if let Some(at) = model.cursor_at() {
                    frame.set_cursor_position(at);
                }
            })
            .map(drop)
    }

    fn copy(&mut self, text: &[u8]) {
        let out = self.terminal.backend_mut();
        // Whether the terminal takes it cannot be known.
        drop(out.write_all(&osc52(text)).and_then(|()| out.flush()));
    }

    fn start(&mut self, feed: Feed) -> io::Result<()> {
        self.stop.start(feed.clone())?;
        self.feed = Some(feed);
        self.start_reader()
    }

    fn suspend(&mut self) -> io::Result<()> {
        // The program that runs now owns the terminal: a panic must not
        // restore it under that program.
        self.release();
        // `LEAVE` turned the reports off; the next draw asks again.
        self.mouse = false;
        // The terminal is cooked now, so `^C` signals the whole group.
        // A handler, not SIG_IGN: the program starts with the default.
        let flag = Arc::new(AtomicBool::new(false));
        self.interrupt = Some(signal_hook::flag::register(SIGINT, flag)?);
        Ok(())
    }

    fn resume(&mut self) -> io::Result<()> {
        if let Some(id) = self.interrupt.take() {
            signal_hook::low_level::unregister(id);
        }
        enter(self.terminal.backend_mut())?;
        // The screen is clear, but ratatui still holds the last frame and
        // would write only what changed. `Terminal::clear` asks the
        // terminal where the cursor is, and nothing reads the answer yet;
        // resizing forgets the frame too.
        let size = self.terminal.size()?;
        self.terminal
            .resize(Rect::new(0, 0, size.width, size.height))?;
        self.start_reader()
    }
}

/// What the loop makes of an event; a mouse that moves with no button
/// held is not used.
fn input_of(event: &Event) -> Option<Input> {
    match event {
        Event::Key(key) => stroke_of(*key).map(Input::Key),
        Event::Resize(w, h) => Some(Input::Resize(*w, *h)),
        Event::Paste(text) => Some(Input::Paste(text.clone())),
        Event::Mouse(mouse) => mouse_of(*mouse).map(Input::Mouse),
        Event::FocusGained => Some(Input::Focus(true)),
        Event::FocusLost => Some(Input::Focus(false)),
    }
}

fn button_of(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right | MouseButton::Middle => Button::Other,
    }
}

/// The mouse event of crossterm's, when it is one of the kinds that do
/// anything: a button going down or up, a drag, a turn of the wheel.
pub(crate) fn mouse_of(event: MouseEvent) -> Option<Mouse> {
    let gesture = match event.kind {
        MouseEventKind::Down(b) => Gesture::Down(button_of(b)),
        MouseEventKind::Up(_) => Gesture::Up,
        MouseEventKind::Drag(b) => Gesture::Drag(button_of(b)),
        MouseEventKind::ScrollUp => Gesture::Wheel { up: true },
        MouseEventKind::ScrollDown => Gesture::Wheel { up: false },
        MouseEventKind::Moved
        | MouseEventKind::ScrollLeft
        | MouseEventKind::ScrollRight => return None,
    };
    Some(Mouse {
        gesture,
        at: Position::new(event.column, event.row),
        shift: event.modifiers.contains(KeyModifiers::SHIFT),
    })
}

/// The key of a key press, in the notation of the key bindings. A
/// release is no key.
fn stroke_of(key: KeyEvent) -> Option<Stroke> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    let held = |m| key.modifiers.contains(m);
    let mut mods = Mods::NONE;
    if held(KeyModifiers::CONTROL) {
        mods = mods.with(Mods::CTRL);
    }
    if held(KeyModifiers::ALT) {
        mods = mods.with(Mods::ALT);
    }
    if let KeyCode::Char(c) = key.code {
        let c = if held(KeyModifiers::SHIFT) {
            simple_upper(c)
        } else {
            c
        };
        return Some(Stroke::char(c).with_mods(mods));
    }
    if held(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab {
        mods = mods.with(Mods::SHIFT);
    }
    named(key.code).map(|n| Stroke::named(n).with_mods(mods))
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "the other keys have no name in the notation"
)]
fn named(code: KeyCode) -> Option<Named> {
    match code {
        KeyCode::Enter => Some(Named::Cr),
        KeyCode::Esc => Some(Named::Esc),
        KeyCode::Tab | KeyCode::BackTab => Some(Named::Tab),
        KeyCode::Backspace => Some(Named::Bs),
        KeyCode::Delete => Some(Named::Del),
        KeyCode::Up => Some(Named::Up),
        KeyCode::Down => Some(Named::Down),
        KeyCode::Left => Some(Named::Left),
        KeyCode::Right => Some(Named::Right),
        KeyCode::Home => Some(Named::Home),
        KeyCode::End => Some(Named::End),
        KeyCode::PageUp => Some(Named::PageUp),
        KeyCode::PageDown => Some(Named::PageDown),
        KeyCode::F(n) => Named::function(n),
        _ => None,
    }
}

#[cfg(test)]
mod terminal_tests;

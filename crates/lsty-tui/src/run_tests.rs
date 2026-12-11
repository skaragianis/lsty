use std::{
    cell::Cell,
    fs, io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use lsty_core::{
    config::Config,
    errs::{Code, Error},
    keys::Stroke,
    lock::{Cancel, Mode, Want, acquire},
};
use ratatui::layout::Position;

use crate::{
    Notice, Sink,
    focus::Focus,
    model::Model,
    msg::{Button, Gesture, Mouse, Msg},
    run::{Event, Feed, Input, Screen, Timers, event_loop, report, run_with},
    test_util::{
        SAMPLE, alone, deps, held_lock, start, workdir, workdir_model,
    },
};

/// A terminal that plays the inputs it is given, then stops.
struct Script {
    size: (u16, u16),
    inputs: Vec<Input>,
    drawn: Arc<AtomicUsize>,
}

impl Script {
    fn new(inputs: impl IntoIterator<Item = Input>) -> Self {
        Self {
            size: (80, 24),
            inputs: inputs.into_iter().collect(),
            drawn: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl Screen for Script {
    fn size(&mut self) -> io::Result<(u16, u16)> {
        Ok(self.size)
    }

    fn draw(&mut self, _: &Model) -> io::Result<()> {
        self.drawn.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn start(&mut self, feed: Feed) -> io::Result<()> {
        for input in self.inputs.drain(..) {
            feed.send(input);
        }
        feed.send(Input::Stop);
        Ok(())
    }
}

fn key(c: char) -> Input {
    Input::Key(Stroke::char(c))
}

#[test]
fn q_ends_the_loop_with_code_0() {
    let dir = workdir(SAMPLE);
    let screen = Script::new([key('j'), key('q'), key('j')]);
    let drawn = Arc::clone(&screen.drawn);
    let mut stderr = Vec::new();
    let code = run_with(
        start(dir.path()),
        deps(dir.path(), Config::default()),
        || Ok(screen),
        &mut stderr,
    );
    assert_eq!(code, 0);
    assert_eq!(String::from_utf8_lossy(&stderr), "");
    assert_eq!(drawn.load(Ordering::Relaxed), 0, "queued keys draw nothing");
}

/// A terminal that hands its feed to the test's helper thread.
struct Contended {
    feed: Sender<Feed>,
    cursor: Arc<AtomicUsize>,
}

impl Screen for Contended {
    fn size(&mut self) -> io::Result<(u16, u16)> {
        Ok((80, 24))
    }

    fn draw(&mut self, model: &Model) -> io::Result<()> {
        self.cursor.store(model.cursor, Ordering::Relaxed);
        Ok(())
    }

    fn start(&mut self, feed: Feed) -> io::Result<()> {
        self.feed.send(feed).map_err(io::Error::other)
    }
}

#[test]
fn keys_are_handled_while_a_reload_waits_for_a_lock() {
    let dir = workdir(SAMPLE);
    let mut d = deps(dir.path(), Config::default());
    d.config.lock_timeout = Duration::from_secs(10);
    let slot: Arc<Mutex<Option<Sink>>> = Arc::default();
    let shared = Arc::clone(&slot);
    let mut s = start(dir.path());
    s.watch = Some(Box::new(move |_, sink| {
        if let Ok(mut s) = shared.lock() {
            *s = Some(sink);
        }
        Ok(Box::new(Idle))
    }));
    let (todo, path) = (s.found.todo.clone(), dir.path().join("todo.txt"));
    let (release, wait) = channel::<()>();
    let (send, feeds) = channel::<Feed>();
    let cursor = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&cursor);
    // The helper holds the lock, changes the file, tells the model, and
    // presses keys while the reload waits for the lock.
    let helper = thread::spawn(move || {
        let Ok(feed) = feeds.recv() else { return };
        let lock = acquire(
            &[Want {
                file: todo,
                mode: Mode::Exclusive,
            }],
            Duration::from_secs(5),
            &Cancel::new(),
        );
        let Ok(mut held) = lock else { return };
        drop(fs::write(path, "Changed +work\n"));
        if let Some(sink) = slot.lock().ok().and_then(|s| s.clone()) {
            sink(Notice::Changed);
        }
        // The debounce passes and the reading waits for the lock.
        thread::sleep(Duration::from_millis(400));
        feed.send(key('j'));
        // The key is drawn before the next one is sent, as the keys of a
        // person are.
        for _ in 0..500 {
            if seen.load(Ordering::Relaxed) == 1 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        feed.send(key('q'));
        // The lock stays held until the run has ended.
        wait.recv().ok();
        drop(held.release());
    });
    let screen = Contended {
        feed: send,
        cursor: Arc::clone(&cursor),
    };
    let at = Instant::now();
    let mut stderr = Vec::new();
    let code = run_with(s, d, || Ok(screen), &mut stderr);
    let took = at.elapsed();
    release.send(()).unwrap_or_else(|e| panic!("{e}"));
    // The reading would wait 10 s for the lock, which is held until
    // now; the keys do not wait for it.
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert_eq!(code, 0);
    assert_eq!(cursor.load(Ordering::Relaxed), 1, "j moved the cursor");
    helper.join().unwrap_or_else(|_| panic!("helper panicked"));
}

struct Idle;

impl crate::Watcher for Idle {
    fn rewatch(&mut self) -> Result<(), lsty_core::errs::Fail> {
        Ok(())
    }
}

#[test]
fn a_busy_lock_ends_the_run_with_its_error() {
    let dir = workdir(SAMPLE);
    let mut d = deps(dir.path(), Config::default());
    d.config.lock_timeout = Duration::from_millis(50);
    let s = start(dir.path());
    let mut held = held_lock(dir.path());
    let opened = Cell::new(false);
    let mut stderr = Vec::new();
    let code = run_with(
        s,
        d,
        || {
            opened.set(true);
            Ok(Script::new([]))
        },
        &mut stderr,
    );
    held.release().unwrap_or_else(|e| panic!("{}", e.message()));
    assert_eq!(code, 4);
    let text = String::from_utf8_lossy(&stderr);
    assert_eq!(text, "lsty: todo.txt is busy (locked by another writer)\n");
    assert!(!opened.get(), "the terminal is not taken over");
}

#[test]
fn a_screen_that_cannot_be_opened_ends_the_run_with_the_system_text() {
    for (err, want) in [
        (io::Error::other("no terminal"), "no terminal"),
        (io::Error::from(rustix::io::Errno::IO), "input/output error"),
    ] {
        let dir = workdir(SAMPLE);
        let mut stderr = Vec::new();
        let code = run_with::<Script>(
            start(dir.path()),
            deps(dir.path(), Config::default()),
            move || Err(err),
            &mut stderr,
        );
        assert_eq!(code, 1);
        assert_eq!(
            String::from_utf8_lossy(&stderr),
            format!("lsty: terminal: {want}\n")
        );
    }
}

#[test]
fn an_error_reported_to_the_terminal_draws_its_control_characters() {
    let err = Error::new(
        Code::Io,
        lsty_core::errs::Fail::of(&io::Error::other(
            "read a\u{1b}[2J\u{9b}\u{7f}\u{7}.txt",
        )),
    )
    .with_hint(lsty_core::errs::Hint::KeptIn("\u{1b}]0;x\u{7}".into()));
    let mut stderr = Vec::new();
    assert_eq!(report(&err, &mut stderr), err.exit());
    let want = "lsty: read a\u{241b}[2J\u{fffd}\u{2421}\u{2407}.txt\n\
                hint: your text is in \u{241b}]0;x\u{2407}\n";
    assert_eq!(String::from_utf8(stderr).unwrap(), want);
}

/// A terminal that says at once that it can no longer be read.
struct Gone;

impl Screen for Gone {
    fn size(&mut self) -> io::Result<(u16, u16)> {
        Ok((80, 24))
    }

    fn draw(&mut self, _: &Model) -> io::Result<()> {
        Ok(())
    }

    fn start(&mut self, feed: Feed) -> io::Result<()> {
        feed.fail(io::Error::other("gone"));
        feed.send(Input::Stop);
        Ok(())
    }
}

#[test]
fn a_terminal_that_cannot_be_read_ends_the_run_with_its_error() {
    let dir = workdir(SAMPLE);
    let mut stderr = Vec::new();
    let code = run_with(
        start(dir.path()),
        deps(dir.path(), Config::default()),
        || Ok(Gone),
        &mut stderr,
    );
    assert_eq!(code, 1);
    assert_eq!(String::from_utf8_lossy(&stderr), "lsty: terminal: gone\n");
}

#[test]
fn timers_wait_for_the_first_that_is_due() {
    let mut timers = Timers::default();
    assert_eq!(timers.wait(), None);
    timers.add(Duration::from_hours(2), Msg::Minute);
    timers.add(Duration::from_hours(1), Msg::Minute);
    let wait = timers.wait().unwrap_or_default();
    assert!(wait > Duration::from_mins(50), "{wait:?}");
    assert!(wait <= Duration::from_hours(1), "{wait:?}");
}

/// What each frame showed: whether the terminal was unfocused, and the box
/// with focus.
type Frames = Arc<Mutex<Vec<(bool, Focus)>>>;

/// A terminal that notes, for each frame, whether the terminal is unfocused
/// and which box has focus. After the first frame it reports focus lost,
/// then, after the second, focus gained and the press of a click on the
/// detail panel together, as tmux sends them, and after the third the
/// release, as a person's finger lets go.
struct Refocus {
    feed: Option<Feed>,
    frames: Frames,
}

impl Screen for Refocus {
    fn size(&mut self) -> io::Result<(u16, u16)> {
        Ok((130, 30))
    }

    fn draw(&mut self, model: &Model) -> io::Result<()> {
        let Ok(mut frames) = self.frames.lock() else {
            return Ok(());
        };
        frames.push((model.unfocused, model.focus));
        let at = Position::new(120, 10);
        let mouse = |gesture| {
            Input::Mouse(Mouse {
                gesture,
                at,
                shift: false,
            })
        };
        if let Some(feed) = &self.feed {
            match frames.len() {
                1 => {
                    feed.send(Input::Focus(false));
                }
                2 => {
                    feed.send(Input::Focus(true));
                    feed.send(mouse(Gesture::Down(Button::Left)));
                }
                3 => {
                    feed.send(mouse(Gesture::Up));
                }
                _ => {
                    feed.send(Input::Stop);
                }
            }
        }
        Ok(())
    }

    fn start(&mut self, feed: Feed) -> io::Result<()> {
        self.feed = Some(feed);
        Ok(())
    }
}

// A key queued behind a list that changed by itself finds it drawn.
#[test]
fn a_list_that_changed_by_itself_is_drawn_before_queued_keys() {
    let (dir, mut model) = workdir_model(SAMPLE, alone());
    model.update(Msg::Minute);
    model.update(Msg::Reload);
    let (tx, rx) = channel();
    for event in [Event::Input(key('j')), Event::Input(key('k'))] {
        tx.send(event).unwrap();
    }
    let mut screen = Script::new([]);
    event_loop(&mut model, &mut screen, &tx, &rx).unwrap();
    assert_eq!(screen.drawn.load(Ordering::Relaxed), 1);
    drop(dir);
}

#[test]
fn a_press_that_brings_focus_back_is_drawn_without_the_old_box_lit() {
    let dir = workdir(SAMPLE);
    let frames = Arc::default();
    let screen = Refocus {
        feed: None,
        frames: Arc::clone(&frames),
    };
    let mut stderr = Vec::new();
    let code = run_with(
        start(dir.path()),
        deps(dir.path(), Config::default()),
        || Ok(screen),
        &mut stderr,
    );
    assert_eq!(code, 0);
    let frames = frames.lock().map_or_default(|f| f.clone());
    assert_eq!(
        frames,
        [
            (false, Focus::List),
            (true, Focus::List),
            (false, Focus::Detail),
            (false, Focus::Detail)
        ]
    );
}

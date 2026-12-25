use std::{cell::Cell, fs, path::Path, rc::Rc};

use jiff::{SignedDuration, Timestamp};
use lsty_core::{
    config::{Config, Hidden, Warning},
    errs::Invalid,
    keys::Mode,
};
use ratatui::{
    crossterm::event::{
        KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    layout::Position,
};
use tempfile::TempDir;

use crate::{
    detail::detail_rows,
    filter::Filter,
    hit::{Kind, Pane, Target},
    model::Model,
    msg::{Button, Gesture, Mouse, Msg},
    segments::line_field,
    terminal::mouse_of,
    test_util::{
        NOW, SAMPLE, above, alone, click, cursor_text, deps, expiry, instant,
        keys, load_of, press, reload, start, started, started_from, todo_of,
        workdir, workdir_model,
    },
};

/// Lines of the document, lines of the panel, the first line shown, and
/// which line each panel line shows.
type View = (usize, usize, usize, &'static [Option<usize>]);

const VIEWS: [(&str, View); 6] = [
    (
        "top of long content",
        (
            20,
            8,
            0,
            &[
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                None,
            ],
        ),
    ),
    (
        "after one notch",
        (
            20,
            8,
            3,
            &[
                None,
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                Some(7),
                Some(8),
                None,
            ],
        ),
    ),
    (
        "end of content",
        (
            20,
            8,
            99,
            &[
                None,
                Some(13),
                Some(14),
                Some(15),
                Some(16),
                Some(17),
                Some(18),
                Some(19),
            ],
        ),
    ),
    (
        "top again",
        (
            20,
            8,
            0,
            &[
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                None,
            ],
        ),
    ),
    ("content that fits", (3, 8, 5, &[Some(0), Some(1), Some(2)])),
    (
        "content as long as the panel",
        (
            8,
            8,
            1,
            &[
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                Some(7),
            ],
        ),
    ),
];

#[test]
fn the_detail_panel_shows_the_lines_its_view_starts_at() {
    for (name, (n, h, top, want)) in VIEWS {
        assert_eq!(detail_rows(n, h, top), want, "{name}");
    }
}

/// The line, the width of its rows, the row and column pressed, and the
/// position the text cursor goes to.
type Place = (&'static str, usize, usize, usize, usize);

const PLACES: [(&str, Place); 15] = [
    ("inside the text", ("A +work", 40, 0, 3, 3)),
    ("inside a date", ("2026-09-01 A", 40, 0, 7, 7)),
    ("past the end of the text", ("A +work", 40, 0, 40, 7)),
    (
        "before the floor of a done task",
        ("x 2026-09-28 Fix", 40, 0, 0, 2),
    ),
    (
        "before a mark on the done mark's space",
        ("x \u{301}foo", 40, 0, 0, 3),
    ),
    (
        "past an id that ends in marks",
        ("Buy id:a\u{301}\u{301}\u{301}\u{301}", 40, 0, 20, 12),
    ),
    (
        "on a cell after a control and marks in an id, the start",
        (
            "Buy id:\u{7}a\u{301}\u{301}\u{301}\u{301}\u{301}bcdefg",
            40,
            0,
            9,
            4,
        ),
    ),
    (
        "on the second cell of a wide letter in an id, the nearer end",
        ("Buy id:\u{754C}a", 40, 0, 8, 9),
    ),
    (
        "on the second row of an id with wide letters wrapped over two",
        ("ab id:xy\u{65E5}\u{65E5}\u{65E5}", 6, 2, 0, 3),
    ),
    // Rows of 8: "one two " / "three " / "four".
    (
        "on the first row of a wrapped line",
        ("one two three four", 8, 0, 4, 4),
    ),
    ("inside the second row", ("one two three four", 8, 1, 2, 10)),
    (
        "past the end of the second row",
        ("one two three four", 8, 1, 7, 13),
    ),
    (
        "past the end of the last row",
        ("one two three four", 8, 2, 9, 18),
    ),
    (
        "between the two places of a token, the lower",
        ("a id:x b", 20, 0, 4, 2),
    ),
    (
        "on a mark's cell, the place after it of two as near",
        ("\u{301}b", 40, 0, 0, 1),
    ),
];

#[test]
fn a_press_in_the_field_rests_on_the_nearest_editable_place() {
    for (name, (raw, w, row, col, want)) in PLACES {
        let mut field = line_field(raw, 0, true);
        field.place(field.place_at(w, row, col));
        assert_eq!(field.chars(field.cursor()), want, "{name}");
    }
}

fn event(kind: MouseEventKind, mods: KeyModifiers) -> MouseEvent {
    MouseEvent {
        kind,
        column: 7,
        row: 3,
        modifiers: mods,
    }
}

#[test]
fn the_terminal_mouse_is_the_loops_mouse() {
    let none = KeyModifiers::NONE;
    let left = MouseButton::Left;
    let cases = [
        (
            event(MouseEventKind::Down(left), none),
            Some(Gesture::Down(Button::Left)),
        ),
        (
            event(MouseEventKind::Up(MouseButton::Right), none),
            Some(Gesture::Up),
        ),
        (
            event(MouseEventKind::Drag(MouseButton::Middle), none),
            Some(Gesture::Drag(Button::Other)),
        ),
        (
            event(MouseEventKind::ScrollUp, none),
            Some(Gesture::Wheel { up: true }),
        ),
        (
            event(MouseEventKind::ScrollDown, none),
            Some(Gesture::Wheel { up: false }),
        ),
        (event(MouseEventKind::Moved, none), None),
        (event(MouseEventKind::ScrollLeft, none), None),
    ];
    for (raw, gesture) in cases {
        let got = mouse_of(raw);
        assert_eq!(got.map(|m| m.gesture), gesture, "{raw:?}");
        assert!(got.is_none_or(|m| m.at == Position::new(7, 3) && !m.shift));
    }
    let shifted = event(MouseEventKind::Down(left), KeyModifiers::SHIFT);
    assert!(mouse_of(shifted).is_some_and(|m| m.shift));
}

/// A model of `todo` whose clock the test sets.
fn timed(dir: &Path) -> (Model, Rc<Cell<Timestamp>>) {
    let clock = Rc::new(Cell::new(instant(NOW)));
    let mut d = deps(dir, alone());
    let read = Rc::clone(&clock);
    d.now = Box::new(move || read.get());
    (started(d), clock)
}

fn after(clock: &Cell<Timestamp>, millis: i64) {
    let step = SignedDuration::from_millis(millis);
    if let Ok(at) = clock.get().checked_add(step) {
        clock.set(at);
    }
}

/// How long after a click on a row a second click on it is still a
/// double-click: the answer is whether INSERT mode opened.
const GAPS: [(i64, bool); 4] =
    [(0, true), (299, true), (300, true), (301, false)];

#[test]
fn a_double_click_is_two_clicks_within_300_ms() {
    for (millis, doubled) in GAPS {
        let dir = workdir("A\nB\nC\n");
        let (mut model, clock) = timed(dir.path());
        click(&mut model, 5, 2);
        after(&clock, millis);
        click(&mut model, 5, 2);
        assert_eq!(model.mode() == Mode::Insert, doubled, "{millis} ms");
    }
}

#[test]
fn a_click_on_another_row_is_no_double_click() {
    let dir = workdir("A\nB\nC\n");
    let (mut model, clock) = timed(dir.path());
    click(&mut model, 5, 1);
    after(&clock, 10);
    click(&mut model, 5, 2);
    assert_eq!(model.mode(), Mode::Normal);
    assert_eq!(model.cursor, 1);
}

fn long_list(n: usize) -> String {
    let lines: Vec<String> = (1..=n).map(|i| format!("Task {i:03}")).collect();
    lines.join("\n") + "\n"
}

fn wheel(model: &mut Model, up: bool, x: u16, y: u16) {
    let gesture = Gesture::Wheel { up };
    let shift = false;
    model.update(Msg::Mouse(Mouse {
        gesture,
        at: Position::new(x, y),
        shift,
    }));
}

#[test]
fn the_wheel_moves_three_rows_and_leaves_the_cursor_on_its_task() {
    let (_dir, mut model) = workdir_model(&long_list(100), alone());
    wheel(&mut model, false, 10, 5);
    assert_eq!((model.top, model.cursor), (3, 0));
    assert!(model.cursor_hidden());
    wheel(&mut model, true, 10, 5);
    assert_eq!((model.top, model.cursor), (0, 0));
    assert!(!model.cursor_hidden());
    wheel(&mut model, true, 10, 5);
    assert_eq!((model.top, model.cursor), (0, 0));
    for _ in 0..100 {
        wheel(&mut model, false, 10, 5);
    }
    assert_eq!(model.top, model.rows.len() - model.pane_rows());
    assert_eq!(model.cursor, 0);
    // A refilter that comes after it keeps the view.
    let (_dir, mut model) = workdir_model(&long_list(100), alone());
    model.refilter.owed = true;
    wheel(&mut model, false, 10, 5);
    model.flush_refilter();
    assert_eq!((model.top, model.cursor), (3, 0));
}

#[test]
fn a_key_brings_the_hidden_cursor_back_before_it_acts() {
    let (_dir, mut model) = workdir_model(&long_list(100), alone());
    for _ in 0..4 {
        wheel(&mut model, false, 10, 5);
    }
    press(&mut model, "j");
    assert_eq!(model.cursor, 1);
    assert!(!model.cursor_hidden());
    assert_eq!(model.top, 0);
}

#[test]
fn changes_while_the_cursor_is_out_of_view_keep_the_view() {
    let (dir, mut model) = workdir_model(&long_list(100), alone());
    for _ in 0..4 {
        wheel(&mut model, false, 10, 5);
    }
    model.rebuild();
    assert_eq!((model.top, model.cursor), (12, 0));
    model.update(Msg::Resize(80, 30));
    assert_eq!((model.top, model.cursor), (12, 0));
    for _ in 0..100 {
        wheel(&mut model, false, 10, 5);
    }
    fs::write(dir.path().join("todo.txt"), long_list(101))
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    assert_eq!(model.rows.len(), 101);
    assert_eq!(model.top, 101 - model.pane_rows());
    assert_eq!(model.cursor, 0);
}

#[test]
fn the_wheel_keeps_the_selection_in_visual_mode() {
    let (_dir, mut model) = workdir_model(&long_list(100), alone());
    press(&mut model, "vj");
    wheel(&mut model, false, 10, 5);
    assert_eq!(model.mode(), Mode::Visual);
    assert_eq!(model.selected_rows(), Some((0, 1)));
}

#[test]
fn the_wheel_does_nothing_over_the_status_line_or_a_closed_input() {
    let (_dir, mut model) = workdir_model(&long_list(100), alone());
    wheel(&mut model, false, 10, 23);
    assert_eq!(model.top, 0);
    // The `:` line, the theme picker and the field each keep the wheel
    // from the list.
    for open in [":", ":theme<CR>", "a"] {
        keys(&mut model, open);
        wheel(&mut model, false, 10, 5);
        assert_eq!(model.top, 0, "{open}");
        keys(&mut model, "<Esc>");
    }
}

#[test]
fn a_drag_below_the_pane_scrolls_and_grows_the_selection() {
    let (_dir, mut model) = workdir_model(&long_list(100), alone());
    let down = Gesture::Down(Button::Left);
    let drag = Gesture::Drag(Button::Left);
    let mut send = |gesture, y| {
        let shift = false;
        model.update(Msg::Mouse(Mouse {
            gesture,
            at: Position::new(5, y),
            shift,
        }));
    };
    send(down, 20);
    for _ in 0..10 {
        send(drag, 23);
    }
    assert_eq!(model.mode(), Mode::Visual);
    assert_eq!(model.top, 10);
    assert_eq!(model.selected_rows(), Some((19, 30)));
}

#[test]
fn a_drag_to_the_first_row_of_the_pane_does_not_scroll() {
    let (_dir, mut model) = workdir_model(&long_list(100), alone());
    wheel(&mut model, false, 10, 5);
    let (down, drag) =
        (Gesture::Down(Button::Left), Gesture::Drag(Button::Left));
    send(&mut model, down, 5);
    send(&mut model, drag, 1);
    assert_eq!(model.top, 3);
    assert_eq!(model.selected_rows(), Some((3, 7)));
    send(&mut model, drag, 0);
    assert_eq!(model.top, 2);
}

#[test]
fn a_cut_wide_chip_has_no_hit_on_the_blank_after_its_ellipsis() {
    let (_dir, mut model) = workdir_model(SAMPLE, Config::default());
    model.search = Filter::parse("日本語").unwrap();
    // "[1]─" and "日" and "…" leave two blank cells of the nine.
    assert_eq!(model.chip_cells(7), vec![(5, 1)]);
    assert_eq!(model.chip_cells(11), vec![(5, 5)]);
    assert_eq!(model.chip_cells(30), vec![(5, 6)]);
    // A cut that falls in the gap before the next chip ends on the chip,
    // and a click on the ellipsis is a click on that chip.
    model.search = Filter::parse("日本語 abc").unwrap();
    assert_eq!(model.chip_cells(15), vec![(5, 7)]);
    // A chip that fills the title, with another after it, gives way too.
    model.search = Filter::parse("日本語 abc x").unwrap();
    assert_eq!(model.chip_cells(17), vec![(5, 7)]);
}

/// A model of A to E after `typed`, which holds a row, and the timer its
/// last key set.
fn held_after(typed: &str) -> (TempDir, Model, Option<Msg>) {
    let config = Config {
        hidden_tasks: vec![Hidden::Done],
        ..Config::default()
    };
    let (dir, mut m) = workdir_model("A\nB\nC\nD\nE\n", config);
    m.update(Msg::Resize(100, 30));
    let timer = expiry(&keys(&mut m, typed));
    (dir, m, timer)
}

fn send(m: &mut Model, gesture: Gesture, y: u16) {
    let at = Position::new(20, y);
    let shift = false;
    m.update(Msg::Mouse(Mouse { gesture, at, shift }));
}

type Events<'a> = &'a [(Gesture, u16)];

// Rows held in view stay under a pressed button, whatever else happens
// meanwhile, and leave with its release: a click hits what was under
// the pointer when it went down.
#[test]
fn a_gesture_after_x_hits_the_rows_it_pressed() {
    let down = Gesture::Down(Button::Left);
    let drag = Gesture::Drag(Button::Left);
    let wheel = Gesture::Wheel { up: false };
    let up = Gesture::Up;
    let cases: [(Events<'_>, &str, Mode); 4] = [
        (&[(down, 4), (up, 4)], "D", Mode::Normal),
        (&[(down, 5), (up, 5)], "E", Mode::Normal),
        (&[(down, 5), (drag, 4), (up, 4)], "D", Mode::Visual),
        (&[(down, 4), (wheel, 4), (up, 4)], "D", Mode::Normal),
    ];
    for (events, at, mode) in cases {
        let (_dir, mut m, _) = held_after("jjx");
        for &(gesture, y) in events {
            send(&mut m, gesture, y);
        }
        assert_eq!(cursor_text(&m), at, "{events:?}");
        assert_eq!(m.mode(), mode, "{events:?}");
        assert!(m.rows.iter().all(|r| !r.sticky), "{events:?}");
    }
}

#[test]
fn the_timer_waits_for_the_button_and_a_key_does_not() {
    let (_dir, mut m, timer) = held_after("jjx");
    send(&mut m, Gesture::Down(Button::Left), 4);
    m.update(timer.expect("a timer was set"));
    assert_eq!(m.rows.iter().filter(|r| r.sticky).count(), 1);
    send(&mut m, Gesture::Up, 4);
    assert_eq!(cursor_text(&m), "D");
    assert!(m.rows.iter().all(|r| !r.sticky));
    // A press whose release never comes is let go at the next key, and
    // so is the row the cursor was on.
    let (_dir, mut m, timer) = held_after("Gx");
    send(&mut m, Gesture::Down(Button::Left), 2);
    m.update(timer.expect("a timer was set"));
    keys(&mut m, "<Esc>");
    assert!(m.rows.iter().all(|r| !r.sticky));
    // A selection keeps the row it started from past a message's timer,
    // and past the release of the drag that made it.
    let (_dir, mut m, timer) = held_after("Gxvkt");
    m.update(timer.expect("a timer was set"));
    assert_eq!(m.selected_rows(), Some((3, 4)));
    let (_dir, mut m, _) = held_after("Gx");
    send(&mut m, Gesture::Down(Button::Left), 5);
    send(&mut m, Gesture::Drag(Button::Left), 4);
    send(&mut m, Gesture::Up, 4);
    assert_eq!(m.selected_rows(), Some((3, 4)));
}

// A press holds no row that an outside change takes out of the view: it
// leaves at once, on a tick as on a reload, and the release hits nothing.
#[test]
fn a_press_holds_no_row_an_outside_change_takes() {
    let (dir, mut m, _) = held_after("");
    send(&mut m, Gesture::Down(Button::Left), 2);
    fs::write(dir.path().join("todo.txt"), "A\nx 2026-09-29 B\nC\nD\nE\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let msg = load_of(m.update(Msg::Minute)).read();
    m.update(msg);
    assert_eq!(m.rows.len(), 4);
    assert!(m.rows.iter().all(|r| !r.sticky));
    let before = todo_of(dir.path());
    send(&mut m, Gesture::Up, 2);
    assert_eq!(todo_of(dir.path()), before);
    assert_eq!(cursor_text(&m), "A");
}

// A key ends the press, so its release clicks nothing.
#[test]
fn a_key_ends_the_press_and_its_release_clicks_nothing() {
    let (_dir, mut m, _) = held_after("jjx");
    send(&mut m, Gesture::Down(Button::Left), 4);
    keys(&mut m, "<Esc>");
    send(&mut m, Gesture::Up, 4);
    assert_eq!(cursor_text(&m), "D");
}

/// The `k` of the `(k of 12)` a start warning shows on the status line,
/// or the row above it, when one does.
fn step(m: &Model) -> Option<usize> {
    let lines = crate::test_util::screen(m, 80, 24);
    let tail = lines[lines.len() - 2..].join("\n");
    let (head, _) = tail.split_once(" of 12)")?;
    head.rsplit('(').next()?.parse().ok()
}

/// The input of that name, at a cell of the list.
fn input(name: &str) -> Msg {
    let gesture = match name {
        "paste" => return Msg::Paste("zz".to_owned()),
        "right" => Gesture::Down(Button::Other),
        "left" => Gesture::Down(Button::Left),
        "up" => Gesture::Up,
        "drag" => Gesture::Drag(Button::Left),
        "wheel" => Gesture::Wheel { up: false },
        _ => panic!("{name}"),
    };
    let (at, shift) = (Position::new(20, 5), false);
    Msg::Mouse(Mouse { gesture, at, shift })
}

fn twelve_warnings(todo: &str) -> (TempDir, Model) {
    twelve_in(todo, Config::default())
}

fn twelve_in(todo: &str, config: Config) -> (TempDir, Model) {
    let dir = workdir(todo);
    let d = deps(dir.path(), config);
    let mut s = start(dir.path());
    s.warnings = (0..12)
        .map(|_| Warning::config(Invalid::HomeOnly))
        .collect();
    (dir, started_from(s, d))
}

// A press on the line is a click that finds no row: the line's own
// release leaves no press set.
fn a_release_the_command_line_swallows_leaves_no_press() {
    let (_dir, mut m, _) = held_after("jjx");
    send(&mut m, Gesture::Down(Button::Left), 4);
    keys(&mut m, ":foo<CR>");
    assert!(above(&m).contains("unknown command"));
    // Only a press acts: a wheel notch leaves the message.
    send(&mut m, Gesture::Wheel { up: false }, 4);
    assert!(above(&m).contains("unknown command"));
    // A press on a row takes down the message over the line.
    send(&mut m, Gesture::Down(Button::Left), 4);
    assert!(!above(&m).contains("unknown command"));
    send(&mut m, Gesture::Up, 4);
    keys(&mut m, "<Esc>");
    assert!(!m.pointer.pressed());
}

// A key, a paste or a press takes the message down wherever the person
// is, and the next start warning shows once the input is over; a drag, a
// release alone and the wheel leave it.
#[test]
fn a_key_a_paste_or_a_press_takes_the_message_in_every_place() {
    a_release_the_command_line_swallows_leaves_no_press();
    let places = [
        ("", "list"),
        ("?", "help"),
        ("?/", "help filter"),
        (":theme<CR>", "theme"),
        (":theme<CR>/", "theme filter"),
        ("gx", "file picker"),
        ("A", "field"),
        (":", "line"),
    ];
    for (open, place) in places {
        for name in ["key", "paste", "right", "left", "up", "drag", "wheel"] {
            one_input_in_a_place(open, place, name);
        }
    }
    what_is_no_press_shows_nothing();
    a_drag_takes_the_message_at_its_release();
    the_strip_keeps_a_waiting_message();
    a_link_says_its_own_word_at_the_release();
}

fn one_input_in_a_place(open: &str, place: &str, name: &str) {
    let (_dir, mut m) = twelve_warnings("Open file:a.md file:b.md\nB +p\n");
    keys(&mut m, open);
    let k = step(&m).unwrap_or_else(|| panic!("{place}: up"));
    if name == "key" {
        keys(&mut m, "<F12>");
    } else {
        m.update(input(name));
    }
    let took = matches!(name, "key" | "paste" | "right" | "left");
    // The list's press shows nothing until its release.
    let held = place == "list" && name == "left";
    let want = if held {
        None
    } else {
        Some(k + usize::from(took))
    };
    assert_eq!(step(&m), want, "{place} {name}");
    if held {
        m.update(input("up"));
        assert_eq!(step(&m), Some(k + 1), "{place} click");
    }
}

// With no message and no button held, what is no press shows nothing.
fn what_is_no_press_shows_nothing() {
    for name in ["up", "drag", "wheel"] {
        let (_dir, mut m) = twelve_warnings("A\nB\n");
        m.update(Msg::Expire(m.message.count()));
        assert_eq!(m.message.text(), None);
        m.update(input(name));
        assert_eq!(step(&m), None, "{name} after the message expired");
    }
    // With a warning up, a minute tick or a focus change leaves it.
    for name in ["minute", "blur", "focus"] {
        let msg = match name {
            "minute" => Msg::Minute,
            "blur" => Msg::Focus(false),
            _ => Msg::Focus(true),
        };
        let (_dir, mut m) = twelve_warnings("A\nB\n");
        let k = step(&m).unwrap();
        m.update(msg);
        assert_eq!(step(&m), Some(k), "{name} with a warning up");
    }
}

// A press and a drag over rows: one warning, at the release.
fn a_drag_takes_the_message_at_its_release() {
    use Gesture::{Down, Drag, Up};
    let (_dir, mut m) = twelve_warnings("A\nB\nC\n");
    let k = step(&m).unwrap();
    send(&mut m, Down(Button::Left), 1);
    for y in [2, 3] {
        send(&mut m, Drag(Button::Left), y);
        assert_eq!(step(&m), None, "held at {y}");
    }
    send(&mut m, Up, 3);
    assert_eq!(step(&m), Some(k + 1), "after the drag");
}

// A line's strip hides the message: a press leaves it waiting.
fn the_strip_keeps_a_waiting_message() {
    for name in ["right", "left"] {
        let (_dir, mut m) = twelve_warnings("A +p\nB +q\n");
        keys(&mut m, ":ls +<Tab>");
        // The strip is open and nothing is up: a press has none to show.
        m.update(input(name));
        assert_eq!(m.message.text(), None, "strip {name}: none shown");
        m.next_warning();
        let said = m.message.text().map(str::to_owned);
        assert!(said.is_some(), "strip {name}: a message waits");
        m.update(input(name));
        assert_eq!(m.message.text().map(str::to_owned), said, "strip {name}");
    }
}

// A click that acts on button down says its own word at the release, and
// the next key takes it down for the next warning.
fn a_link_says_its_own_word_at_the_release() {
    let config = Config {
        sidebar_min_width: 20,
        detail_min_width: 20,
        ..Config::default()
    };
    let (_dir, mut m) = twelve_in("(A) Call file:gone.md\n", config);
    m.update(Msg::Resize(60, 16));
    click(&mut m, 45, 2);
    assert!(m.message.text().unwrap().contains("does not exist"));
    keys(&mut m, "<F12>");
    assert!(m.message.text().unwrap().contains("(2 of 12)"));
    keys(&mut m, "<F12>");
    assert!(m.message.text().unwrap().contains("(3 of 12)"));
}

#[test]
fn a_click_on_a_name_steps_it_like_x() {
    let todo = "A +work @phone @email\nB +work @phone\nC +home @email\n\
        D +work.acme @phone @email\nE +home +work\n";
    let config = Config {
        show_sidebar: true,
        show_detail: false,
        ..alone()
    };
    let (_dir, mut m) = workdir_model(todo, config);
    m.update(Msg::Resize(100, 30));
    let chips = |m: &Model| -> Vec<String> {
        m.chips().into_iter().map(|c| c.text.to_owned()).collect()
    };
    click(&mut m, 3, 11);
    assert_eq!(chips(&m), ["@email"]);
    click(&mut m, 3, 12);
    assert_eq!(chips(&m), ["@email|@phone"]);
    click(&mut m, 3, 12);
    assert_eq!(chips(&m), ["@email", "@phone"]);
    click(&mut m, 3, 12);
    click(&mut m, 3, 12);
    assert_eq!(chips(&m), ["@email"]);
}

// A gesture on the list acts on the list as drawn, and the timer refilters.
#[test]
fn a_gesture_leaves_the_rows_for_the_refilter_timer() {
    let config = Config {
        show_sidebar: true,
        show_detail: false,
        ..alone()
    };
    let gestures = [
        Gesture::Down(Button::Left),
        Gesture::Drag(Button::Left),
        Gesture::Wheel { up: false },
    ];
    for gesture in gestures {
        let (_dir, mut m) =
            workdir_model("A @a\nB @b\nC @a\n", config.clone());
        m.update(Msg::Resize(100, 30));
        keys(&mut m, "<C-w>4x");
        assert_eq!((m.rows.len(), m.refilter.owed), (3, true));
        let at = Position::new(40, 2);
        m.update(Msg::Mouse(Mouse {
            gesture,
            at,
            shift: false,
        }));
        assert_eq!((m.rows.len(), m.refilter.owed), (3, true), "{gesture:?}");
    }
    // A press from before the timer is still a click on its row.
    let (_dir, mut m) = workdir_model("A @a\nB @b\nC @a\n", config.clone());
    m.update(Msg::Resize(100, 30));
    keys(&mut m, "<C-w>4x<C-w>1");
    send(&mut m, Gesture::Down(Button::Left), 2);
    m.flush_refilter();
    send(&mut m, Gesture::Up, 2);
    assert_eq!(cursor_text(&m), "C @a");
    // A click on an entry leaves a sticky row as drawn too.
    let (_dir, mut m) = workdir_model("A @a\nB @b\nC @a\n", config);
    m.update(Msg::Resize(100, 30));
    keys(&mut m, "<C-w>4x<C-w>1");
    m.flush_refilter();
    keys(&mut m, "a<C-w><CR>");
    assert_eq!(m.rows.iter().filter(|r| r.sticky).count(), 1);
    let entry =
        (0..30).find(|&y| m.hit(Position::new(3, y)).kind == Kind::Entry);
    click(&mut m, 3, entry.unwrap_or_default());
    assert_eq!((m.rows.len(), m.refilter.owed), (2, true));
    // Keys under way on an archived row stay on it across the timer.
    let archiving = Config {
        auto_archive: true,
        ..m.deps.config.clone()
    };
    let (dir, mut m) = workdir_model("A @a\nC @a\nD @b\n", archiving);
    m.update(Msg::Resize(100, 30));
    keys(&mut m, "<C-w>4x<C-w>1");
    m.flush_refilter();
    keys(&mut m, "jx");
    click(&mut m, 3, entry.unwrap_or_default());
    keys(&mut m, "d");
    m.flush_refilter();
    keys(&mut m, "d");
    assert_eq!(todo_of(dir.path()), "A @a\n\nD @b\n");
}

/// The cursor line after the button went down at row `y`, the file was
/// read again as `after` and the button came up there.
fn clicked_across_a_reload(
    before: &str,
    typed: &str,
    y: u16,
    after: &str,
) -> String {
    let (dir, mut m) = workdir_model(before, alone());
    m.update(Msg::Resize(100, 12));
    keys(&mut m, typed);
    send(&mut m, Gesture::Down(Button::Left), y);
    fs::write(dir.path().join("todo.txt"), after).unwrap();
    reload(&mut m);
    send(&mut m, Gesture::Up, y);
    cursor_text(&m)
}

// A release clicks only when the line under the pointer is the line
// that was pressed.
#[test]
fn a_reload_between_press_and_release_clicks_what_is_still_pressed() {
    const SHORT: &str = "A\nB\nC\nD\nE\n";
    let long = long_list(40);
    let shifted = format!("Task 000\n{long}");
    let rows = [
        ("added above", SHORT, "gg", 3, "A\nNEW\nB\nC\nD\nE\n", "A"),
        ("removed above", SHORT, "gg", 3, "A\nC\nD\nE\n", "A"),
        ("pressed line removed", SHORT, "gg", 3, "A\nB\nD\nE\n", "A"),
        ("added below", SHORT, "gg", 3, "A\nB\nC\nD\nE\nF\n", "C"),
        ("both changed", SHORT, "gg", 3, "A\nB0\nC2\nD\nE\n", "C2"),
        // The view follows the cursor, so the pressed line stays put.
        ("scrolled with it", &long, "20j", 5, &shifted, "Task 017"),
    ];
    for (name, before, typed, y, after, want) in rows {
        let got = clicked_across_a_reload(before, typed, y, after);
        assert_eq!(got, want, "{name}");
    }
}

// A name of a panel is no place of the files: a reload drops the press.
#[test]
fn a_reload_drops_a_press_on_a_name() {
    let config = Config {
        show_sidebar: true,
        show_detail: false,
        ..alone()
    };
    let (dir, mut m) = workdir_model("A @phone\nB @email\n", config);
    m.update(Msg::Resize(100, 30));
    let at = Position::new(3, 9);
    let shift = false;
    m.update(Msg::Mouse(Mouse {
        gesture: Gesture::Down(Button::Left),
        at,
        shift,
    }));
    fs::write(dir.path().join("todo.txt"), "A @phone\nB @email\nC @aaa\n")
        .unwrap();
    reload(&mut m);
    m.update(Msg::Mouse(Mouse {
        gesture: Gesture::Up,
        at,
        shift,
    }));
    let chips: Vec<String> =
        m.chips().into_iter().map(|c| c.text.to_owned()).collect();
    assert_eq!(chips, Vec::<String>::new());
}

/// A wrapping list, 40 by 12: a task of three rows, then B and C.
fn wrapped_list(dir: &Path, hidden: Vec<Hidden>) -> Model {
    let config = Config {
        hidden_tasks: hidden,
        ..alone()
    };
    let mut model = started(deps(dir, config));
    model.update(Msg::Resize(40, 12));
    model
}

const LONG_FIRST: &str =
    "aaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbb ccc\nB\nC\n";

#[test]
fn a_double_click_on_a_later_row_opens_the_task() {
    let dir = workdir(LONG_FIRST);
    let clock = Rc::new(Cell::new(instant(NOW)));
    let mut d = deps(dir.path(), alone());
    let read = Rc::clone(&clock);
    d.now = Box::new(move || read.get());
    let mut model = started(d);
    model.update(Msg::Resize(40, 12));
    click(&mut model, 5, 1);
    after(&clock, 10);
    click(&mut model, 5, 2);
    assert_eq!((model.mode(), model.cursor), (Mode::Insert, 0));
}

#[test]
fn a_drag_past_the_edge_of_a_wrapping_list_scrolls_by_tasks() {
    let dir = workdir(format!("{}{}", LONG_FIRST, "D\n".repeat(20)));
    let mut model = wrapped_list(dir.path(), Vec::new());
    let (down, drag) =
        (Gesture::Down(Button::Left), Gesture::Drag(Button::Left));
    send(&mut model, down, 1);
    send(&mut model, drag, 11);
    assert_eq!((model.mode(), model.top), (Mode::Visual, 1));
    assert_eq!(model.cursor, 9);
    send(&mut model, drag, 0);
    assert_eq!(model.top, 0);
}

#[test]
fn a_row_held_in_view_stays_wrapped() {
    let dir = workdir(LONG_FIRST);
    let mut model = wrapped_list(dir.path(), vec![Hidden::Done]);
    keys(&mut model, "x");
    assert_eq!(model.rows.iter().filter(|r| r.sticky).count(), 1);
    let lines = crate::test_util::screen(&model, 40, 12);
    assert!(lines[1].contains("aaaa"), "{lines:?}");
    assert!(lines[3].contains("ccc"), "{lines:?}");
    assert!(lines[4].contains('B'), "{lines:?}");
}

// A gesture that takes the cursor to another row drops the keys typed before
// it.
#[test]
fn a_gesture_moving_the_cursor_forgets_the_keys_typed_before_it() {
    // A press on row `from` (a shift-press with `shift`), a drag to row `to`
    // when another, and the release.
    let gesture = |m: &mut Model, (from, to, shift): (u16, u16, bool)| {
        let (down, drag) =
            (Gesture::Down(Button::Left), Gesture::Drag(Button::Left));
        let drags = (to != from).then_some((drag, to));
        let gestures = [Some((down, from)), drags, Some((Gesture::Up, to))];
        for (gesture, y) in gestures.into_iter().flatten() {
            let at = Position::new(20, y);
            m.update(Msg::Mouse(Mouse { gesture, at, shift }));
        }
    };
    let cases = [
        ("vg", "p", (1, 2, false)),
        ("d", "d", (2, 2, false)),
        ("vg", "p", (2, 2, true)),
    ];
    for (before, after, press) in cases {
        let (dir, mut m) = workdir_model("A\nB\nC\n", alone());
        m.update(Msg::Resize(100, 12));
        keys(&mut m, before);
        gesture(&mut m, press);
        keys(&mut m, after);
        assert_eq!(todo_of(dir.path()), "A\nB\nC\n", "{before} {press:?}");
    }
    // So does one on keys a reading took the line from: no refusal is owed.
    // A selection a reading ended is owed one until a new selection starts.
    let (k, gone) = ("A +k\nB\nC\n", "C\nD\n");
    let ab = "x 2026-09-29 A +k\nx 2026-09-29 B\nC\n";
    let cases = [
        ("d", k, (3, 3, false), "A +k\nB\nx 2026-09-29 C\n"),
        ("d", k, (1, 2, false), ab),
        ("d", k, (2, 2, true), ab),
        ("vj", gone, (1, 1, false), gone),
        (
            "vj",
            gone,
            (1, 2, false),
            "x 2026-09-29 C\nx 2026-09-29 D\n",
        ),
    ];
    for (typed, reading, press, written) in cases {
        let (dir, mut m) = workdir_model("A\nB\nC\n", alone());
        m.update(Msg::Resize(100, 12));
        keys(&mut m, typed);
        fs::write(dir.path().join("todo.txt"), reading)
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut m);
        gesture(&mut m, press);
        keys(&mut m, "x");
        assert_eq!(todo_of(dir.path()), written, "{typed} {press:?}");
    }
}

#[test]
fn the_borders_of_a_field_taller_than_the_list_hold_no_place_of_it() {
    let (_dir, mut model) = workdir_model("a\nb\nc\n", alone());
    model.update(Msg::Resize(20, 8));
    keys(&mut model, "o");
    keys(&mut model, &"abcd ".repeat(16));
    keys(&mut model, "<Up><Up><Up><Up><Up>");
    assert_eq!(model.edit.as_ref().map(|d| d.window), Some(2));
    let kinds: Vec<bool> = (0..8)
        .map(|y| {
            matches!(model.hit(Position::new(10, y)).kind, Kind::Field(_))
        })
        .collect();
    let (none, field) = (false, true);
    assert_eq!(kinds, [none, field, field, field, field, field, none, none]);
}

#[test]
fn the_window_of_a_tall_field_moves_the_least_that_shows_the_cursor() {
    let (_dir, mut model) = workdir_model("a\nb\nc\n", alone());
    model.update(Msg::Resize(20, 8));
    keys(&mut model, "o");
    keys(&mut model, &"abcd ".repeat(16));
    let window = |model: &Model| model.edit.as_ref().map(|d| d.window);
    // Eight rows of the field, five of the list.
    let mut seen = vec![window(&model)];
    for _ in 0..8 {
        keys(&mut model, "<Up>");
        seen.push(window(&model));
    }
    for _ in 0..8 {
        keys(&mut model, "<Down>");
        seen.push(window(&model));
    }
    let want = [3, 3, 3, 3, 3, 2, 1, 0, 0, 0, 0, 0, 0, 1, 2, 3, 3];
    assert_eq!(seen, want.map(Some));
}

#[test]
fn the_window_of_a_field_that_shrinks_stays_within_its_rows() {
    let (_dir, mut model) = workdir_model("a\nb\nc\n", alone());
    model.update(Msg::Resize(20, 8));
    keys(&mut model, "o");
    keys(&mut model, &"abcd ".repeat(16));
    keys(&mut model, "<Up><Up><Up><Up><Up>");
    keys(&mut model, &"<Del>".repeat(20));
    let window = model.edit.as_ref().map(|d| d.window);
    assert_eq!(window, Some(1));
}

/// What `hit` finds at each cell, one letter for each: `R` a row, `K` a
/// link, `E` an entry, `F` a fold mark, `T` a switch, `C` a chip, `D` the
/// doing part, `I` a place in the field, `P` a popup; none is `l` in the
/// list, `s` in the sidebar, `d` in the detail panel, a blank elsewhere.
fn hit_map(model: &Model) -> Vec<String> {
    let letter = |t: Target| match (t.kind, t.pane) {
        (Kind::Row, _) => 'R',
        (Kind::Link, _) => 'K',
        (Kind::Entry, _) => 'E',
        (Kind::Fold, _) => 'F',
        (Kind::Toggle, _) => 'T',
        (Kind::Chip, _) => 'C',
        (Kind::Doing, _) => 'D',
        (Kind::Field(_), _) => 'I',
        (Kind::Popup, _) => 'P',
        (Kind::None, Pane::None) => ' ',
        (Kind::None, Pane::List) => 'l',
        (Kind::None, Pane::Sidebar) => 's',
        (Kind::None, Pane::Detail) => 'd',
        (Kind::None, Pane::Popup) => 'p',
    };
    (0..model.height)
        .map(|y| {
            (0..model.width)
                .map(|x| letter(model.hit(Position::new(x, y))))
                .collect()
        })
        .collect()
}

/// A model of 60 by `h` cells with the sidebar, the list and the detail
/// panel: nested projects, a task with links, and tasks to fill the list.
fn full_screen(h: u16) -> (TempDir, Model) {
    screen_of(b"(A) Call +work/api/v1 https://x.org/a file:notes.md\n", h)
}

fn screen_of(first: &[u8], h: u16) -> (TempDir, Model) {
    let config = Config {
        sidebar_min_width: 20,
        detail_min_width: 20,
        ..Config::default()
    };
    let todo =
        [first, b"Buy milk +work/ui\n", long_list(20).as_bytes()].concat();
    let dir = workdir(&todo);
    fs::write(dir.path().join("notes.md"), "x").unwrap();
    let mut model = started(deps(dir.path(), config));
    model.update(Msg::Resize(60, h));
    (dir, model)
}

#[test]
fn every_cell_of_the_screen_hits_what_it_shows() {
    const FULL: [&str; 16] = [
        "sssssssssssssssllllllllllllllllllllllllldddddddddddddddddddd",
        "sEFEEEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sEEEFEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sEEEEEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRlddKKKKKKKKKKKKKKKddd",
        "sEEEEEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRlddKKKKKKKKKKKKKddddd",
        "ssssssssssssssslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "ssssssssssssssslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "ssssssssssssssslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sTTTTTTTTTTTTTslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sTTTTTTTTTTTTTslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sTTTTTTTTTTTTTslRRRRRRRRRRRRRRRRRRRRRRRlddKKKKKKKKKKKKKKKKdd",
        "sTTTTTTTTTTTTTslRRRRRRRRRRRRRRRRRRRRRRRlddKKKKKKKKKKKKKKKKdd",
        "ssssssssssssssslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sEEEEEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sssssssssssssssllllllllllllllllllllllllldddddddddddddddddddd",
        "                                                            ",
    ];
    // The last panel shows three of its four switches: its bottom border
    // is no switch.
    const SHORT: [&str; 12] = [
        "sssssssssssssssllllllllllllllllllllllllldddddddddddddddddddd",
        "sEFEEEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sEEEFEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sEEEEEEEEEEEEEslRRRRRRRRRRRRRRRRRRRRRRRlddKKKKKKKKKKKKKKKddd",
        "ssssssssssssssslRRRRRRRRRRRRRRRRRRRRRRRlddKKKKKKKKKKKKKddddd",
        "ssssssssssssssslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "ssssssssssssssslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sTTTTTTTTTTTTTslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sTTTTTTTTTTTTTslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sTTTTTTTTTTTTTslRRRRRRRRRRRRRRRRRRRRRRRldddddddddddddddddddd",
        "sssssssssssssssllllllllllllllllllllllllldddddddddddddddddddd",
        "                                                            ",
    ];
    for (h, want) in [(16, &FULL[..]), (12, &SHORT[..])] {
        let (_dir, model) = full_screen(h);
        assert_eq!(hit_map(&model), want, "{h} rows");
    }
}

fn target(kind: Kind, pane: Pane, panel: usize, at: usize) -> Target {
    Target {
        kind,
        pane,
        panel,
        at,
        ..Target::default()
    }
}

#[test]
fn a_cell_hits_the_row_or_entry_it_shows() {
    let (_dir, model) = full_screen(22);
    let at = |x, y| model.hit(Position::new(x, y));
    let row = target(Kind::Row, Pane::List, 0, 0);
    assert_eq!(at(20, 1), row);
    assert_eq!(at(20, 3), row);
    assert_eq!(at(20, 4), Target { at: 1, ..row });
    assert_eq!(at(20, 13), Target { at: 9, ..row });
    let side = |kind, panel, at| target(kind, Pane::Sidebar, panel, at);
    assert_eq!(at(4, 2), side(Kind::Fold, 0, 1));
    assert_eq!(at(5, 3), side(Kind::Entry, 0, 2));
    assert_eq!(at(5, 8), side(Kind::Toggle, 2, 0));
    assert_eq!(at(5, 12), side(Kind::None, 2, 4));
    assert_eq!(at(5, 15), side(Kind::Entry, 2, 7));
}

#[test]
fn a_cell_hits_the_link_it_shows() {
    let (_dir, model) = full_screen(16);
    let at = |x, y| model.hit(Position::new(x, y));
    let link = |link| Target {
        link,
        ..target(Kind::Link, Pane::Detail, 0, 0)
    };
    assert_eq!(at(45, 3), link(0));
    assert_eq!(at(45, 4), link(1));
    assert_eq!(at(45, 10), link(0));
    assert_eq!(at(45, 11), link(1));
    // Links drawn alike are told apart; the blank and the word after a
    // link are not part of it; a link split over lines is not hit.
    let words = b"http://a b http://c/\xff http://c/\xfe z http://";
    let todo = [words.as_slice(), "z".repeat(60).as_bytes(), b"\n"].concat();
    let (_dir, model) = screen_of(&todo, 16);
    let map = hit_map(&model);
    let rows: Vec<&str> = map[1..6].iter().map(|r| &r[40..]).collect();
    let blank = "dddddddddddddddddddd";
    let (a, b) = ("ddKKKKKKKKdddddddddd", "ddKKKKKKKKKKdddddddd");
    assert_eq!(rows, [a, b, b, blank, blank]);
    for (y, n) in [(1, 0), (2, 1), (3, 2)] {
        assert_eq!(model.hit(Position::new(45, y)), link(n), "{y}");
    }
}

#[test]
fn a_cell_of_the_top_row_hits_the_chip_it_shows() {
    let (_dir, mut model) = full_screen(16);
    model.search = Filter::parse("Call").unwrap();
    model.rebuild();
    let chip = target(Kind::Chip, Pane::List, 0, 0);
    assert_eq!(model.hit(Position::new(22, 0)), chip);
    let border =
        "ssssssssssssssslllllCCCClllllllllllllllldddddddddddddddddddd";
    assert_eq!(hit_map(&model)[0], border);
}

#[test]
fn each_chip_of_the_top_row_is_hit_by_its_place_in_the_line() {
    let (_dir, mut model) = full_screen(16);
    keys(&mut model, "<C-w>3x");
    model.search =
        Filter::parse(&format!("{} Call", model.search.text())).unwrap();
    model.rebuild();
    let border =
        "ssssssssssssssslllllCCCCCllCCCCllllllllldddddddddddddddddddd";
    assert_eq!(hit_map(&model)[0], border);
    let chip = |at| target(Kind::Chip, Pane::List, 0, at);
    for (x, at) in [(20, 0), (24, 0), (27, 1), (30, 1)] {
        assert_eq!(model.hit(Position::new(x, 0)), chip(at), "{x}");
    }
}

#[test]
fn a_click_on_a_chip_of_the_search_drops_only_its_term() {
    let (_dir, mut model) = full_screen(16);
    model.search = Filter::parse("Call -milk").unwrap();
    model.rebuild();
    click(&mut model, 28, 0);
    assert_eq!(model.search.text(), "Call");
    click(&mut model, 21, 0);
    assert_eq!(model.search.text(), "");
}

#[test]
fn the_screen_has_a_least_size_below_which_nothing_is_hit() {
    let at = Position::new(1, 1);
    let row = Target {
        kind: Kind::Row,
        pane: Pane::List,
        ..Target::default()
    };
    for ((w, h), want) in [
        ((20, 5), row),
        ((19, 5), Target::default()),
        ((20, 4), Target::default()),
        ((19, 4), Target::default()),
    ] {
        let (_dir, mut model) = workdir_model(SAMPLE, alone());
        model.update(Msg::Resize(w, h));
        assert_eq!(model.hit(at), want, "{w} by {h}");
    }
}

#[test]
fn the_field_and_its_popup_are_hit_where_they_are_drawn() {
    const MAP: [&str; 12] = [
        "ssssssssssssssslllllllllllllllllllllllll",
        "sEFEEEEEEEEEEEslllllllllllllllllllllllll",
        "sEEEEEEEEEEEEEslllllllllllllllllllllllll",
        "sEEEEEEEEEEEEEslllllIIIIIIIIIIIIIIIIIIIl",
        "ssssssssssssssslllllllPPPPPPPPPlllllllll",
        "ssssssssssssssslllllllPPPPPPPPPlllllllll",
        "ssssssssssssssslllllllllllllllllllllllll",
        "sTTTTTTTTTTTTTslllllllllllllllllllllllll",
        "sTTTTTTTTTTTTTslllllllllllllllllllllllll",
        "sTTTTTTTTTTTTTslllllllllllllllllllllllll",
        "ssssssssssssssslllllllllllllllllllllllll",
        "                                        ",
    ];
    let config = Config {
        sidebar_min_width: 20,
        show_detail: false,
        ..Config::default()
    };
    let todo = "a +work/api\nb +work/ui\nc\nd\n";
    let (_dir, mut model) = workdir_model(todo, config);
    model.update(Msg::Resize(40, 12));
    keys(&mut model, "jo");
    keys(&mut model, "x +w");
    assert_eq!(hit_map(&model), MAP);
    let popup = Target {
        kind: Kind::Popup,
        pane: Pane::Popup,
        ..Target::default()
    };
    assert_eq!(model.hit(Position::new(22, 4)), popup);
}

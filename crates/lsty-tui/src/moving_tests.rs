use std::{
    fs, io, mem,
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, SystemTime},
};

use lsty_core::{
    clip::Pasteboard,
    config::{Config, Filter, Hidden},
    errs::{self, Source},
    fsio::Hooks,
    list::SortField,
    ops::{Env, IdSource, LIST_CHANGED, archive},
    theme::Slot,
};
use tempfile::TempDir;

use crate::{
    Deps,
    messages::Tone,
    model::Model,
    msg::{Cmd, Msg},
    test_util::{
        Board, alone, click, deps, expiry, files, held_lock, keys, load_of,
        model_with, press, reload, screen, started, step_of, todo_of, workdir,
        workdir_model,
    },
};

mod stopped_undos;

/// What a list shows once its done tasks are hidden too.
const DONE_TOO: [Hidden; 3] = [Hidden::Later, Hidden::Archive, Hidden::Done];

fn config(hidden: &[Hidden]) -> Config {
    Config {
        hidden_tasks: hidden.to_vec(),
        ..alone()
    }
}

/// A model of the folder that shows the list alone.
fn model_of(dir: &Path) -> Model {
    model_with(dir, alone())
}

/// A model of the folder that hides what `hidden` names.
fn hiding(dir: &Path, hidden: &[Hidden]) -> Model {
    model_with(dir, config(hidden))
}

/// The text of each row of the list, with `*` after a sticky one.
fn rows_of(model: &Model) -> Vec<String> {
    model
        .rows
        .iter()
        .filter_map(|row| {
            let task = model.snap.task(row.id)?;
            let raw = model.snap.line(task).raw();
            let text = String::from_utf8_lossy(raw).into_owned();
            Some(if row.sticky { format!("{text}*") } else { text })
        })
        .collect()
}

fn modified(dir: &Path) -> Option<SystemTime> {
    fs::metadata(dir.join("todo.txt")).ok()?.modified().ok()
}

/// The list, the keys, the file after them and the row of the cursor.
type Move = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    usize,
);

const MOVES: [Move; 8] = [
    ("down", "A\nB\nC\n", "J", "B\nA\nC\n", 1),
    ("up", "A\nB\nC\n", "jjK", "A\nC\nB\n", 1),
    // One write for a count
    ("count", "A\nB\nC\nD\n", "2J", "B\nC\nA\nD\n", 2),
    // As far as it goes
    ("past the end", "A\nB\nC\n", "9J", "B\nC\nA\n", 2),
    ("past the top", "A\nB\nC\n", "jj9K", "C\nA\nB\n", 0),
    // The ends
    ("last row", "A\nB\nC\n", "jjJ", "A\nB\nC\n", 2),
    ("first row", "A\nB\nC\n", "K", "A\nB\nC\n", 0),
    // A blank line stays
    ("blank line", "A\n\nB\n", "J", "\nB\nA\n", 1),
];

#[test]
fn j_and_k_move_the_task_and_the_cursor_follows() {
    for (name, todo, keys, want, cursor) in MOVES {
        let dir = workdir(todo);
        let mut model = model_of(dir.path());
        press(&mut model, keys);
        assert_eq!(todo_of(dir.path()), want, "{name}");
        assert_eq!(model.cursor, cursor, "{name}");
    }
}

// One write is one undo step.
#[test]
fn a_count_move_is_one_write() {
    let dir = workdir("A\nB\nC\nD\n");
    let mut model = model_of(dir.path());
    press(&mut model, "2J");
    assert_eq!(model.hist.undo.len(), 1);
}

// Nothing happens, nothing is written.
#[test]
fn a_move_that_cannot_go_writes_nothing() {
    let dir = workdir("A\nB\n");
    let mut model = model_of(dir.path());
    let before = modified(dir.path());
    keys(&mut model, "KjJ");
    assert_eq!(modified(dir.path()), before);
    assert_eq!(model.hist.undo.len(), 0);
    assert!(model.message.text().is_none());
    // Past an identical line it is lit, and the core says why, as an alert
    // that leaves what `.` repeats alone.
    let dir = workdir("A\nA\nB\n");
    let mut model = model_of(dir.path());
    let before = modified(dir.path());
    keys(&mut model, "J");
    assert_eq!(modified(dir.path()), before);
    assert_eq!(model.message.text(), Some("1 is already there"));
    assert_eq!(model.message.tone, Tone::Alert);
    assert!(model.again.is_none());
}

#[test]
fn moving_in_a_list_without_a_file_creates_none() {
    let dir = workdir("");
    let mut model = model_of(dir.path());
    keys(&mut model, "JK");
    assert!(!dir.path().join("todo.txt").exists());
}

// Tasks that are not shown keep their place.
#[test]
fn hidden_tasks_are_not_passed() {
    let dir = workdir("A +x\nH1\nH2\nB +x\nC +x\n");
    let config = Config {
        start_filter: Some("X".to_owned()),
        filters: vec![Filter {
            name: "X".to_owned(),
            query: "+x".to_owned(),
        }],
        ..alone()
    };
    let mut model = model_with(dir.path(), config);
    press(&mut model, "J");
    assert_eq!(todo_of(dir.path()), "H1\nH2\nB +x\nA +x\nC +x\n");
}

// A move of a claimed task says only that it moved.
#[test]
fn moving_a_claimed_task_says_only_the_move() {
    let todo = "A started:2026-09-29T0800Z owner:agent1\nB\n";
    let dir = workdir(todo);
    let mut model = model_of(dir.path());
    press(&mut model, "J");
    assert_eq!(
        todo_of(dir.path()),
        "B\nA started:2026-09-29T0800Z owner:agent1\n"
    );
    assert_eq!(model.message.text(), Some("1 moved to 2"));
}

// Archive rows are not passed and cannot be moved.
#[test]
fn archive_rows_are_not_moved_or_passed() {
    let dir = workdir("A\nB\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut model = hiding(dir.path(), &[]);
    press(&mut model, "jJ");
    assert_eq!(todo_of(dir.path()), "A\nB\n");
    assert!(model.message.text().is_none());
    press(&mut model, "j");
    assert_eq!(model.rows[model.cursor].source, Source::Done);
    press(&mut model, "J");
    assert_eq!(model.message.text(), Some("Old is archived — x reopens it"));
    assert_eq!(model.message.tone, Tone::Alert);
    // Nor passed from a selection by `:`, whose hint would reopen that.
    keys(&mut model, "ggVj:reorder --after done:1<CR>");
    assert_eq!(model.message.text(), Some("3 is archived"));
}

// A sorted view does not move, and does not write; the step it names, typed
// as printed, gives the manual order from every sort.
#[test]
fn a_sorted_view_refuses_to_move() {
    let dir = workdir("A\n(A) B\n");
    let before = modified(dir.path());
    let from = [
        ("", ""),
        ("V", "<Esc>, then "),
        ("zi<C-w>2", ""),
        ("V<Esc>zi<C-w>2gv", "<Esc><Esc>, then "),
    ];
    let sorts = SortField::NAMES.iter().filter(|name| {
        SortField::parse(name).is_some_and(|f| f != SortField::File)
    });
    for (sort, (first, ends)) in sorts.flat_map(|s| from.map(|f| (s, f))) {
        let mut model = model_of(dir.path());
        keys(&mut model, &format!(":sort {sort}<CR>{first}"));
        let name = model.sort.name();
        let said =
            format!("sorted by {name} — {ends}:sort manual for manual order");
        for key in ["J", "K"] {
            press(&mut model, key);
            assert_eq!(model.message.text(), Some(&*said), "{first}{key}");
        }
        keys(&mut model, &step_of(&said, "for manual order"));
        assert_eq!(model.sort, SortField::File, "{sort} {first}");
    }
    assert_eq!(todo_of(dir.path()), "A\n(A) B\n");
    assert_eq!(modified(dir.path()), before);
}

const CYCLE: [(SortField, &str); 5] = [
    (SortField::Priority, "priority"),
    (SortField::Due, "due"),
    (SortField::Created, "created"),
    (SortField::Done, "done, newest first"),
    (SortField::File, "manual"),
];

// The order of the cycle, and the file is never written.
#[test]
fn s_cycles_the_orders_without_writing() {
    let dir = workdir("A\n(A) B\n");
    let mut model = model_of(dir.path());
    let before = modified(dir.path());
    assert_eq!(model.sort.name(), "manual");
    for (field, name) in CYCLE {
        press(&mut model, "s");
        assert_eq!(model.sort, field);
        assert_eq!(model.sort.name(), name);
    }
    assert_eq!(modified(dir.path()), before);
    let due = Config {
        sort: SortField::Due,
        ..alone()
    };
    let mut model = model_with(dir.path(), due);
    assert_eq!(model.sort, SortField::Due);
    press(&mut model, "s");
    assert_eq!(model.sort, SortField::Created);
}

// The cursor stays on its task.
#[test]
fn the_cursor_stays_on_its_task_when_the_sort_changes() {
    let dir = workdir("A\nB\n(A) C\n");
    let mut model = model_of(dir.path());
    press(&mut model, "jj");
    assert_eq!(rows_of(&model)[model.cursor], "(A) C");
    press(&mut model, "s");
    assert_eq!(rows_of(&model), ["(A) C", "A", "B"]);
    assert_eq!(rows_of(&model)[model.cursor], "(A) C");
}

// Archive rows come after the todo rows in every sort but
// done, where a done task of the archive is placed by its date.
#[test]
fn archive_rows_stay_last_in_every_sort_but_done() {
    let dir = workdir("B\n(A) A\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 (A) Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut model = hiding(dir.path(), &[]);
    for _ in CYCLE {
        press(&mut model, "s");
        let row = if model.sort == SortField::Done {
            model.rows.first()
        } else {
            model.rows.last()
        };
        let source = row.map(|r| r.source);
        assert_eq!(source, Some(Source::Done), "{}", model.sort.name());
    }
}

/// `typed` after completing the last of three tasks with done tasks hidden:
/// the rows, the file, and the cursor on the row that is held, if the last
/// is.
fn check_after_completing_the_last(typed: &str, rows: &str, file: &str) {
    let (dir, mut model) = workdir_model("A\nB\nC\n", config(&DONE_TOO));
    press(&mut model, "Gx");
    keys(&mut model, typed);
    assert_eq!(rows_of(&model).join("|"), rows, "{typed}");
    assert_eq!(todo_of(dir.path()), file, "{typed}");
    let held = rows.ends_with('*');
    assert_eq!(model.rows[model.cursor].sticky, held, "{typed}");
    // A field on the row draws it as the field, never `filtered`.
    if model
        .edit
        .as_ref()
        .is_some_and(crate::insert::Draft::replacing)
    {
        let screen = screen(&model, 100, 10).join("\n");
        assert!(!screen.contains("filtered"), "{typed}: {screen}");
    }
}

// Sticky until the next key, or the end of what it starts.
#[test]
fn a_completed_task_stays_until_what_the_next_key_starts_is_over() {
    const HELD: &str = "A|B|x 2026-09-29 C*";
    const GONE: &str = "A|B";
    const OPEN: &str = "A|B|C";
    const CZ: &str = "A|B|x 2026-09-29 Cz*";
    const FILE: &str = "A\nB\nx 2026-09-29 C\n";
    let dir = workdir("A\nB\nC\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "x");
    assert_eq!(rows_of(&model), ["x 2026-09-29 A*", "B", "C"]);
    let said = model.message.text().unwrap_or_default().to_owned();
    assert!(said.ends_with("; hides at the next key or in 2 seconds"));
    press(&mut model, "j");
    assert_eq!(rows_of(&model), ["B", "C"]);
    assert!(model.sticky.is_empty());
    // What starts from the row under the cursor finds it there, and it goes
    // when that is over.
    let both = "A\nx 2026-09-29 B\nx 2026-09-29 C\n";
    let cases = [
        ("v", HELD, FILE),
        ("vkggG", HELD, FILE),
        ("vk<Esc>", GONE, FILE),
        ("Vx", OPEN, "A\nB\nC\n"),
        ("vkx", "A|x 2026-09-29 B*|x 2026-09-29 C*", both),
        ("2", HELD, FILE),
        ("2<Esc>", GONE, FILE),
        ("2x", OPEN, "A\nB\nC\n"),
        ("d", HELD, FILE),
        ("dk", GONE, FILE),
        ("dd", GONE, "A\nB\n\n"),
        ("a", HELD, FILE),
        ("a<Esc>", GONE, FILE),
        ("gd", HELD, FILE),
        ("gd<Esc>", GONE, FILE),
        ("go", GONE, FILE),
        ("go<Esc>", GONE, FILE),
        ("az<C-g>", GONE, FILE),
        ("az<C-g>u", HELD, FILE),
        ("az<C-g>u<CR>", CZ, "A\nB\nx 2026-09-29 Cz\n"),
        ("goN<C-g>u", GONE, FILE),
        ("O", GONE, FILE),
        ("n", GONE, FILE),
        ("kO", GONE, FILE),
        ("ac", HELD, FILE),
        ("u", "A|B|C", "A\nB\nC\n"),
        ("<C-r>", GONE, FILE),
        (".", "A|B|C", "A\nB\nC\n"),
    ];
    for (typed, rows, file) in cases {
        check_after_completing_the_last(typed, rows, file);
    }
    let dir = workdir("A\nB\nC\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "Gxvk");
    fs::write(dir.path().join("todo.txt"), format!("{FILE}N\n")).unwrap();
    reload(&mut model);
    assert_eq!(rows_of(&model)[..3].join("|"), HELD);
    assert_eq!(model.selected_rows(), Some((1, 2)));
}

/// A list, whether done tasks are hidden, the keys that leave rows in sight,
/// the file an outside write changes and its new text, the keys that follow:
/// the rows then (`*` for a kept one, the done mark left out) and the row of
/// the cursor.
type Refused = (
    &'static str,
    bool,
    &'static str,
    (&'static str, &'static str),
    &'static str,
    &'static str,
    usize,
);

const ARCHIVED: &str = "x 2026-09-28 A\nB\n\nx 2026-09-28 C\nD\n";
const A_ONLY: &str = "x 2026-09-28 A\nB\n\nC\nD\n";
const SELECTED: &str = "A\nx 2026-09-29 B +t\nx 2026-09-29 C\n";
const A_CHANGED: &str = "Old\nx 2026-09-28 A changed\nx 2026-09-28 C\n";

const REFUSED: [Refused; 14] = [
    // An undo the archive refuses: both rows stay, the cursor on its task.
    (
        ARCHIVED,
        false,
        ":archive<CR>",
        ("done.txt", A_CHANGED),
        "u",
        "A changed*|B|C*|D",
        0,
    ),
    // A task gone from the archive sends the cursor to the row below it.
    (
        ARCHIVED,
        false,
        ":archive<CR>",
        ("done.txt", "Old\nx 2026-09-28 C\n"),
        "u",
        "B|C*|D",
        0,
    ),
    (
        ARCHIVED,
        false,
        ":archive<CR>",
        ("done.txt", "Old\nx 2026-09-28 A\nx 2026-09-28 C changed\n"),
        "u",
        "A*|B|C changed*|D",
        0,
    ),
    (
        A_ONLY,
        false,
        ":archive<CR>",
        ("done.txt", "Old\nx 2026-09-28 A changed\n"),
        "u",
        "A changed*|B|C|D",
        0,
    ),
    // The next key lets the rows go and the cursor steps from the row it was
    // on over those left: `j` lands on B, `k` on the top row stays.
    (
        ARCHIVED,
        false,
        ":archive<CR>",
        ("done.txt", A_CHANGED),
        "uj",
        "B|D",
        0,
    ),
    (
        ARCHIVED,
        false,
        ":archive<CR>",
        ("done.txt", A_CHANGED),
        "uk",
        "B|D",
        0,
    ),
    // Two done tasks kept by a selection, the first changed outside; the
    // first row selected is the cursor's.
    (
        "A\nB\nC\n",
        true,
        "jVjx",
        ("todo.txt", SELECTED),
        "x",
        "A|B +t*|C*",
        1,
    ),
    // A row the outside edit takes out of the view leaves at once; the
    // one already held stays.
    (
        "A\nB\nC\nD\n",
        true,
        "x",
        ("todo.txt", "x 2026-09-29 A2\nx 2026-09-29 B\nC\nD\n"),
        "u",
        "A2*|C|D",
        1,
    ),
    (
        "A\nB\nC\n",
        true,
        "Vjx",
        ("todo.txt", "A\nx 2026-09-29 B2\nC\n"),
        "u",
        "A|B2*|C",
        2,
    ),
    (
        "A\nB\nC\n",
        true,
        "Vjx",
        ("todo.txt", "A\nx 2026-09-29 B\nC\n"),
        "u",
        "A|B*|C",
        2,
    ),
    (
        "A\nB\nC\n",
        true,
        "Vjx",
        ("todo.txt", "x 2026-09-29 A\nx 2026-09-29 B2\nC\n"),
        "u",
        "A*|B2*|C",
        2,
    ),
    (
        "A\nB\nC\n",
        true,
        "Vjx",
        ("todo.txt", "x 2026-09-29 A2\nB\nC\n"),
        "u",
        "A2*|B|C",
        2,
    ),
    (
        "A\nB\nC\n",
        true,
        "Vjx",
        ("todo.txt", "A\nx 2026-09-29 B2\nC\n"),
        "uj",
        "A|C",
        1,
    ),
    // An outside write that only moves the lines keeps the rows as they are.
    (
        "A\nB\nC\nD\n",
        true,
        "Vjx",
        ("todo.txt", "C\nD\nx 2026-09-29 A\nx 2026-09-29 B\n"),
        "u",
        "C|D|A*|B*",
        2,
    ),
];

/// The rows after a key that the list refuses, because a file changed
/// outside: what the person had in sight stays.
#[test]
fn a_refused_press_leaves_the_rows_in_sight() {
    for (todo, hidden, first, (file, outside), then, rows, cursor) in REFUSED {
        let dir = workdir(todo);
        fs::write(dir.path().join("done.txt"), "Old\n").unwrap();
        let mut model = if hidden {
            hiding(dir.path(), &DONE_TOO)
        } else {
            model_of(dir.path())
        };
        keys(&mut model, first);
        fs::write(dir.path().join(file), outside).unwrap();
        keys(&mut model, then);
        let shown = rows_of(&model)
            .join("|")
            .replace("x 2026-09-28 ", "")
            .replace("x 2026-09-29 ", "");
        assert_eq!(shown, rows, "{first} {then}");
        assert_eq!(model.cursor, cursor, "{rows}");
    }
    // in sight too: the task at the top, cut, over a list already read
    let tall = format!("{}\n", ["word"; 14].join(" ")).repeat(8);
    let config = Config {
        list_lines: 1,
        ..alone()
    };
    let (dir, mut model) = workdir_model(&tall, config);
    model.update(Msg::Resize(40, 12));
    keys(&mut model, ":append 8 more<CR>");
    fs::write(dir.path().join("todo.txt"), format!("{tall}New\n")).unwrap();
    reload(&mut model);
    keys(&mut model, "6G");
    model.more_lines();
    assert_ne!(model.cut.1, 0);
    let shown = screen(&model, 40, 12);
    keys(&mut model, "u");
    assert_eq!(model.message.text(), Some(LOST));
    assert_eq!(screen(&model, 40, 12)[..11], shown[..11]);
}

type Input = fn(&mut Model);

// An open field keeps no `filtered` row: the row an own write made leaves at
// the first key typed in the field (the next field of `keep_adding`
// included) or at its 2 seconds, and the field keeps its text.
#[test]
fn an_open_field_never_keeps_a_filtered_row() {
    let config = Config {
        keep_adding: true,
        ..alone()
    };
    // Each input into the open field: keys, a paste, a click in it or on the
    // status line (which does nothing).
    let inputs: [(Input, &str); 4] = [
        (|m| drop(click(m, 10, 3)), ""),
        (|m| drop(click(m, 10, 9)), ""),
        (|m| drop(keys(m, "ab<BS>")), "a"),
        (
            |m| drop(m.update(Msg::Paste("pasted".to_owned()))),
            "pasted",
        ),
    ];
    for (n, (input, text)) in inputs.into_iter().enumerate() {
        let dir = workdir("A one\nB two\n");
        let mut model = model_with(dir.path(), config.clone());
        model.update(Msg::Resize(100, 10));
        keys(&mut model, "/A<CR>oOther<CR>");
        assert_eq!(rows_of(&model), ["A one", "2026-09-29 Other id:t001*"]);
        input(&mut model);
        assert_eq!(rows_of(&model), ["A one"], "{n}");
        let field = model.edit.as_ref().map(|d| d.field.text().to_owned());
        assert_eq!(field.as_deref(), Some(text), "{n}");
    }
    // The row `go` left is named by its line, as the clause gives its id.
    let hiding = Config {
        hidden_tasks: vec![Hidden::Done],
        ..alone()
    };
    let (_dir, mut model) = workdir_model("A\nB\nC\n", hiding);
    keys(&mut model, "GxgoN<CR>");
    assert_eq!(
        model.message.text(),
        Some("line 3 is id:t001; 3 added as id:t002: N")
    );
    // No key: the 2 seconds, with the field open.
    let dir = workdir("A one\nB two\n");
    let mut model = model_with(dir.path(), config);
    keys(&mut model, "/A<CR>o");
    let step = keys(&mut model, "Other<CR>");
    assert_eq!(rows_of(&model), ["A one", "2026-09-29 Other id:t001*"]);
    model.update(expiry(&step).unwrap_or_else(|| panic!("no timer")));
    assert_eq!(rows_of(&model), ["A one"]);
    assert!(model.edit.is_some());
}

// A done row looks the same in either file: the press does too, and the
// cursor stays on the done row the selection ends in, not on one it passed.
#[test]
fn a_press_over_a_done_row_is_the_same_with_auto_archive() {
    let rows = [
        ("x", "1 task changed; 1 task already done"),
        ("T", "1 task changed; 1 task already done"),
    ];
    for (key, said) in rows {
        for auto_archive in [true, false] {
            let name = format!("{key} {auto_archive}");
            let dir = workdir("A\nB\nC\n");
            let config = Config {
                auto_archive,
                ..config(&[Hidden::Later])
            };
            let mut model = model_with(dir.path(), config);
            press(&mut model, "Gxvk");
            press(&mut model, key);
            assert_eq!(model.message.text(), Some(said), "{name}");
            let on = &rows_of(&model)[model.cursor];
            assert_eq!(on, "x 2026-09-29 C", "{name}");
        }
    }
}

// A held row keeps its id, muted like the rest of it.
#[test]
fn a_held_row_keeps_its_id_muted() {
    let dir = workdir("A id:a1\nB\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    assert_eq!(model.rows[0].id_cell.slot, Some(Slot::Id));
    press(&mut model, "x");
    let row = &model.rows[0];
    assert!(row.sticky);
    assert_eq!(row.id_cell.text, "a1");
    assert_eq!(row.id_cell.slot, Some(Slot::Muted));
}

// A held row shows the word in place of the date and the duration.
#[test]
fn a_held_row_has_no_duration() {
    let dir = workdir("(A) X started:2026-09-29T0700Z owner:me\n");
    let config = Config {
        start_filter: Some("Top".to_owned()),
        filters: vec![Filter {
            name: "Top".to_owned(),
            query: "pri:A".to_owned(),
        }],
        ..alone()
    };
    let mut model = model_with(dir.path(), config);
    assert_ne!(model.rows[0].duration.text, "");
    keys(&mut model, "<C-a>");
    let row = &model.rows[0];
    assert!(row.sticky);
    assert_eq!(row.date.text, "filtered");
    assert_eq!(row.duration.text, "");
}

// The place a held task is kept at follows the file when lines come in
// above it.
#[test]
fn a_held_task_follows_an_outside_change_above_it() {
    let dir = workdir("A\nB\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "x");
    fs::write(dir.path().join("todo.txt"), "N\nx 2026-09-29 A\nB\n").unwrap();
    reload(&mut model);
    assert_eq!(rows_of(&model), ["N", "x 2026-09-29 A*", "B"]);
}

// <Esc> in the list drops the row held, like any key.
#[test]
fn escape_releases_the_row_held() {
    let dir = workdir("A\nB\nC\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "x");
    assert_eq!(rows_of(&model), ["x 2026-09-29 A*", "B", "C"]);
    keys(&mut model, "<Esc>");
    assert_eq!(rows_of(&model), ["B", "C"]);
}

// The next action keeps the row held; the task it acts on is the one
// now under the cursor, and it is held too.
#[test]
fn the_next_action_keeps_the_row_held_and_holds_its_own() {
    let dir = workdir("A\nB\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "xx");
    assert_eq!(rows_of(&model), ["x 2026-09-29 A*", "x 2026-09-29 B*"]);
    assert_eq!(todo_of(dir.path()), "x 2026-09-29 A\nx 2026-09-29 B\n");
}

// A toggle, a sort, a search or a filter drops sticky tasks.
#[test]
fn a_change_of_the_view_drops_the_sticky_tasks() {
    for (name, keys) in [("sort", "s"), ("toggle", ""), ("search", "/B\r")] {
        let dir = workdir("A\nB\nC\n");
        let mut model = hiding(dir.path(), &DONE_TOO);
        press(&mut model, "x");
        assert!(!model.sticky.is_empty(), "{name}: not sticky first");
        if name == "toggle" {
            model.shows.flip(Hidden::Later);
            model.refresh();
        } else {
            press(&mut model, keys);
        }
        assert!(model.sticky.is_empty(), "{name}");
        assert!(!rows_of(&model).iter().any(|r| r.ends_with('*')), "{name}");
        assert!(
            !rows_of(&model).iter().any(|r| r.contains("2026")),
            "{name}"
        );
    }
}

// A changed priority under a filter.
#[test]
fn a_priority_that_leaves_the_filter_stays() {
    let dir = workdir("(A) X\nY\n");
    let config = Config {
        start_filter: Some("Top".to_owned()),
        filters: vec![Filter {
            name: "Top".to_owned(),
            query: "pri:A".to_owned(),
        }],
        ..alone()
    };
    let mut model = model_with(dir.path(), config);
    keys(&mut model, "<C-x>");
    assert_eq!(rows_of(&model), ["(B) X*"]);
    // Changed outside, it stays through a press that says to look again,
    // and the next press is on it.
    fs::write(dir.path().join("todo.txt"), "(B) X +r\nY\n").unwrap();
    keys(&mut model, "<C-a>");
    assert_eq!(model.message.text(), Some(LIST_CHANGED));
    reload(&mut model);
    assert_eq!(rows_of(&model), ["(B) X +r*"]);
    keys(&mut model, "<C-x>");
    assert_eq!(todo_of(dir.path()), "(C) X +r\nY\n");
}

// An archived task stays among the todo rows. So do lines alike but for
// their owners, done alike, when the step is redone: each where it stood.
#[test]
fn an_archived_task_keeps_its_place_in_manual_order() {
    let config = || Config {
        auto_archive: true,
        ..alone()
    };
    let dir = workdir("A\nB\nC\n");
    let mut model = model_with(dir.path(), config());
    press(&mut model, "jx");
    assert_eq!(rows_of(&model), ["A", "x 2026-09-29 B*", "C"]);
    assert_eq!(todo_of(dir.path()), "A\n\nC\n");
    press(&mut model, "s");
    assert_eq!(rows_of(&model), ["A", "C"]);
    let dir = workdir("T owner:a\nT owner:b\nC\n");
    let mut model = model_with(dir.path(), config());
    keys(&mut model, "Vjxu<C-r>");
    let kept = ["x 2026-09-29 T*", "x 2026-09-29 T*", "C"];
    assert_eq!(rows_of(&model), kept);
    // One that went over a copy in the done file too.
    let dir = workdir("T id:t owner:a\nx 2026-09-28 K\nT id:t owner:b\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-29 T id:t\n").unwrap();
    let mut model = model_with(dir.path(), config());
    keys(&mut model, "VGxu<C-r>");
    let [t, k] = ["x 2026-09-29 T id:t*", "x 2026-09-28 K"];
    assert_eq!(rows_of(&model), [t, k, t]);
}

// Each task of one action is sticky.
#[test]
fn several_tasks_are_sticky_together() {
    let dir = workdir("A\nB\nC\nD\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "2x");
    let said = ["x 2026-09-29 A*", "x 2026-09-29 B*", "C", "D"];
    assert_eq!(rows_of(&model), said);
    press(&mut model, "k");
    assert_eq!(rows_of(&model), ["C", "D"]);
}

// Deleted tasks are gone at once.
#[test]
fn a_deleted_task_is_not_sticky() {
    let dir = workdir("A\nB\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "dd");
    assert_eq!(rows_of(&model), ["B"]);
    assert!(model.sticky.is_empty());
    assert_eq!(todo_of(dir.path()), "\nB\n");
}

// An outside change to a sticky task keeps it sticky, on the line that is
// its task; a row the person did not touch never shows as kept: not one
// whose id moved off it, out of its run or into it, nor one that took the
// place of a run of another length, nor one that took the place of a line
// that moved.
#[test]
fn an_outside_change_keeps_the_task_sticky_with_its_new_text() {
    // The list, the keys, what the writer leaves in todo.txt and done.txt,
    // the rows, the cursor row.
    let table = [
        (
            "A\nB\n",
            "x",
            "x 2026-09-29 A2\nB\n",
            "",
            "x 2026-09-29 A2*|B",
            1,
        ),
        (
            "x K id:a\nB\nC\n",
            "x",
            "x K\nx 2026-09-29 B id:a\nC\n",
            "",
            "C",
            0,
        ),
        (
            "x K id:a\nB\nC\n",
            "x",
            "x K\nC\nx 2026-09-29 B id:a\n",
            "",
            "C",
            0,
        ),
        (
            "x K id:a\nB\nC\n",
            "x",
            "x 2026-09-29 B2\nx N\nC\n",
            "x K id:a\n",
            "C",
            0,
        ),
        ("A\nB\nC\nD\n", "jx", "A\nx Z\nD\n", "", "A|D", 1),
        ("A\nB\nC\nD\n", "jx", "A\nX\nY\nD\n", "", "A|X|Y|D", 2),
        (
            "A\nB\nC\nD\n",
            "jx",
            "C\nA\nx 2026-09-29 B more\nD\n",
            "",
            "C|A|D",
            2,
        ),
    ];
    for (list, typed, outside, done, rows, cursor) in table {
        let dir = workdir(list);
        let mut model = hiding(dir.path(), &DONE_TOO);
        keys(&mut model, typed);
        for (name, text) in [("todo.txt", outside), ("done.txt", done)] {
            fs::write(dir.path().join(name), text)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        crate::track::WALKED.set(0);
        reload(&mut model);
        assert_eq!(rows_of(&model).join("|"), rows, "{outside:?}");
        assert_eq!(model.cursor, cursor, "{outside:?}");
        // the reading walks each line of the list before it, once
        let lines = list.lines().count();
        assert_eq!(crate::track::WALKED.get(), lines, "{outside:?}");
    }
}

/// How an outside change reaches the list: a reload of the watch, or the
/// minute's tick, which derives the list again and then reads the files.
#[derive(Clone, Copy)]
enum Via {
    Reload,
    Minute,
}

/// The keys, the steps (which tasks the files finish, how that arrives),
/// and then the rows, whether a selection is left, the cursor row.
type Case = (
    &'static str,
    &'static [(&'static str, Via)],
    &'static str,
    bool,
    usize,
);

fn land(model: &mut Model, via: Via) {
    let msg = match via {
        Via::Reload => Msg::Reload,
        Via::Minute => Msg::Minute,
    };
    let read = load_of(model.update(msg)).read();
    model.update(read);
}

/// The five tasks of the list, those named in `ids` finished.
fn finished(ids: &str) -> String {
    ["A", "B", "C", "D", "E"]
        .into_iter()
        .flat_map(|task| {
            let mark = ids.contains(task).then_some("x 2026-09-29 ");
            [mark, Some(task), Some("\n")].into_iter().flatten()
        })
        .collect()
}

// An outside change hides at once what the view does not match,
// whatever is under way, however it arrives and however many times: not
// one row an outside change takes out of the view is sticky, a selection
// end and the cursor's row included.
#[test]
fn an_outside_change_is_never_sticky() {
    use Via::{Minute as M, Reload as R};
    let table: [Case; 12] = [
        ("j", &[("B", R)], "A|C|D|E", false, 1),
        ("jvj", &[("BC", R)], "A|D|E", false, 1),
        ("jvj", &[("BC", M)], "A|D|E", false, 1),
        // Two readings apart, with a minute between them.
        ("jvj", &[("B", R), ("B", M), ("BC", R)], "A|D|E", false, 1),
        ("jvj", &[("B", R), ("B", M), ("BC", M)], "A|D|E", false, 1),
        // One end of the selection, its middle.
        ("jvj", &[("C", M)], "A|B|D|E", true, 1),
        ("jvj", &[("B", M)], "A|C|D|E", true, 1),
        ("vjj", &[("B", M)], "A|C|D|E", true, 1),
        // Keys under way, a count.
        ("jd", &[("B", M)], "A|C|D|E", false, 1),
        ("j3", &[("B", M)], "A|C|D|E", false, 1),
        // A prompt open, a command line open over the selection.
        ("jgt", &[("B", M)], "A|C|D|E", false, 1),
        ("jvj:", &[("BC", M)], "A|D|E", false, 1),
    ];
    for (typed, steps, rows, selecting, cursor) in table {
        let dir = workdir("A\nB\nC\nD\nE\n");
        let mut model = hiding(dir.path(), &DONE_TOO);
        keys(&mut model, typed);
        for (ids, via) in steps {
            fs::write(dir.path().join("todo.txt"), finished(ids))
                .unwrap_or_else(|e| panic!("{e}"));
            land(&mut model, *via);
        }
        let name = format!("{typed} {}", steps.len());
        assert_eq!(rows_of(&model).join("|"), rows, "{name}");
        assert_eq!(model.visual.is_some(), selecting, "{name}");
        assert_eq!(model.cursor, cursor, "{name}");
    }
}

// A sticky archived task keeps its place across outside writes.
#[test]
fn an_archived_task_keeps_its_place_across_an_outside_write() {
    let dir = workdir("A\nB\nC\n");
    let config = Config {
        auto_archive: true,
        ..alone()
    };
    let mut model = model_with(dir.path(), config);
    press(&mut model, "x");
    fs::write(dir.path().join("done.txt"), "x 2026-09-29 A2\n")
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    assert_eq!(rows_of(&model), ["x 2026-09-29 A2*", "B", "C"]);
}

// Duplicate lines: the cursor follows its own line through a write, the
// line moved, by number, or one whose twins on each side went, and so does
// the selection `gv` takes back.
#[test]
fn the_cursor_follows_its_own_line_among_twins() {
    let rows = [
        ("A\nB\nA\nC\n", "2J", "B\nA\nA\nC\n", 2, None),
        (
            "B\nB\nB\nC\n",
            "jV<Esc>:del 1,3<CR>gv",
            "\nB\n\nC\n",
            0,
            Some((0, 0)),
        ),
    ];
    for (start, typed, file, cursor, selected) in rows {
        let dir = workdir(start);
        let mut model = model_of(dir.path());
        keys(&mut model, typed);
        assert_eq!(todo_of(dir.path()), file, "{typed}");
        assert_eq!(model.cursor, cursor, "{typed}");
        assert_eq!(model.selected_rows(), selected, "{typed}");
    }
}

/// Stops a write of several files after its first rename.
struct Stop;

impl Hooks for Stop {
    fn after_rename(&self, _: &Path) -> io::Result<()> {
        Err(io::Error::other("stopped"))
    }
}

/// A model after an archive stopped between the files, of `list` or of
/// the list after its `|` written once the model pressed `before`; one
/// started after the stop when no keys come before. Gives the todo file
/// the archive read.
fn stopped_under(
    list: &str,
    before: &str,
    config: impl Fn() -> Config,
) -> (TempDir, Model, String) {
    let (list, outside) = list.split_once('|').unwrap_or((list, ""));
    let dir = workdir(list);
    let mut early = model_with(dir.path(), config());
    keys(&mut early, before);
    if !outside.is_empty() {
        fs::write(dir.path().join("todo.txt"), outside)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let at_stop = todo_of(dir.path());
    let mut other = model_with(dir.path(), config());
    let stopped = other.attempt(|env| {
        archive(&Env {
            hooks: &Stop,
            ..env.clone()
        })
    });
    assert!(stopped.is_ok(), "{list}");
    assert!(other.live.halted.get_mut().is_some(), "{list}");
    let model = if before.is_empty() {
        model_with(dir.path(), config())
    } else {
        early
    };
    (dir, model, at_stop)
}

/// The rows of [`a_press_after_a_stopped_archive_finishes_it_first`]:
/// the list, the keys, what is said, the todo file after, and what `u`
/// then `<C-r>` say (none while a field or prompt is open, or after a key
/// that is itself one of them).
const AFTER_A_STOP: [[&str; 6]; 15] = [
    [
        "x 2026-09-29 C\nD\n",
        "x",
        "finished the write that stopped: todo.txt; the list changed — \
         look again",
        "D\n",
        "nothing to undo",
        "nothing to redo",
    ],
    [
        "x 2026-09-29 C\nD\n",
        "jx",
        "finished the write that stopped: todo.txt; 2 done: D; archived \
         to done.txt as 1; hides at the next key or in 2 seconds",
        "\n",
        "undid: 1 done: D",
        "redid: 1 done: D; archived to done.txt; hides at the next key or \
         in 2 seconds",
    ],
    [
        "x 2026-09-29 C\nD id:d\nE\nF\n",
        ":reorder id:d 3<CR>",
        "finished the write that stopped: todo.txt; 2 moved",
        "E\nD id:d\nF\n",
        "undid: 1 moved back from 2",
        "redid: 1 moved to 2",
    ],
    [
        "x 2026-09-29 C\nD\n",
        "A more<CR>",
        "finished the write that stopped: todo.txt; the list changed — \
         look again; <Esc> drops your edit",
        "D\n",
        "",
        "",
    ],
    [
        "x 2026-09-29 C\nD\n",
        "gdfri<CR>",
        "finished the write that stopped: todo.txt; the list changed — \
         look again; <Esc> drops your edit",
        "D\n",
        "",
        "",
    ],
    [
        "x 2026-09-29 C\nBlocker id:b\nStuck dep:b started:2026-09-29T0800Z \
         owner:agent2\n",
        "jjt|t",
        "finished the write that stopped: todo.txt; put back as it was",
        "Blocker id:b\nStuck dep:b started:2026-09-29T0800Z owner:agent2\n",
        "",
        "",
    ],
    [
        "x 2026-09-29 C\nBlocker id:b\nStuck dep:b started:2026-09-29T0800Z \
         owner:agent2\n|x 2026-09-29 C\nBlocker id:b\nx 2026-09-29 Stuck \
         dep:b\n",
        "jjt|t",
        "finished the write that stopped: todo.txt; the list changed — \
         look again",
        "Blocker id:b\n",
        "",
        "",
    ],
    [
        "x 2026-09-29 C\nD\nE due:2026-09-29\n",
        "jVjgD",
        "finished the write that stopped: todo.txt; 1 task changed; 1 task \
         already due",
        "D due:2026-09-29\nE due:2026-09-29\n",
        "undid: 1 task changed",
        "redid: 1 task changed",
    ],
    [
        "x 2026-09-29 C\nD\nE\n",
        "jVj:due 2026-09-29<CR>",
        "finished the write that stopped: todo.txt; 2 tasks changed",
        "D due:2026-09-29\nE due:2026-09-29\n",
        "undid: 2 tasks changed",
        "redid: 2 tasks changed",
    ],
    [
        "x 2026-09-29 C\nD id:d\nE\nF\n",
        ":reorder id:d 3<CR>|u",
        "finished the write that stopped: todo.txt; undid: 1 moved back from \
         3",
        "D id:d\nE\nF\n",
        "",
        "",
    ],
    [
        "x 2026-09-29 C\nD id:d\nE\nF\n",
        ":reorder id:d 3<CR>u|<C-r>",
        "finished the write that stopped: todo.txt; redid: 2 moved",
        "E\nD id:d\nF\n",
        "",
        "",
    ],
    [
        "x 2026-09-29 C\nD id:d\nE id:d\n",
        "jA more<CR>",
        "finished the write that stopped: todo.txt; 1 D more id:d; id:d is \
         on 2 lines of todo.txt",
        "D more id:d\nE id:d\n",
        "undid: 1 D more id:d; id:d is on 2 lines of todo.txt",
        "redid: 1 D more id:d; id:d is on 2 lines of todo.txt",
    ],
    [
        "x 2026-09-29 C\nD\n",
        "jA due:soon<CR>",
        "finished the write that stopped: todo.txt; 1 has due:soon, which is \
         not a date; 1 D due:soon",
        "D due:soon\n",
        "undid: 1 D due:soon",
        "redid: 1 D due:soon",
    ],
    [
        "Alpha\nBravo\n|x 2026-09-29 C id:t001\nAlpha\nBravo\n",
        "jccMine dep:Alp<Tab>|<CR>",
        "finished the write that stopped: todo.txt; 2 Mine dep:t002; 1 is \
         id:t002",
        "Alpha id:t002\nMine dep:t002\n",
        "undid: 2 Mine dep:t002; 1 is id:t002",
        "redid: 2 Mine dep:t002; 1 is id:t002",
    ],
    [
        "x 2026-09-29 C\nD\n",
        ":reorder id:zz 1<CR>",
        "no task id:zz",
        "D\n",
        "",
        "",
    ],
];

/// A press that finishes a stopped archive and then cannot write says the
/// finish before why. The stop is made that of another process, and a
/// folder is at the name of the temp of the press.
#[test]
fn a_press_that_fails_after_a_finish_says_both() {
    let config = || Config {
        auto_archive: true,
        ..alone()
    };
    let list = "x 2026-09-29 C\nD\n";
    let (dir, mut model, _) = stopped_under(list, "", config);
    let ours = format!(".lsty-{}.tmp", std::process::id());
    let record = dir.path().join(".todo.txt.lsty-pending");
    let temp = dir.path().join(format!(".todo.txt{ours}"));
    let other =
        fs::read_to_string(&record).map(|r| r.replace(&ours, ".lsty-1.tmp"));
    other
        .and_then(|text| fs::write(&record, text))
        .and_then(|()| {
            fs::rename(&temp, dir.path().join(".todo.txt.lsty-1.tmp"))
        })
        .and_then(|()| fs::create_dir(&temp))
        .unwrap_or_else(|e| panic!("{e}"));
    keys(&mut model, "jx");
    let said = model.message.text().unwrap_or_default();
    let want = "finished the write that stopped: todo.txt; write ";
    assert!(said.starts_with(want), "{said}");
    assert_eq!(todo_of(dir.path()), "D\n");
}

/// Draws no id.
struct NoIds;

impl IdSource for NoIds {
    fn next(&self, _: usize) -> errs::Result<String> {
        Err(io::Error::other("no ids").into())
    }
}

/// A list and keys as in [`AFTER_A_STOP`]; what another writer makes of
/// the todo file after the stop, which gives it up; whether no id can be
/// drawn; what the last key says; and the row that says it, of 80 cells.
type Told = (
    &'static str,
    &'static str,
    Option<&'static str>,
    bool,
    &'static str,
    &'static str,
);

const TOLD: [Told; 4] = [
    (
        "x 2026-09-29 C\nD\n",
        ":reorder id:zz 1<CR>",
        Some("x 2026-09-29 C\nD\nZ\n"),
        false,
        "no task id:zz; did not finish the write that stopped: todo.txt \
         changed since",
        "no task id:zz; did not finish the write that stopped: todo.txt \
         changed since",
    ),
    (
        "x 2026-09-29 C\nD\n",
        "j|x",
        Some("x 2026-09-29 C\nD2\n"),
        false,
        "the list changed — look again; did not finish the write that \
         stopped: todo.txt changed since",
        " N  the list changed — look again; did not finish the write that \
         stopped: todo.…",
    ),
    (
        "Alpha\nBravo\n|x 2026-09-29 C id:t001\nAlpha\nBravo\n",
        "jccMine dep:Alp<Tab>|<CR>",
        Some("x 2026-09-29 C id:t001\nAlpha\nBravo\nZ\n"),
        false,
        "did not finish the write that stopped: todo.txt changed \
         since; 3 Mine dep:t002; 2 is id:t002",
        " N  sort(manual)  did not finish the write that stopped: \
         todo.txt changed since;",
    ),
    (
        "Alpha\nBravo\n|x 2026-09-29 C id:t001\nAlpha\nBravo\n",
        "jccMine dep:Alp<Tab>|<CR>",
        None,
        true,
        "finished the write that stopped: todo.txt; no ids",
        " I  finished the write that stopped: todo.txt; no ids  sort(manual)",
    ),
];

/// A press that gives up a stopped archive says so whatever it is refused
/// for, after why, which 80 columns then show; a field whose id was taken
/// tries again and says it once, and the next press says nothing of it. A
/// finish that such a field made is said too when it can draw no new id.
#[test]
fn a_refused_press_says_what_became_of_the_stop() {
    for (list, key, after, no_ids, said, row) in TOLD {
        let (before, key) = key.split_once('|').unwrap_or(("", key));
        let (dir, mut model, _) = stopped_under(list, before, alone);
        if let Some(after) = after {
            fs::write(dir.path().join("todo.txt"), after)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        if no_ids {
            model.deps.ids = Box::new(NoIds);
        }
        keys(&mut model, key);
        let mut rows = screen(&model, 80, 24).into_iter();
        let drawn = rows.find(|r| r.contains("the write that"));
        let got = (model.message.text(), drawn.as_deref());
        assert_eq!(got, (Some(said), Some(row)), "{key}");
        if no_ids {
            continue; // the field is still open
        }
        keys(&mut model, "<Esc>:reorder id:zz 1<CR>");
        assert_eq!(model.message.text(), Some("no task id:zz"), "{key}");
    }
}

// A press after an archive that stopped between the files finishes it
// first and says so once, first: on the task it moved, the list changed,
// in a field, a prompt or a put back too; on another, the press goes on
// and says it, a count, an undo, a redo, a twin id or a warning too, and a
// place lands among the lines the finish left; a field whose id was taken
// tries again and says the finish of its first try; a refusal of what the
// press asked, not of what it read, says only that; its undo and redo are
// of the press alone. Keys before `|` are pressed before the stop, in the
// same model, and a list after `|` is written before it.
#[test]
fn a_press_after_a_stopped_archive_finishes_it_first() {
    let config = || Config {
        auto_archive: true,
        ..alone()
    };
    for [list, key, said, todo, undid, redid] in AFTER_A_STOP {
        let (before, key) = key.split_once('|').unwrap_or(("", key));
        let (dir, mut model, at_stop) = stopped_under(list, before, config);
        let (archived, finished): (Vec<&str>, Vec<&str>) = at_stop
            .split_inclusive('\n')
            .partition(|l| l.starts_with("x "));
        keys(&mut model, key);
        assert_eq!(model.message.text(), Some(said), "{key}");
        // The finish is said first, and is no message of the press.
        let note = "finished the write that stopped: todo.txt";
        let led = model.message.said().iter().any(|m| m.text() == note);
        // It keeps a refusal's ask to look again.
        let looks = said.contains(LIST_CHANGED);
        assert_eq!((led, model.message.looks()), (false, looks), "{key}");
        let done = if todo == "\n" { "x 2026-09-29 D\n" } else { "" };
        let want = [todo, &format!("{}{done}", archived.concat())]
            .map(|f| f.as_bytes().to_vec());
        assert_eq!(files(dir.path()), want, "{key}");
        // A field or prompt left open takes `u` as text.
        if undid.is_empty() {
            continue;
        }
        press(&mut model, "u");
        assert_eq!(model.message.text(), Some(undid), "{key}");
        let want = [finished.concat(), archived.concat()]
            .map(|f| f.as_bytes().to_vec());
        assert_eq!(files(dir.path()), want, "{key}");
        keys(&mut model, "<C-r>");
        assert_eq!(model.message.text(), Some(redid), "{key}");
    }
}

/// A file that no press can put in place, by its name.
struct Held(&'static str);

impl Hooks for Held {
    fn before_rename(&self, target: &Path) -> io::Result<()> {
        if target.ends_with(self.0) {
            return Err(io::Error::other("held"));
        }
        Ok(())
    }
}

/// A file that is in place after a press, but not known to be on disk.
struct Unsynced(&'static str);

impl Hooks for Unsynced {
    fn after_rename(&self, target: &Path) -> io::Result<()> {
        if target.ends_with(self.0) {
            return Err(io::Error::other("unsynced"));
        }
        Ok(())
    }
}

/// A press whose sync after its first file fails, and the todo file is then
/// edited from outside before the list reads it.
struct Edited;

impl Hooks for Edited {
    fn after_rename(&self, target: &Path) -> io::Result<()> {
        let todo = target.with_file_name("todo.txt");
        let text = fs::read_to_string(&todo)?;
        fs::write(todo, format!("New\n{text}"))?;
        Err(io::Error::other("unsynced"))
    }
}

/// Another program that puts both files back as they were before an undo
/// that stopped, once the next press has finished that.
struct BackAgain;

impl Hooks for BackAgain {
    fn after_rename(&self, target: &Path) -> io::Result<()> {
        if target.ends_with("done.txt") {
            let todo = target.with_file_name("todo.txt");
            fs::write(todo, "\nB started:2026-09-29T0900Z\n")?;
            fs::write(target, "x 2026-09-29 A\n")?;
        }
        Ok(())
    }
}

/// A press that stops after its first file, where a folder has taken the
/// place of the done file, so that no reading succeeds.
struct Taken;

impl Hooks for Taken {
    fn after_rename(&self, target: &Path) -> io::Result<()> {
        let done = target.with_file_name("done.txt");
        fs::remove_file(&done)?;
        fs::create_dir(done)?;
        Err(io::Error::other("held"))
    }
}

/// An undo that stops before the done file, which stays as it is, and whose
/// todo file no one can read until [`Do::Opened`]: no reading succeeds.
struct Shut;

impl Hooks for Shut {
    fn before_rename(&self, target: &Path) -> io::Result<()> {
        if target.ends_with("done.txt") {
            let todo = target.with_file_name("todo.txt");
            fs::set_permissions(todo, fs::Permissions::from_mode(0o000))?;
            return Err(io::Error::other("held"));
        }
        Ok(())
    }
}

/// A press that stops before the todo file, which no one can read until
/// [`Do::Opened`].
struct ShutTodo;

impl Hooks for ShutTodo {
    fn before_rename(&self, target: &Path) -> io::Result<()> {
        if target.ends_with("todo.txt") {
            fs::set_permissions(target, fs::Permissions::from_mode(0o000))?;
            return Err(io::Error::other("held"));
        }
        Ok(())
    }
}

/// A press whose file is in place, but which no one can read until
/// [`Do::Opened`].
struct Unread;

impl Hooks for Unread {
    fn after_rename(&self, target: &Path) -> io::Result<()> {
        fs::set_permissions(target, fs::Permissions::from_mode(0o000))?;
        Err(io::Error::other("unsynced"))
    }
}

const TODO_HELD: &str = "done.txt was written, todo.txt was not; held — the \
                         next write finishes it";
const DONE_HELD: &str = "todo.txt was written, done.txt was not; held — the \
                         next write finishes it";
const FINISHED: &str = "finished the write that stopped: todo.txt; undid: 1 \
                        done: A";
const REDONE: &str = "redid: 1 done: A; archived to done.txt; hides at the \
                      next key or in 2 seconds";
const REDONE_TOO: &str = "finished the write that stopped: done.txt; redid: \
    1 done: A; archived to done.txt; hides at the next key or in 2 seconds";
const DONE: &str = "1 done: A; archived to done.txt; hides at the next key \
                    or in 2 seconds";
const CANNOT: &str = "can't undo: the list changed — look again";
const LOST: &str = "can't undo: the list changed — look again; p pastes the \
    lost text, if any";

/// What happens in a row of [`a_stopped_press_is_a_step`].
enum Do {
    /// This fails from here on.
    Hold(Option<&'static dyn Hooks>),
    /// The todo file is written from outside.
    Write(&'static str),
    /// The done file is written from outside.
    WriteDone(&'static str),
    /// The watch reads the files.
    Read,
    /// The watch reads the files, and its reading is on its way until
    /// [`Do::Back`].
    Begin,
    /// That reading comes back, and the files are read once more for each
    /// reading it owes: as many as this, and no more.
    Back(usize),
    /// The todo file can be read again.
    Opened,
    /// What the list shows, a line kept in sight with a `*`.
    Rows(&'static [&'static str]),
    /// What it shows where the todo file cannot be read: root reads it.
    RowsUnread(&'static [&'static str]),
    /// The script ends here where the shut todo file can be read: root reads
    /// it.
    EndIfRead,
    /// A folder comes to the record's name, or goes: while it is there
    /// nothing can be kept to finish a write by.
    Folder(bool),
    /// Another writer takes the lock of the files, or lets go of it.
    Lock(bool),
    /// The clipboard takes nothing from here on.
    NoBoard,
    /// Keys, what is said then, and how many steps undo and redo hold.
    Keys(&'static str, &'static str, (usize, usize)),
    /// Keys refused for that folder, which write nothing.
    Blocked(&'static str, (usize, usize)),
    /// The clipboard holds this.
    Copied(&'static str),
    /// Another program copies this.
    Copies(&'static str),
}

use Do::{
    Back, Begin, Blocked, Copied, Copies, EndIfRead, Folder, Hold, Keys, Lock,
    NoBoard, Opened, Read, Rows, RowsUnread, Write, WriteDone,
};

/// The todo file, what happens, and the todo and the done file then.
type Stops = (&'static str, &'static [Do], [&'static str; 2]);

const STOPS: &[Stops] = &[
    // The next write finishes it, so `u` undoes it, and `<C-r>` redoes it.
    (
        "A\nB\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Hold(None),
            Keys("u", FINISHED, (0, 1)),
            Keys("<C-r>", REDONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
        ],
        ["A\nB\n", ""],
    ),
    // The line of an earlier key that was kept in sight stays so.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (2, 0)),
            Rows(&["x 2026-09-29 A*", "B", "C"]),
        ],
        ["\nB\nC\n", "x 2026-09-29 A\nx 2026-09-29 B\n"],
    ),
    // `u` while it cannot be finished yet keeps the step.
    (
        "A\nB\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt; held",
                (1, 0),
            ),
            Hold(None),
            Keys("u", FINISHED, (0, 1)),
        ],
        ["A\nB\n", ""],
    ),
    // The same key again is of the task below, a step of its own.
    (
        "A\nB\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "x",
                "finished the write that stopped: todo.txt; 2 done: B; \
                 archived to done.txt as 1; hides at the next key or in 2 \
                 seconds",
                (2, 0),
            ),
            Keys("u", "undid: 1 done: B", (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\n", ""],
    ),
    // A press on another task is a step over it; an edit from outside
    // elsewhere then keeps neither from its undo.
    (
        "A\nB\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "jt",
                "finished the write that stopped: todo.txt; 1 started",
                (2, 0),
            ),
            Write("\nB started:2026-09-29T0900Z\nZ\n"),
            Keys("u", "undid: 1 started", (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\nZ\n", ""],
    ),
    // Given up, as the list was changed from outside: nothing is undone.
    (
        "A\nB\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Hold(None),
            Write("A more\nB\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; did not finish \
                 the write that stopped: todo.txt changed since",
                (0, 0),
            ),
        ],
        ["A more\nB\n", "x 2026-09-29 A\n"],
    ),
    (
        "A\nB\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Hold(None),
            Write("A more\nB\n"),
            Keys(
                "jt",
                "did not finish the write that stopped: todo.txt changed \
                 since; 2 started",
                (2, 0),
            ),
            Keys("u", "undid: 2 started", (1, 1)),
            Keys("u", CANNOT, (0, 1)),
        ],
        ["A more\nB\n", "x 2026-09-29 A\n"],
    ),
    // Each of two presses that stop, one finishing the other, is undone
    // after an edit from outside elsewhere.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("jx", TODO_HELD, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys(
                ":reopen done:1<CR>",
                "finished the write that stopped: todo.txt; todo.txt was \
                 written, done.txt was not; held — the next write finishes it",
                (3, 0),
            ),
            Hold(None),
            Keys(
                "<Esc><Esc>ggt",
                "finished the write that stopped: done.txt; 1 started",
                (4, 0),
            ),
            Write("\nB started:2026-09-29T0900Z\n\nA\nZ\n"),
            Keys("u", "undid: 1 started", (3, 1)),
            Keys(
                "u",
                "undid: 2 reopened as 2; hides at the next key or in 2 \
                 seconds",
                (2, 2),
            ),
            Keys("u", "undid: 2 done: C", (1, 3)),
        ],
        ["\nB\nC\nZ\n", "x 2026-09-29 A\n"],
    ),
    // A field whose write stopped ends, and adds its task once.
    (
        "A\nCat id:old/key\nx 2026-09-01 Q dep:old/key\n",
        &[
            Keys(
                ":archive<CR>",
                "archived 1 task to done.txt; hides at the next key or in \
                 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("todo.txt"))),
            Keys("<Esc><Esc>ggoX dep:Cat<Tab><CR>", TODO_HELD, (2, 0)),
            Hold(None),
            Keys(
                "<CR><Esc><Esc>u",
                "finished the write that stopped: todo.txt; undid: 2 is now \
                 id:t001 (was id:old/key); 3 now links to id:t001; id:t003 \
                 added as id:t003: X; hides at the next key or in 2 seconds",
                (1, 1),
            ),
        ],
        ["A\nCat id:old/key\n", "x 2026-09-01 Q dep:old/key\n"],
    ),
    // The files a redo that stopped leaves are the list shown all along.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys(
                "<C-r>",
                "finished the write that stopped: done.txt; done.txt was \
                 written, todo.txt was not; held — the next write finishes it",
                (1, 0),
            ),
            Hold(None),
            Keys(
                "jt",
                "finished the write that stopped: todo.txt; 1 started",
                (2, 0),
            ),
            Write("\nB started:2026-09-29T0900Z\nZ\n"),
            Keys("u", "undid: 1 started", (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\nZ\n", ""],
    ),
    // What no later write could finish writes nothing, and runs once the
    // way is clear.
    (
        "A\nB\n",
        &[
            Folder(true),
            Blocked("x", (0, 0)),
            Folder(false),
            Keys("x", DONE, (1, 0)),
        ],
        ["\nB\n", "x 2026-09-29 A\n"],
    ),
    // Stopped before its first file it wrote nothing, and redo stays; past
    // it, it empties redo, as any write.
    (
        "A\nB\n",
        &[
            Keys("t", "1 started", (1, 0)),
            Keys("u", "undid: 1 started", (0, 1)),
            Hold(Some(&Held("done.txt"))),
            Keys("x", "held", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Hold(None),
            Keys("<C-r>", "nothing to redo", (1, 0)),
        ],
        ["A\nB\n", "x 2026-09-29 A\n"],
    ),
    // An undo or a redo that stops is undone and redone as one that ran.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (0, 1)),
            Hold(None),
            Keys("<C-r>", REDONE_TOO, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            Keys("u", FINISHED, (0, 1)),
        ],
        ["A\nB\n", ""],
    ),
    // An undo that another command finished is redone after an edit from
    // outside elsewhere, as one that ran.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (0, 1)),
            Hold(None),
            Keys(
                ":do done:1<CR>",
                "finished the write that stopped: done.txt; the list \
                 changed — look again",
                (0, 1),
            ),
            Write("A\nB\nZ\n"),
            Keys("<Esc><Esc><C-r>", REDONE, (1, 0)),
        ],
        ["\nB\nZ\n", "x 2026-09-29 A\n"],
    ),
    // The undo that finishes one stop stops too.
    (
        "A\nB\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("x", TODO_HELD, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys(
                "u",
                "finished the write that stopped: todo.txt; todo.txt was \
                 written, done.txt was not; held — the next write finishes it",
                (0, 1),
            ),
            Hold(None),
            Keys("<C-r>", REDONE_TOO, (1, 0)),
        ],
        ["\nB\n", "x 2026-09-29 A\n"],
    ),
    // An archive, one of whose tasks the done file held before: its undo,
    // stopped with the todo file alone written, is redone.
    (
        "x 2026-09-01 P id:p\nx 2026-09-01 Q\n",
        &[
            WriteDone("x 2026-09-01 P id:p\n"),
            Read,
            Hold(Some(&Held("todo.txt"))),
            Keys(":archive<CR>", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc><Esc>u",
                "finished the write that stopped: todo.txt; undid: archived \
                 2 tasks to done.txt; id:p is in todo.txt and done.txt; \
                 using the todo.txt copy",
                (0, 1),
            ),
            Keys(
                "<C-r>",
                "redid: archived 2 tasks to done.txt; finished an \
                 interrupted move of 1; hides at the next key or in 2 \
                 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (0, 1)),
            Hold(None),
            Keys(
                "<C-r>",
                "finished the write that stopped: done.txt; redid: archived \
                 2 tasks to done.txt; finished an interrupted move of 1; \
                 hides at the next key or in 2 seconds",
                (1, 0),
            ),
        ],
        ["", "x 2026-09-01 P id:p\nx 2026-09-01 Q\n"],
    ),
    // `.` and a count; the draft kept before goes with the press.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("AB<C-g>", "edit discarded — u restores", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("2.", TODO_HELD, (2, 0)),
            Hold(None),
            Keys(
                "u",
                "finished the write that stopped: todo.txt; undid: 1 done: \
                 B; 2 done: C",
                (1, 1),
            ),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\nC\n", ""],
    ),
    // A selection counts what it did, of a key or a command.
    (
        "x 2026-09-01 A\nB\nC\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("VGx", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc>u",
                "finished the write that stopped: todo.txt; undid: 2 tasks \
                 changed",
                (0, 1),
            ),
            Hold(Some(&Held("todo.txt"))),
            Keys("ggVG:do<CR>", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc><Esc>u",
                "finished the write that stopped: todo.txt; undid: 2 tasks \
                 changed",
                (0, 1),
            ),
        ],
        ["x 2026-09-01 A\nB\nC\n", ""],
    ),
    // The cursor goes on from what it did, and the next key with it.
    (
        "A\nB\nC\n",
        &[
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("x", "unsynced", (1, 0)),
            Hold(None),
            Keys("dd", "1 deleted", (2, 0)),
        ],
        ["\n\nC\n", "x 2026-09-29 A\n"],
    ),
    (
        "A\nB\nC\n",
        &[
            Keys(
                "jx",
                "2 done: B; archived to done.txt; hides at the next key or \
                 in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("ggu", DONE_HELD, (0, 1)),
            Hold(None),
            Keys(
                "dd",
                "finished the write that stopped: done.txt; 2 deleted",
                (1, 0),
            ),
        ],
        ["A\n\nC\n", ""],
    ),
    // A field ends, and adds its task or its text once.
    (
        "A\nB\n",
        &[
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("A more<Esc>", "unsynced", (1, 0)),
            Hold(None),
            Keys("dd", "1 deleted", (2, 0)),
        ],
        ["\nB\n", ""],
    ),
    (
        "A\nB\n",
        &[
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("oNew<Esc>", "unsynced", (1, 0)),
            Hold(None),
            Keys("<Esc>dd", "2 deleted", (2, 0)),
        ],
        ["A\n\nB\n", ""],
    ),
    // A selection, a prompt and a `:` line end; `.` does it again, and `t`
    // puts back what it stopped.
    (
        "A\nB\nC\n",
        &[
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("Vjgd2026-10-01<CR>", "unsynced", (1, 0)),
            Hold(None),
            Keys("jj.", "3 due 2026-10-01", (2, 0)),
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("ggV:due 2026-10-02<CR>", "unsynced", (3, 0)),
            Keys("J", "unsynced", (4, 0)),
            Hold(None),
            Keys(".", "2 moved to 3", (5, 0)),
            Keys("t", "3 started", (6, 0)),
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("t", "unsynced", (7, 0)),
            Hold(None),
            Keys("t", "put back as it was", (8, 0)),
        ],
        [
            "B due:2026-10-01\nC due:2026-10-01\nA due:2026-10-02 \
             started:2026-09-29T0900Z\n",
            "",
        ],
    ),
    // One that moved whole keeps the done row, and the cursor on it.
    (
        "A\nB\n",
        &[
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("jx", "unsynced", (1, 0)),
            Hold(None),
            // its row leaves with the key, and `x` is then of A
            Keys("dd", "B is archived", (1, 0)),
        ],
        ["A\n\n", "x 2026-09-29 B\n"],
    ),
    // An undo that stopped, where the files cannot be read as it left them,
    // shows nothing of what it did: a reading from after it does, and the
    // step is to be redone.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Shut)),
            Keys("u", DONE_HELD, (0, 1)),
            RowsUnread(&["B"]),
            Hold(None),
            Opened,
            Read,
            Rows(&["A", "B"]),
            Keys("<C-r>", REDONE_TOO, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
        ],
        ["A\nB\n", ""],
    ),
    // A reading from before it is not one of the list it left: the files
    // are read again, once.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Begin,
            Hold(Some(&Shut)),
            Keys("u", DONE_HELD, (0, 1)),
            RowsUnread(&["B"]),
            Hold(None),
            Opened,
            Back(1),
            Rows(&["A", "B"]),
            Keys("<C-r>", REDONE_TOO, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
        ],
        ["A\nB\n", ""],
    ),
];

/// `u` has as many steps as the first of `steps`, `<C-r>` as the second.
fn holds_steps(model: &Model, steps: (usize, usize), name: &str) {
    let held = (model.hist.undo.len(), model.hist.redo.len());
    assert_eq!(held, steps, "{name}");
}

/// Hands `model` the reading `back` that was on its way, then reads the
/// files once more for each of the `owed` readings it asks for, and no more.
fn come_back(model: &mut Model, back: Option<Msg>, owed: usize, row: &str) {
    let back = back.unwrap_or_else(|| panic!("{row}: no reading began"));
    let mut asked = model.update(back);
    for _ in 0..owed {
        let [Cmd::After { msg, .. }] = &asked[..] else {
            panic!("{row}: {asked:?}");
        };
        assert_eq!(msg, &Msg::Reload, "{row}");
        asked = reload(model);
    }
    assert_eq!(asked, Vec::new(), "{row}");
}

/// A folder comes to the name of the record in `dir`, or goes.
fn folder_at_record(dir: &Path, there: bool) {
    let at = dir.join(".todo.txt.lsty-pending");
    let done = if there {
        fs::create_dir(at)
    } else {
        fs::remove_dir(at)
    };
    done.unwrap_or_else(|e| panic!("{e}"));
}

/// Runs `script` in `model`, whose terminal fills `board`, and says whether
/// it ran to its end.
fn play(model: &mut Model, board: &Board, script: &[Do], row: &str) -> bool {
    let dir = model.snap.found().todo.with_file_name("");
    let write = |name: &str, text: &str| {
        let path = dir.join(name);
        if path.is_dir() {
            fs::remove_dir(&path).unwrap_or_else(|e| panic!("{e}"));
        }
        fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
    };
    let read = || fs::read(dir.join("todo.txt")).is_ok();
    let mut lock = None;
    let mut back = None;
    for step in script {
        match step {
            Hold(hooks) => model.live.hooks = *hooks,
            Begin => back = Some(load_of(model.update(Msg::Reload)).read()),
            Back(owed) => come_back(model, back.take(), *owed, row),
            Opened => {
                let mode = fs::Permissions::from_mode(0o644);
                fs::set_permissions(dir.join("todo.txt"), mode)
                    .unwrap_or_else(|e| panic!("{e}"));
            }
            Lock(held) => {
                drop(mem::replace(&mut lock, held.then(|| held_lock(&dir))));
            }
            Write(text) => write("todo.txt", text),
            WriteDone(text) => write("done.txt", text),
            Read => drop(reload(model)),
            RowsUnread(_) if read() => {}
            Rows(want) | RowsUnread(want) => {
                assert_eq!(rows_of(model), *want, "{row}");
            }
            EndIfRead if read() => return false,
            EndIfRead => {}
            Folder(there) => folder_at_record(&dir, *there),
            Blocked(typed, steps) => {
                let before = files(&dir);
                board.take(&keys(model, typed));
                let name = format!("{row}: {typed}");
                let said = model.message.text().unwrap_or_default();
                let at = ".todo.txt.lsty-pending: file exists";
                assert!(said.ends_with(at), "{name}: {said}");
                assert_eq!(files(&dir), before, "{name}");
                holds_steps(model, *steps, &name);
            }
            NoBoard => board.fail_writes("no clipboard"),
            Copies(text) => board.set(text),
            Copied(text) => {
                let held = board.read().unwrap_or_default();
                assert_eq!(String::from_utf8_lossy(&held), *text, "{row}");
            }
            Keys(typed, said, steps) => {
                board.take(&keys(model, typed));
                let name = format!("{row}: {typed}");
                assert_eq!(model.message.text(), Some(*said), "{name}");
                holds_steps(model, *steps, &name);
            }
        }
    }
    true
}

// A press that stops, in the model that goes on, is a step like one that
// ran: of all it did when the next write finishes it, else of the files it
// wrote.
#[test]
fn a_stopped_press_is_a_step() {
    let stops = STOPS.iter().chain(stopped_undos::LINKED);
    for (row, (list, script, want)) in stops.enumerate() {
        let dir = workdir(list);
        let config = Config {
            auto_archive: true,
            lock_timeout: Duration::from_millis(30),
            ..alone()
        };
        let board = Board::default();
        let mut model = started(Deps {
            clipboard: Box::new(board.clone()),
            ..deps(dir.path(), config)
        });
        let row = format!("row {row}");
        play(&mut model, &board, script, &row);
        let want = want.map(|f| f.as_bytes().to_vec());
        assert_eq!(files(dir.path()), want, "{row}");
    }
}

// A dependent that an undo put back is out again once that is given up,
// wherever its line stood in between: the next undo gives it its link.
#[test]
fn a_dependent_goes_out_again_with_an_undo_given_up() {
    let rows = stopped_undos::GIVEN_UP.iter().enumerate();
    for (row, &(list, done, [edit, back], said, want)) in rows {
        let dir = workdir(list);
        let config = Config {
            auto_archive: true,
            ..alone()
        };
        let board = Board::default();
        let mut model = started(Deps {
            clipboard: Box::new(board.clone()),
            ..deps(dir.path(), config)
        });
        board.take(&keys(&mut model, "jdd"));
        board.take(&keys(&mut model, done));
        let hold = Hold(Some(&Held("done.txt")));
        let stop = Keys("u", stopped_undos::UNDO_HELD, (1, 1));
        let edits = [Write(edit), Read, Write(back), Read];
        let name = format!("row {row}");
        play(&mut model, &board, &[hold, stop, Hold(None)], &name);
        play(&mut model, &board, &edits, &name);
        for (key, said) in ["u", "p"].into_iter().zip(said) {
            board.take(&keys(&mut model, key));
            assert_eq!(model.message.text(), Some(said), "{name}: {key}");
        }
        let todo = files(dir.path())[0].clone();
        assert_eq!(String::from_utf8_lossy(&todo), want, "{name}");
    }
}

/// A cut that wrote one file of two, or none, or whose last sync failed,
/// and what is the last yank then: `Old`, yanked before, or the cut.
type StoppedCut = (&'static str, &'static [Do], [&'static str; 2]);

const TEXT: &str = "Old\nAlpha id:a\nBeta dep:a\n";
const LINKS: &str = "Old\nBeta dep:a\nAlpha id:a\n";
const DONE_LIST: &str = "x 2026-09-01 pri:B\nx 2026-09-01 Archived\n";

const STOPPED_CUTS: &[StoppedCut] = &[
    // `u` finishes it and gives both files back; `p` then puts in copies.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("jVjjd", DONE_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc>u",
                "finished the write that stopped: done.txt; undid: 3 tasks \
                 changed",
                (0, 1),
            ),
            Keys("p", "pasted 3 tasks", (1, 0)),
        ],
        [
            "Old\nAlpha id:a\n2026-09-29 Alpha id:t001\n2026-09-29 Beta \
             dep:a id:t002\n(B) 2026-09-29 id:t003\nBeta dep:a\n",
            DONE_LIST,
        ],
    ),
    // `p` finishes it and puts in the cut, which two `u` take back.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("jVjjd", DONE_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc>p",
                "finished the write that stopped: done.txt; pasted 3 tasks \
                 (2 tasks moved)",
                (2, 0),
            ),
            Keys("u", "undid: pasted 3 tasks (2 tasks moved)", (1, 1)),
            Keys("u", "undid: 3 tasks changed", (0, 2)),
        ],
        [TEXT, DONE_LIST],
    ),
    // After a press on another task.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("jVjjd", DONE_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc>ggt",
                "finished the write that stopped: done.txt; 1 started",
                (2, 0),
            ),
            Keys("p", "pasted 3 tasks (2 tasks moved)", (3, 0)),
        ],
        [
            "Old started:2026-09-29T0900Z\nAlpha id:a\nBeta dep:a\n(B) \
             2026-09-29 id:t001\n\n\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    // Given up, as the done file was changed from outside.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("jVjjd", DONE_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 Other\n"),
            Keys(
                "<Esc>u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 done.txt changed since",
                (0, 0),
            ),
            Keys("p", "pasted 3 tasks (2 tasks moved)", (1, 0)),
        ],
        [
            "Old\n\n\nAlpha id:a\nBeta dep:a\n(B) 2026-09-29 id:t001\n",
            "x 2026-09-01 pri:B\nx 2026-09-01 Other\n",
        ],
    ),
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("jVjjd", DONE_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 Other\n"),
            Keys(
                "<Esc>ggt",
                "did not finish the write that stopped: done.txt changed \
                 since; 1 started",
                (2, 0),
            ),
            Keys("u", "undid: 1 started", (1, 1)),
            Keys("u", LOST, (0, 1)),
            Keys("p", "pasted 3 tasks (2 tasks moved)", (1, 0)),
        ],
        [
            "Old\nAlpha id:a\nBeta dep:a\n(B) 2026-09-29 id:t001\n\n\n",
            "x 2026-09-01 pri:B\nx 2026-09-01 Other\n",
        ],
    ),
    // A cut that could keep no record writes nothing: the yank before it
    // stays.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Folder(true),
            Blocked("jVjjd", (0, 0)),
            Folder(false),
            Keys("<Esc>p", "pasted 1 task", (1, 0)),
        ],
        [
            "Old\nAlpha id:a\nBeta dep:a\n2026-09-29 Old id:t001\n",
            DONE_LIST,
        ],
    ),
    // Nor does its undo or redo: the step stays, with every line, while a
    // write of one file goes on.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Keys("<Esc>ggyy", "yanked 1 task", (1, 0)),
            Folder(true),
            Blocked("u", (1, 0)),
            Keys("p", "pasted 1 task", (2, 0)),
            Keys("u", "undid: pasted 1 task", (1, 1)),
            Blocked("u", (1, 1)),
            Folder(false),
            Keys("u", "undid: 3 tasks changed", (0, 2)),
            Folder(true),
            Blocked("<C-r>", (0, 2)),
            Folder(false),
            Keys("<C-r>", "redid: 3 tasks changed", (1, 1)),
            Keys("u", "undid: 3 tasks changed", (0, 2)),
        ],
        [TEXT, DONE_LIST],
    ),
    // One file that is in place, but not known to be on disk.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("jdd", "unsynced", (1, 0)),
            Hold(None),
            Keys("u", "undid: 2 deleted; unblocked 3", (0, 1)),
            Keys("p", "pasted 1 task", (1, 0)),
        ],
        [
            "Old\nAlpha id:a\n2026-09-29 Alpha id:t001\nBeta dep:a\n",
            DONE_LIST,
        ],
    ),
    // Nothing was written.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("jVjjd", "held", (0, 0)),
            Hold(None),
            Keys("<Esc>p", "pasted 1 task", (1, 0)),
        ],
        [
            "Old\nAlpha id:a\nBeta dep:a\n2026-09-29 Old id:t001\n",
            DONE_LIST,
        ],
    ),
    // The links it cut: at once, and where the watch read the files.
    (
        LINKS,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc>p",
                "finished the write that stopped: done.txt; pasted 2 tasks \
                 (1 task moved); relinked 2",
                (2, 0),
            ),
        ],
        [
            "Old\nBeta dep:a\n\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    (
        LINKS,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            Read,
            Keys(
                "<Esc>p",
                "finished the write that stopped: done.txt; pasted 2 tasks \
                 (1 task moved); relinked 2",
                (2, 0),
            ),
        ],
        [
            "Old\nBeta dep:a\n\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    // After a press on another task, with the dependent moved.
    (
        LINKS,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc>ggt",
                "finished the write that stopped: done.txt; 1 started",
                (2, 0),
            ),
            Keys("p", "pasted 2 tasks (1 task moved); relinked 4", (3, 0)),
        ],
        [
            "Old started:2026-09-29T0900Z\nAlpha id:a\n(B) 2026-09-29 \
             id:t001\nBeta dep:a\n\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    (
        LINKS,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            Keys(
                "<Esc>p",
                "finished the write that stopped: done.txt; pasted 2 tasks \
                 (1 task moved); relinked 2",
                (2, 0),
            ),
            Keys(
                "u",
                "undid: pasted 2 tasks (1 task moved); relinked 2",
                (1, 1),
            ),
            Keys("u", "undid: 2 tasks changed; unblocked 2", (0, 2)),
            Keys("<C-r>", "redid: 2 tasks changed; unblocked 2", (1, 1)),
            Keys("p", "pasted 2 tasks (1 task moved); relinked 2", (2, 0)),
        ],
        [
            "Old\nBeta dep:a\n\nAlpha id:a\n(B) 2026-09-29 id:t002\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    // Edits from outside: of the done file, above the dependent, of it.
    (
        LINKS,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 Other\n"),
            Keys(
                "<Esc>p",
                "did not finish the write that stopped: done.txt changed \
                 since; pasted 2 tasks (1 task moved); relinked 2",
                (2, 0),
            ),
        ],
        [
            "Old\nBeta dep:a\n\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            "x 2026-09-01 pri:B\nx 2026-09-01 Other\n",
        ],
    ),
    (
        LINKS,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            Write("New\nOld\nBeta\n\n"),
            Keys(
                "<Esc>p",
                "did not finish the write that stopped: todo.txt changed \
                 since; pasted 2 tasks (1 task moved); relinked 3",
                (2, 0),
            ),
        ],
        [
            "New\nOld\nBeta dep:a\n\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            DONE_LIST,
        ],
    ),
    (
        LINKS,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            Write("Old\nBeta more\n\n"),
            Keys(
                "<Esc>p",
                "did not finish the write that stopped: todo.txt changed \
                 since; pasted 2 tasks (1 task moved); a dependent of a \
                 changed since; dep:a not restored",
                (2, 0),
            ),
        ],
        [
            "Old\nBeta more\n\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            DONE_LIST,
        ],
    ),
    (
        LINKS,
        &[
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("jjdd", "unsynced", (1, 0)),
            Hold(None),
            Keys("p", "moved 1 task; relinked 2", (2, 0)),
        ],
        ["Old\nBeta dep:a\n\nAlpha id:a\n", DONE_LIST],
    ),
    // Edited from outside before the list read what it wrote.
    (
        LINKS,
        &[
            Hold(Some(&Edited)),
            Keys("jjdd", "unsynced", (1, 0)),
            Hold(None),
            Keys("p", "moved 1 task; relinked 3", (2, 0)),
        ],
        ["New\nOld\nBeta dep:a\n\nAlpha id:a\n", DONE_LIST],
    ),
    // A later press that stopped: the links follow what it found edited
    // from outside, and the dependent it archived, as its undo that
    // stopped gave it back.
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Write("New\nOld\nBeta\n\n"),
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("ggt", "unsynced", (2, 0)),
            Hold(None),
            Keys("p", "moved 1 task; relinked 4", (3, 0)),
        ],
        [
            "New\nOld started:2026-09-29T0900Z\nAlpha id:a\nBeta dep:a\n\n",
            DONE_LIST,
        ],
    ),
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Keys("ggjx", "2 done: Beta", (2, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys(":archive<CR>", TODO_HELD, (3, 0)),
            Hold(None),
            Keys(
                "<Esc><Esc>u",
                "finished the write that stopped: todo.txt; undid: archived \
                 1 task to done.txt; removed 1 blank line",
                (2, 1),
            ),
            Keys(
                "<C-r>",
                "redid: archived 1 task to done.txt; removed 1 blank line",
                (3, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (2, 1)),
            Hold(None),
            Keys(
                "u",
                "finished the write that stopped: done.txt; undid: 2 done: \
                 Beta",
                (1, 2),
            ),
            Keys("p", "moved 1 task; relinked 2", (2, 0)),
        ],
        [LINKS, DONE_LIST],
    ),
    // The files cannot be read as it left them: the links go to the lines it
    // left, also past a line added before it or after, but to none another
    // program changed since.
    (
        "Old\nBeta dep:a\nOther\nAlpha id:a\n",
        &[
            Write("New\nOld\nBeta dep:a\nOther\nAlpha id:a\n"),
            Hold(Some(&Taken)),
            Keys("jjjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Keys(
                "<Esc>p",
                "did not finish the write that stopped: done.txt changed \
                 since; pasted 2 tasks (1 task moved); relinked 3",
                (2, 0),
            ),
        ],
        [
            "New\nOld\nBeta dep:a\nOther\n\nAlpha id:a\n(B) 2026-09-29 \
             id:t001\n",
            DONE_LIST,
        ],
    ),
    (
        "Old\nBeta dep:a\nAlpha id:a\n",
        &[
            Hold(Some(&Taken)),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Write("New\nOld\nBeta\n\n"),
            Keys(
                "<Esc>p",
                "did not finish the write that stopped: todo.txt, \
                 done.txt changed since; pasted 2 tasks (1 task \
                 moved); relinked 3",
                (2, 0),
            ),
        ],
        [
            "New\nOld\nBeta dep:a\nAlpha id:a\n(B) 2026-09-29 id:t001\n\n",
            DONE_LIST,
        ],
    ),
    (
        "Old\nBeta dep:a\nAlpha id:a\n",
        &[
            Hold(Some(&Taken)),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Write("Old\nBeta q\n\n"),
            Keys(
                "<Esc>p",
                "did not finish the write that stopped: todo.txt, \
                 done.txt changed since; pasted 2 tasks (1 task moved); a \
                 dependent of a changed since; dep:a not restored",
                (2, 0),
            ),
        ],
        [
            "Old\nBeta q\nAlpha id:a\n(B) 2026-09-29 id:t001\n\n",
            DONE_LIST,
        ],
    ),
    // The undo of the cut stopped, then its redo.
    (
        LINKS,
        &[
            Keys("jjVjd", "2 tasks changed; unblocked 2", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (0, 1)),
            Hold(None),
            Keys(
                "<C-r>",
                "finished the write that stopped: done.txt; redid: 2 tasks \
                 changed; unblocked 2",
                (1, 0),
            ),
            Keys("p", "pasted 2 tasks (1 task moved); relinked 2", (2, 0)),
        ],
        [
            "Old\nBeta dep:a\n\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    (
        LINKS,
        &[
            Keys("jjVjd", "2 tasks changed; unblocked 2", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (0, 1)),
            Hold(None),
            Keys(
                "p",
                "finished the write that stopped: done.txt; pasted 2 tasks",
                (1, 0),
            ),
        ],
        [
            "Old\nBeta dep:a\nAlpha id:a\n2026-09-29 Alpha id:t001\n(B) \
             2026-09-29 id:t002\n",
            DONE_LIST,
        ],
    ),
    // What keeps the copy from the clipboard follows why it stopped, and what
    // finishes it.
    (
        TEXT,
        &[
            NoBoard,
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("dd", "unsynced; no clipboard", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys(
                "ggVjjd",
                "todo.txt was written, done.txt was not; held — the next \
                 write finishes it; no clipboard",
                (2, 0),
            ),
        ],
        ["\n\n\n", DONE_LIST],
    ),
    // Files that cannot be read leave the list and the cursor as they were,
    // and the draft kept before goes.
    (
        TEXT,
        &[
            Keys("AB<C-g>", "edit discarded — u restores", (0, 0)),
            Hold(Some(&Taken)),
            Keys("t", "held", (1, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Keys("u", "undid: 1 started", (0, 1)),
            Hold(Some(&Taken)),
            Keys("oNew<Esc>", "held", (1, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Keys("dd", "1 deleted", (2, 0)),
        ],
        [
            "\n2026-09-29 New id:t001\nAlpha id:a\nBeta dep:a\n",
            DONE_LIST,
        ],
    ),
    // The next key goes on from the line put in.
    (
        TEXT,
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Unsynced("todo.txt"))),
            Keys("jjp", "unsynced", (1, 0)),
            Hold(None),
            Keys("dd", "4 deleted", (2, 0)),
        ],
        ["Old\nAlpha id:a\nBeta dep:a\n\n", DONE_LIST],
    ),
];

// A delete that wrote a file is the last yank, with the links it cut,
// followed through what the next writes and outside edits do; one that
// wrote none leaves the yank before it.
#[test]
fn a_stopped_cut_is_the_last_yank() {
    let cuts = STOPPED_CUTS.iter().chain(stopped_undos::ROWS);
    for (row, (list, script, want)) in cuts.enumerate() {
        let dir = workdir(list);
        fs::write(dir.path().join("done.txt"), DONE_LIST)
            .unwrap_or_else(|e| panic!("{e}"));
        let board = Board::default();
        let deps = Deps {
            clipboard: Box::new(board.clone()),
            ..deps(dir.path(), config(&[]))
        };
        let mut model = started(deps);
        let row = format!("row {row}");
        if !play(&mut model, &board, script, &row) {
            continue;
        }
        let want = want.map(|f| f.as_bytes().to_vec());
        assert_eq!(files(dir.path()), want, "{row}");
    }
}

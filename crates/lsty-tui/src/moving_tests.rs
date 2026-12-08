use std::{fs, path::Path, time::SystemTime};

use lsty_core::{
    config::{Config, Filter, Hidden},
    errs::Source,
    list::SortField,
    ops::LIST_CHANGED,
    theme::Slot,
};

use crate::{
    messages::{self, Tone},
    model::Model,
    msg::Msg,
    test_util::{
        alone, click, expiry, keys, load_of, model_with, press, reload,
        screen, settled, todo_of, workdir, workdir_model,
    },
};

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
    // 34a.1, 34a.2
    ("down", "A\nB\nC\n", "J", "B\nA\nC\n", 1),
    ("up", "A\nB\nC\n", "jjK", "A\nC\nB\n", 1),
    // 34a.3: one write for a count
    ("count", "A\nB\nC\nD\n", "2J", "B\nC\nA\nD\n", 2),
    // 34a.4: as far as it goes
    ("past the end", "A\nB\nC\n", "9J", "B\nC\nA\n", 2),
    ("past the top", "A\nB\nC\n", "jj9K", "C\nA\nB\n", 0),
    // 34a.5: the ends
    ("last row", "A\nB\nC\n", "jjJ", "A\nB\nC\n", 2),
    ("first row", "A\nB\nC\n", "K", "A\nB\nC\n", 0),
    // 34a.7: a blank line stays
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

// 34a.3: one write is one undo step.
#[test]
fn a_count_move_is_one_write() {
    let dir = workdir("A\nB\nC\nD\n");
    let mut model = model_of(dir.path());
    press(&mut model, "2J");
    assert_eq!(model.hist.undo.len(), 1);
}

// 34a.5, 34a.10: nothing happens, nothing is written.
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

// 34a.6: tasks that are not shown keep their place.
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

// 34a.8: the warning of a claimed task.
#[test]
fn moving_a_claimed_task_warns() {
    let todo = "A started:2026-09-29T0800Z owner:agent1\nB\n";
    let dir = workdir(todo);
    let mut model = model_of(dir.path());
    press(&mut model, "J");
    assert_eq!(
        todo_of(dir.path()),
        "B\nA started:2026-09-29T0800Z owner:agent1\n"
    );
    let said = model.message.text().unwrap_or_default().to_owned();
    assert!(said.contains("is claimed by agent1"), "{said}");
}

// 34a.9: archive rows are not passed and cannot be moved.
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
    assert_eq!(
        model.message.text(),
        Some(messages::archived_task("Old").as_str())
    );
    assert_eq!(model.message.tone, Tone::Alert);
}

// 34a.12: a sorted view does not move, and does not write.
#[test]
fn a_sorted_view_refuses_to_move() {
    let dir = workdir("A\n(A) B\n");
    let mut model = model_of(dir.path());
    let before = modified(dir.path());
    press(&mut model, "sJ");
    assert_eq!(
        model.message.text(),
        Some("sorted by priority — press s for manual order")
    );
    press(&mut model, "K");
    press(&mut model, "sssJ");
    assert_eq!(
        model.message.text(),
        Some("sorted by done, newest first — press s for manual order")
    );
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

// 34a.13: the order of the cycle, and the file is never written.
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

// 34a.14: the cursor stays on its task.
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

// 34a.15: archive rows come after the todo rows in every sort but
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

/// `typed` after completing the last of three tasks with done tasks hidden
/// and one archived whose text reads as done: the rows, the file, and the
/// cursor on the row that is held, if the last is.
fn check_after_completing_the_last(typed: &str, rows: &str, file: &str) {
    let dir = workdir("A\nB\nC\n");
    fs::write(dir.path().join("done.txt"), RESTORED)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "Gx");
    keys(&mut model, typed);
    assert_eq!(rows_of(&model).join("|"), rows, "{typed}");
    assert_eq!(todo_of(dir.path()), file, "{typed}");
    let held = rows.ends_with('*');
    assert_eq!(
        model.rows.get(model.cursor).is_some_and(|r| r.sticky),
        held,
        "{typed}"
    );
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

const RESTORED: &str =
    "x 2026-09-28 x Fix\nx 2026-09-28 Open\nx 2026-09-28 x Pay\n";
const OTHER_FILE: &str = "A\nB\nx 2026-09-29 C\nOther\n";
const BACK_FILE: &str = "A\nB\nx 2026-09-29 C\nx 2026-09-28 x Fix\n";

/// The rows of the archived tasks that come back still done.
const RESTORES: [(&str, &str, &str); 15] = [
    (
        ":restore done:1 done:2 done:3<CR>j:replace 5 Pay<CR>k",
        "A|B|x 2026-09-28 x Fix*|Open|x 2026-09-28 Pay*",
        "A\nB\nx 2026-09-29 C\nx 2026-09-28 x Fix\nOpen\nx 2026-09-28 Pay\n",
    ),
    (
        ":restore done:1 done:2 done:3<CR>:replace 3 Fix<CR>:reopen 3<CR>jj",
        "A|B|Fix|Open|x 2026-09-28 x Pay*",
        "A\nB\nx 2026-09-29 C\nFix\nOpen\nx 2026-09-28 x Pay\n",
    ),
    (":restore done:1<CR>k", "A|B", BACK_FILE),
    (
        ":restore done:3 done:2<CR>:replace 3 Pay<CR>:reopen 3 done:1<CR>k",
        "A|B|Pay|Open",
        "A\nB\nx 2026-09-29 C\nPay\nOpen\nx 2026-09-28 x Fix\n",
    ),
    (
        ":restore done:1<CR>/A<CR>",
        "A|x 2026-09-28 x Fix*",
        BACK_FILE,
    ),
    (
        ":restore done:1<CR>:sort due<CR>",
        "A|B|x 2026-09-28 x Fix*",
        BACK_FILE,
    ),
    (
        ":restore done:1<CR>/Fix<CR>:replace 1 Other<CR>:reopen 1<CR>",
        "Other*",
        OTHER_FILE,
    ),
    (
        ":restore done:1<CR>/Fix<CR>:replace 1 Other<CR>:reopen 1<CR>j",
        "",
        OTHER_FILE,
    ),
    (
        ":restore done:1<CR>/Fix<CR>:replace 1 Other<CR>:reopen 1<CR>u<C-r>",
        "Other*",
        OTHER_FILE,
    ),
    (
        ":restore done:1<CR>/Fix<CR>:replace 1 Other<CR>:reopen 1<CR>juj",
        "x 2026-09-28 Other*",
        "A\nB\nx 2026-09-29 C\nx 2026-09-28 Other\n",
    ),
    (
        ":restore done:1<CR>:set hidden_tasks=later<CR>\
         :set hidden_tasks=done,later,archive<CR>",
        "A|B|x 2026-09-28 x Fix*",
        BACK_FILE,
    ),
    // A pinned row taken out from under the cursor leaves it among the
    // others, which stay.
    (
        ":restore done:1 done:2 done:3<CR>dd<Esc>j",
        "A|B|Open|x 2026-09-28 x Pay*",
        "A\nB\nx 2026-09-29 C\n\nOpen\nx 2026-09-28 x Pay\n",
    ),
    // So does a sort that puts the row under it apart from them.
    (
        ":restore done:1 done:2 done:3<CR>j:sort alpha<CR>j",
        "A|B|Open|x 2026-09-28 x Fix*|x 2026-09-28 x Pay*",
        "A\nB\nx 2026-09-29 C\nx 2026-09-28 x Fix\nOpen\nx 2026-09-28 x Pay\n",
    ),
    // Until the cursor leaves that row: a step off them, or back to it,
    // hides them.
    (
        ":restore done:1 done:2 done:3<CR>j:sort alpha<CR>k",
        "A|B|Open",
        "A\nB\nx 2026-09-29 C\nx 2026-09-28 x Fix\nOpen\nx 2026-09-28 x Pay\n",
    ),
    (
        ":restore done:1 done:2 done:3<CR>j:sort alpha<CR>jk",
        "A|B|Open",
        "A\nB\nx 2026-09-29 C\nx 2026-09-28 x Fix\nOpen\nx 2026-09-28 x Pay\n",
    ),
];

/// The restored row outlasts the 2 seconds of its message, a redo
/// brings it back as the restore did, and the Done switch turned on and
/// off again keeps it.
fn check_restored_outlasts_its_seconds() {
    let dir = workdir("A\n");
    fs::write(dir.path().join("done.txt"), RESTORED).unwrap();
    let mut model = hiding(dir.path(), &DONE_TOO);
    let steps = "is back as 2, still done; use :replace 2, then :reopen 2; \
                 hides when the cursor leaves it";
    let restored = format!("done:1 {steps}");
    let redone = format!("redid: 2 {steps}");
    for (typed, said) in
        [(":restore done:1<CR>", restored), ("u<C-r>", redone)]
    {
        let step = keys(&mut model, typed);
        assert_eq!(model.message.text(), Some(said.as_str()));
        model.update(expiry(&step).unwrap_or_else(|| panic!("no timer")));
        assert_eq!(rows_of(&model), ["A", "x 2026-09-28 x Fix*"]);
    }
    settled(&mut model, "<C-w>5x");
    settled(&mut model, "x");
    assert_eq!(rows_of(&model), ["A", "x 2026-09-28 x Fix*"]);
    // A row the seconds take from under the cursor, between them in the
    // view, leaves it among them where it lands.
    let dir = workdir("X Gap\nA\n");
    fs::write(dir.path().join("done.txt"), RESTORED).unwrap();
    let mut model = hiding(dir.path(), &DONE_TOO);
    keys(
        &mut model,
        ":restore done:1 done:3<CR>:sort alpha<CR>/-zz<CR>j",
    );
    let step = keys(&mut model, "a zz<CR>");
    model.update(expiry(&step).unwrap_or_else(|| panic!("no timer")));
    keys(&mut model, "zz");
    assert_eq!(
        rows_of(&model),
        ["A", "x 2026-09-28 x Fix*", "x 2026-09-28 x Pay*"]
    );
}

// 34a.16, 34a.17: sticky until the next key, or the end of what it starts.
// Archived tasks that come back still done stay while the cursor is on one of
// them, whatever keys or seconds pass, so that their next steps find them.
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
    for (typed, rows, file) in cases.into_iter().chain(RESTORES) {
        check_after_completing_the_last(typed, rows, file);
    }
    check_restored_outlasts_its_seconds();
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
    // The row `go` left is named by its id, which the message does not give
    // it again.
    let hiding = Config {
        hidden_tasks: vec![Hidden::Done],
        ..alone()
    };
    let (_dir, mut model) = workdir_model("A\nB\nC\n", hiding);
    keys(&mut model, "GxgoN<CR>");
    assert_eq!(model.message.text(), Some("3 added as id:t002: N"));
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

// 34a.18: the next action keeps the row held; the task it acts on is the one
// now under the cursor, and it is held too.
#[test]
fn the_next_action_keeps_the_row_held_and_holds_its_own() {
    let dir = workdir("A\nB\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "xx");
    assert_eq!(rows_of(&model), ["x 2026-09-29 A*", "x 2026-09-29 B*"]);
    assert_eq!(todo_of(dir.path()), "x 2026-09-29 A\nx 2026-09-29 B\n");
}

// 34a.19: a toggle, a sort, a search or a filter drops sticky tasks.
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

// 34a.20: a changed priority under a filter.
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

// 34a.21: an archived task stays among the todo rows.
#[test]
fn an_archived_task_keeps_its_place_in_manual_order() {
    let dir = workdir("A\nB\nC\n");
    let config = Config {
        auto_archive: true,
        ..alone()
    };
    let mut model = model_with(dir.path(), config);
    press(&mut model, "jx");
    assert_eq!(rows_of(&model), ["A", "x 2026-09-29 B*", "C"]);
    assert_eq!(todo_of(dir.path()), "A\n\nC\n");
    press(&mut model, "s");
    assert_eq!(rows_of(&model), ["A", "C"]);
}

// 34a.22: each task of one action is sticky.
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

// 34a.23: deleted tasks are gone at once.
#[test]
fn a_deleted_task_is_not_sticky() {
    let dir = workdir("A\nB\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "dd");
    assert_eq!(rows_of(&model), ["B"]);
    assert!(model.sticky.is_empty());
    assert_eq!(todo_of(dir.path()), "\nB\n");
}

// 34a.24: an outside change to a sticky task keeps it sticky.
#[test]
fn an_outside_change_keeps_the_task_sticky_with_its_new_text() {
    let dir = workdir("A\nB\n");
    let mut model = hiding(dir.path(), &DONE_TOO);
    press(&mut model, "x");
    fs::write(dir.path().join("todo.txt"), "x 2026-09-29 A2\nB\n")
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    assert_eq!(rows_of(&model), ["x 2026-09-29 A2*", "B"]);
}

/// A step after the keys: a write that finishes the tasks named, read on
/// a reload of the watch or on the minute's tick (which derives the list
/// again and then reads the files); a reload of a write of this text; or
/// keys pressed.
#[derive(Clone, Copy)]
enum Step {
    Reload(&'static str),
    Minute(&'static str),
    Write(&'static str),
    Keys(&'static str),
}

/// The keys, the steps, and then the rows, whether a selection is left,
/// the cursor row.
type Case = (&'static str, &'static [Step], &'static str, bool, usize);

fn land(model: &mut Model, dir: &Path, step: Step) {
    let (msg, text) = match step {
        Step::Reload(ids) => (Msg::Reload, finished(ids)),
        Step::Minute(ids) => (Msg::Minute, finished(ids)),
        Step::Write(text) => (Msg::Reload, text.to_owned()),
        Step::Keys(typed) => return drop(keys(model, typed)),
    };
    fs::write(dir.join("todo.txt"), text).unwrap_or_else(|e| panic!("{e}"));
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

// The restored rows without one of them.
const NO_FIX: Step = Step::Write("A\nB\nC\nD\nE\nOpen\nx 2026-09-28 x Pay\n");
const NO_PAY: Step = Step::Write("A\nB\nC\nD\nE\nx 2026-09-28 x Fix\nOpen\n");
const RESTORE: &str = ":restore done:1 done:2 done:3<CR>";

// 34a.24: an outside change hides at once what the view does not match,
// whatever is under way, however it arrives and however many times: not
// one row an outside change takes out of the view is sticky, a selection
// end and the cursor's row included.
#[test]
fn an_outside_change_is_never_sticky() {
    use Step::{Keys as K, Minute as M, Reload as R};
    let table: [Case; 14] = [
        ("j", &[R("B")], "A|C|D|E", false, 1),
        ("jvj", &[R("BC")], "A|D|E", false, 1),
        ("jvj", &[M("BC")], "A|D|E", false, 1),
        // Two readings apart, with a minute between them.
        ("jvj", &[R("B"), M("B"), R("BC")], "A|D|E", false, 1),
        ("jvj", &[R("B"), M("B"), M("BC")], "A|D|E", false, 1),
        // One end of the selection, its middle.
        ("jvj", &[M("C")], "A|B|D|E", true, 1),
        ("jvj", &[M("B")], "A|C|D|E", true, 1),
        ("vjj", &[M("B")], "A|C|D|E", true, 1),
        // Keys under way, a count.
        ("jd", &[M("B")], "A|C|D|E", false, 1),
        ("j3", &[M("B")], "A|C|D|E", false, 1),
        // A prompt open, a command line open over the selection.
        ("jgt", &[M("B")], "A|C|D|E", false, 1),
        ("jvj:", &[M("BC")], "A|D|E", false, 1),
        // A pinned row it takes away from under the cursor leaves the
        // cursor among the pinned rows: the other stays.
        (
            RESTORE,
            &[NO_FIX, K("<Esc>")],
            "A|B|C|D|E|Open|x 2026-09-28 x Pay*",
            false,
            5,
        ),
        (
            RESTORE,
            &[K("jj"), NO_PAY, K("<Esc>")],
            "A|B|C|D|E|x 2026-09-28 x Fix*|Open",
            false,
            6,
        ),
    ];
    for (typed, steps, rows, selecting, cursor) in table {
        let dir = workdir("A\nB\nC\nD\nE\n");
        fs::write(dir.path().join("done.txt"), RESTORED)
            .unwrap_or_else(|e| panic!("{e}"));
        let mut model = hiding(dir.path(), &DONE_TOO);
        keys(&mut model, typed);
        for step in steps {
            land(&mut model, dir.path(), *step);
        }
        let name = format!("{typed} {}", steps.len());
        assert_eq!(rows_of(&model).join("|"), rows, "{name}");
        assert_eq!(model.visual.is_some(), selecting, "{name}");
        assert_eq!(model.cursor, cursor, "{name}");
    }
}

// 34a.21: a sticky archived task keeps its place across outside writes.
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

// Duplicate lines: the cursor follows the line that was moved, by number.
#[test]
fn the_cursor_follows_the_moved_line_among_twins() {
    let dir = workdir("A\nB\nA\nC\n");
    let mut model = model_of(dir.path());
    press(&mut model, "2J");
    assert_eq!(todo_of(dir.path()), "B\nA\nA\nC\n");
    assert_eq!(model.cursor, 2);
}

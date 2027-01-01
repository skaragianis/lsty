use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

use lsty_core::{
    config::{Config, Hidden},
    errs,
    keys::Action,
    ops::LIST_CHANGED,
};
use tempfile::TempDir;

use crate::{
    Notice,
    hints::dim,
    model::Model,
    msg::Msg,
    test_util::{
        alone, cursor_text, held_lock, keys, model_of, model_with, press,
        reload, todo_of, workdir, workdir_model,
    },
};

const LIST: &str = "A\nB\nC\nD\nE\n";

fn kept(model: &Model) -> (usize, usize) {
    (model.hist.undo.len(), model.hist.redo.len())
}

// Nothing to repeat, and a sort is not a change.
#[test]
fn repeat_with_nothing_to_repeat_does_nothing() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "j.");
    assert_eq!(todo_of(dir.path()), LIST);
    assert_eq!(model.message.text(), None);
    press(&mut model, "s.");
    assert_eq!(todo_of(dir.path()), LIST);
    assert_eq!(kept(&model), (0, 0));
}

// The next task, and a count replaces the stored one.
#[test]
fn repeat_runs_the_last_change_on_the_task_under_the_cursor() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "x.");
    let day = "x 2026-09-29";
    assert_eq!(todo_of(dir.path()), format!("{day} A\n{day} B\nC\nD\nE\n"));
    press(&mut model, "3.");
    let want = format!("{day} A\n{day} B\n{day} C\n{day} D\n{day} E\n");
    assert_eq!(todo_of(dir.path()), want);
    assert_eq!(kept(&model).0, 3, "each repeat is an action to undo");
}

// The count it had, or the one a repeat that wrote typed over it.
#[test]
fn repeat_keeps_the_count_of_the_change() {
    let due = " due:2026-10-02";
    let dated = format!("A{due}\nB{due}\nC{due}\nD{due}\nE\n");
    let today = ["A", "B", "C", "D", "E"]
        .map(|t| format!("{t} due:2026-09-29\n"))
        .concat();
    let rows = [
        ("2ddj.", "\n\nC\n\n\n"),
        ("<C-x>j2.jj.", "(A) A\n(A) B\n(A) C\n(A) D\n(A) E\n"),
        ("J2.gg.", "C\nD\nB\nA\nE\n"),
        ("VjJ<Esc>gg3.gg.", "B\nD\nC\nA\nE\n"),
        ("gd2026-10-02<CR>j2.j.", &dated),
        ("gDj2.jj.", &today),
    ];
    for (typed, want) in rows {
        let dir = workdir(LIST);
        let mut model = model_of(dir.path());
        keys(&mut model, typed);
        assert_eq!(todo_of(dir.path()), want, "{typed}");
    }
}

// The text of a prompt, without opening it.
#[test]
fn repeat_runs_a_prompt_again_with_its_text() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "gd2026-10-02<CR>");
    assert_eq!(todo_of(dir.path()), "A due:2026-10-02\nB\nC\nD\nE\n");
    press(&mut model, "j.");
    assert!(model.line.is_none(), "no prompt opens");
    assert_eq!(
        todo_of(dir.path()),
        "A due:2026-10-02\nB due:2026-10-02\nC\nD\nE\n"
    );
}

// A repeat is an action of its own.
#[test]
fn undo_and_redo_are_never_repeated() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "xxu.");
    let day = "x 2026-09-29";
    assert_eq!(todo_of(dir.path()), format!("{day} A\n{day} B\nC\nD\nE\n"));
    press(&mut model, "uu");
    assert_eq!(todo_of(dir.path()), LIST);
}

// Empty stacks, and a new action empties the redo stack.
#[test]
fn nothing_to_undo_or_redo() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "u");
    assert_eq!(model.message.text(), Some("nothing to undo"));
    press(&mut model, "xu");
    assert_eq!(kept(&model), (0, 1));
    keys(&mut model, "<C-a>");
    assert_eq!(kept(&model), (1, 0));
    keys(&mut model, "<C-r>");
    assert_eq!(todo_of(dir.path()), "(D) A\nB\nC\nD\nE\n");
    // A write that only takes blank lines away, spaces or none, is no step
    // and empties redo.
    let dir = workdir("A\nB\n  \nC\n");
    let mut model = model_of(dir.path());
    for (typed, said) in [
        ("jddu:archive<CR><C-r>", "nothing to redo"),
        ("u", "nothing to undo"),
        ("ggjdd:archive<CR>u", "undid: 2 deleted"),
    ] {
        keys(&mut model, typed);
        assert_eq!(model.message.text(), Some(said), "{typed}");
        assert_eq!(todo_of(dir.path()), "A\nB\nC\n", "{typed}");
    }
}

// A busy lock keeps the record, and `:undo` its line to try again;
// the refusal of a changed line drops both.
#[test]
fn a_busy_lock_keeps_the_record_and_a_changed_line_drops_it() {
    let config = Config {
        lock_timeout: Duration::from_millis(30),
        ..alone()
    };
    let (dir, mut model) = workdir_model(LIST, config);
    press(&mut model, "x");
    let mut held = held_lock(dir.path());
    // From VISUAL too: the step did not run, so the selection stays.
    keys(&mut model, "V:<C-u>undo<CR>");
    assert_eq!(kept(&model), (1, 0));
    assert!(model.line.is_some(), "the line stays to try again");
    assert!(model.visual.is_some(), "the selection stays");
    held.release().unwrap_or_else(|e| panic!("{}", e.message()));
    fs::write(dir.path().join("todo.txt"), "x 2026-09-29 A +t\nB\n")
        .unwrap_or_else(|e| panic!("{e}"));
    keys(&mut model, "<CR>");
    assert_eq!(kept(&model), (0, 0));
    assert!(model.line.is_none(), "the line closes");
    assert_eq!(
        model.message.text(),
        Some("can't undo: the list changed — look again")
    );
}

/// A name, the keys before, the file an outside edit leaves, the key, and
/// the file after it: `None` when it refuses and writes nothing.
type OutsideEdit = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const OUTSIDE_EDITS: &[OutsideEdit] = &[
    (
        "x shift",
        "x",
        "Z\nx 2026-09-29 A\nB\nC\n",
        "u",
        Some("Z\nA\nB\nC\n"),
    ),
    (
        "x other line",
        "x",
        "x 2026-09-29 A\nB +t\nC\n",
        "u",
        Some("A\nB +t\nC\n"),
    ),
    ("x changed", "x", "x 2026-09-29 A +t\nB\nC\n", "u", None),
    ("x moved", "x", "B\nx 2026-09-29 A\nC\n", "u", None),
    (
        "x reordered elsewhere",
        "x",
        "x 2026-09-29 A\nC\nB\n",
        "u",
        None,
    ),
    ("x gone", "x", "B\nC\n", "u", None),
    (
        "x twin",
        "x",
        "x 2026-09-29 A\nx 2026-09-29 A\nB\nC\n",
        "u",
        None,
    ),
    (
        "2x one changed",
        "2x",
        "x 2026-09-29 A\nx 2026-09-29 B +t\nC\n",
        "u",
        None,
    ),
    ("J shift", "J", "Z\nB\nA\nC\n", "u", Some("Z\nA\nB\nC\n")),
    (
        "J line above changed",
        "jJ",
        "A +t\nC\nB\n",
        "u",
        Some("A +t\nB\nC\n"),
    ),
    (
        "J blank between",
        "J",
        "B\n\nA\nC\n",
        "u",
        Some("A\n\nB\nC\n"),
    ),
    ("J crossed line changed", "J", "B +t\nA\nC\n", "u", None),
    ("J crossed line gone", "J", "A\nC\n", "u", None),
    ("J line between", "J", "B\nN\nA\nC\n", "u", None),
    ("J reordered", "J", "A\nB\nC\n", "u", None),
    (
        "J past a blank that went",
        "jddjccA<Esc>ggJ",
        "A\nA\n",
        "u",
        None,
    ),
    (
        "redo J past a blank that went",
        "jddjccA<Esc>ggJu",
        "A\nA\n",
        "<C-r>",
        None,
    ),
    (
        "redo J crossed line changed",
        "Ju",
        "A\nB +t\nC\n",
        "<C-r>",
        None,
    ),
    (
        "dd neighbour changed",
        "dd",
        "\nB +t\nC\n",
        "u",
        Some("A\nB +t\nC\n"),
    ),
    (
        "dd blank between changed lines",
        "jdd",
        "A +t\n\n\nC\nZ\n",
        "u",
        Some("A +t\nB\n\nC\nZ\n"),
    ),
    ("dd slot gone", "dd", "B\nC\n", "u", Some("A\nB\nC\n")),
    ("dd reordered", "jdd", "C\n\nA\n", "u", Some("C\nB\nA\n")),
    ("dd neighbour gone", "jdd", "C\n", "u", Some("B\nC\n")),
    ("redo dd changed", "ddu", "A +t\nB\nC\n", "<C-r>", None),
    ("redo dd reordered", "ddu", "B\nA\nC\n", "<C-r>", None),
    (
        "redo p neighbour gone",
        "yypu",
        "B\nC\n",
        "<C-r>",
        Some("2026-09-29 A id:t001\nB\nC\n"),
    ),
    (
        "undo p changed",
        "yyp",
        "A\n2026-09-29 A id:t001 +t\nB\nC\n",
        "u",
        None,
    ),
    ("put back changed", "tt", "A +t\nB\nC\n", "t", None),
];

/// A list of the todo file `start` (with the done file after a `|`) after
/// the keys `first`, its todo file then edited to `edit` outside (an edit
/// that starts with `|` leaves it and adds the rest to the done file, one
/// that starts with `||` makes the rest the done file) and,
/// for `read`, read again. In the `gap` the file is put back as the keys
/// left it, not read.
fn edited_after(
    (start, first): (&str, &str),
    edit: &str,
    read: bool,
    gap: bool,
) -> (TempDir, Model) {
    let (todo, done) = start.split_once('|').unwrap_or((start, ""));
    let dir = workdir(todo);
    fs::write(dir.path().join("done.txt"), done)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut model = model_of(dir.path());
    keys(&mut model, first);
    let stood = todo_of(dir.path());
    let (file, edit) = match (edit.strip_prefix("||"), edit.strip_prefix('|'))
    {
        (Some(whole), _) => ("done.txt", whole.to_owned()),
        (None, Some(added)) => (
            "done.txt",
            fs::read_to_string(dir.path().join("done.txt"))
                .unwrap_or_default()
                + added,
        ),
        (None, None) => ("todo.txt", edit.to_owned()),
    };
    fs::write(dir.path().join(file), edit).unwrap_or_else(|e| panic!("{e}"));
    if read {
        reload(&mut model);
    }
    if gap {
        fs::write(dir.path().join("todo.txt"), stood)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    (dir, model)
}

const ABC: &str = "A\nB\nC\n";
const TWINS: &str = "A id:b\nB id:b started:2026-09-29T0700Z\nC\n";
const TWINS_STARTED: &str =
    "A started:2026-09-29T0900Z id:b\nB id:b started:2026-09-29T0700Z\nC\n";
const LINK: &str = "ccA id:b<Esc>:dep 3 on 1<CR>";
const AGAIN: &str = "ccA id:b<Esc>:dep 3 on 1<CR>u";
const UNLINK: &str = "ccA id:b<Esc>:dep 3 on 1<CR>:undep 3 on 1<CR>";
const AGAIN_UNLINK: &str = "ccA id:b<Esc>:dep 3 on 1<CR>:undep 3 on 1<CR>u";
const OLD_KEY: &str = "A id:old/key\nB\nC dep:old/key\n";
const UNLINK_OLD: &str = ":undep 3 on 1<CR>";
const AGAIN_UNLINK_OLD: &str = ":undep 3 on 1<CR>u";

/// Two tasks of one text, and one between them, that agents hold.
const HELD_TWINS: &str = "A started:2026-09-29T0700Z owner:agent2\n\
                          X\n\
                          B started:2026-09-29T0700Z owner:agent3\n\
                          Y\n\
                          A started:2026-09-29T0700Z owner:agent2\n";

/// The list, the keys, the file another writer leaves, the key, and what it
/// says.
type Retold = [&'static str; 5];

/// What an undo or a redo says again after another writer changed the file
/// (`a_retold_step_says_what_the_files_hold_now`): a `dep:` it gives back or
/// takes, whose id another writer moved since; the notice of an id several
/// lines share; a claim; a finished move, by its id.
const RETOLD: &[Retold] = &[
    [
        ABC,
        AGAIN,
        "A\nB id:b\nC\n",
        "<C-r>",
        "redid: 3 now waits for 2",
    ],
    [
        ABC,
        AGAIN,
        "A id:b\nB id:b\nC\n",
        "<C-r>",
        "redid: id:b is on 2 lines of todo.txt",
    ],
    [ABC, AGAIN, "A\nB\nC\n", "<C-r>", "redid: no task id:b"],
    [
        ABC,
        LINK,
        "A\nB id:b\nC dep:b\n",
        "u",
        "undid: 3 now waits for 2",
    ],
    [ABC, LINK, "A id:b\nB id:b\nC dep:b\n", "u", "undid: 3 C"],
    [ABC, LINK, "A\nB\nC dep:b\n", "u", "undid: 3 C"],
    [
        ABC,
        UNLINK,
        "A\nB id:b\nC\n",
        "u",
        "undid: 3 no longer waits for 2",
    ],
    [
        ABC,
        AGAIN_UNLINK,
        "A\nB id:b\nC dep:b\n",
        "<C-r>",
        "redid: 3 no longer waits for 2",
    ],
    [
        ABC,
        AGAIN_UNLINK,
        "A id:b\nB id:b\nC dep:b\n",
        "<C-r>",
        "redid: 3 C",
    ],
    [ABC, AGAIN_UNLINK, "A\nB\nC dep:b\n", "<C-r>", "redid: 3 C"],
    // by an id lsty reads but may not write, by its row as it is now
    [
        "A id:b!\nB dep:b!\n",
        ":undep 2 on 1<CR>",
        "A id:b!\nB\n",
        "u",
        "undid: 2 no longer waits for 1",
    ],
    [
        "A id:b!\nB dep:b!\n",
        ":undep 2 on 1<CR>",
        "Y\nA id:b!\nB\n",
        "u",
        "undid: 3 no longer waits for 2",
    ],
    // and by the task it finds now, or none, as an id lsty may write
    [
        OLD_KEY,
        UNLINK_OLD,
        "A\nB id:old/key\nC\n",
        "u",
        "undid: 3 no longer waits for 2",
    ],
    [
        OLD_KEY,
        UNLINK_OLD,
        "A\nB id:old/key\nC\n",
        "u<C-r>u",
        "undid: 3 no longer waits for 2",
    ],
    [
        OLD_KEY,
        UNLINK_OLD,
        "A\nB\nC\n",
        "u",
        "undid: no task id:old/key",
    ],
    [
        OLD_KEY,
        UNLINK_OLD,
        "A id:old/key\nB id:old/key\nC\n",
        "u",
        "undid: id:old/key is on 2 lines of todo.txt",
    ],
    [
        OLD_KEY,
        AGAIN_UNLINK_OLD,
        "A\nB id:old/key\nC dep:old/key\n",
        "<C-r>",
        "redid: 3 no longer waits for 2",
    ],
    [
        OLD_KEY,
        AGAIN_UNLINK_OLD,
        "A\nB\nC dep:old/key\n",
        "<C-r>",
        "redid: 3 C",
    ],
    [
        OLD_KEY,
        AGAIN_UNLINK_OLD,
        "A id:old/key\nB id:old/key\nC dep:old/key\n",
        "<C-r>",
        "redid: 3 C",
    ],
    // in the done file by its line there: `id:b!` is no name to type
    [
        "A id:b!\nB\nC dep:b!\n|x 2026-09-29 D id:b!\n",
        ":undep 3 on 1<CR>",
        "A\nB\nC\n",
        "u",
        "undid: 3 no longer waits for done:1",
    ],
    // beside one lsty may write
    [
        "A id:b!\nB id:c\nC dep:b! dep:c\nD\nE\n",
        ":undep 3 on 1,2<CR>",
        "A\nB\nC\nD id:b!\nE id:c\n",
        "u",
        "undid: 3 no longer waits for 4; 3 no longer waits for 5",
    ],
    // each of more than a few
    [
        "P1 id:p/1\nP2 id:p/2\nP3 id:p/3\nP4 id:p/4\n\
         P5 id:p/5\nP6 id:p/6\nP7 id:p/7\nP8 id:p/8\n\
         P9 id:p/9\n\
         W dep:p/1 dep:p/2 dep:p/3 dep:p/4 dep:p/5 \
         dep:p/6 dep:p/7 dep:p/8 dep:p/9\n",
        ":undep 10 on 1,2,3,4,5,6,7,8,9<CR>",
        "P1\nP2 id:p/2\nP3 id:p/3\nP4 id:p/4\n\
         P5 id:p/5\nP6 id:p/6\nP7 id:p/7\nP8 id:p/8\n\
         P9 id:p/9\nW\nZ id:p/1\n",
        "u",
        "undid: 10 no longer waits for 11; 10 no longer waits for 2; \
         10 no longer waits for 3; 10 no longer waits for 4; \
         10 no longer waits for 5; 10 no longer waits for 6; \
         10 no longer waits for 7; 10 no longer waits for 8; \
         10 no longer waits for 9",
    ],
    // the line of the task once for all it finds no task for
    [
        "A id:b!\nB id:c\nC id:d\nD id:e\nE dep:b! dep:c dep:d dep:e\n",
        ":undep 5 on 1,2,3,4<CR>u",
        "A\nB\nC id:d\nD\nE dep:b! dep:c dep:d dep:e\n",
        "<C-r>",
        "redid: 5 E; 5 no longer waits for 3",
    ],
    // and of each task that waited, also when an undo takes them off
    [
        "A id:b\nB id:c\nC\nD\n",
        ":dep 3,4 on 1,2<CR>",
        "A\nB\nC dep:b dep:c\nD dep:b dep:c\n",
        "u",
        "undid: 3 C; 4 D",
    ],
    // shared when read, the id is on 2 alone once the undo takes it off 1
    [
        ABC,
        ":dep 3 on 1<CR>",
        "A id:t001\nB id:t001\nC dep:t001\n",
        "u",
        "undid: 1 is id:t001; 3 C",
    ],
    // the notice an id several lines share is said once, as read after
    [
        TWINS,
        "2t",
        TWINS_STARTED,
        "u",
        "undid: 1 started; id:b is on 2 lines of todo.txt",
    ],
    [
        TWINS,
        "2tu",
        "A id:b\nB id:b started:2026-09-29T0700Z\nC id:b\n",
        "<C-r>",
        "redid: 1 started; id:b is on 3 lines of todo.txt",
    ],
    // a claim the redo left as it was goes unsaid
    [
        ABC,
        "ccG started:2026-09-29T0700Z owner:agent2<Esc>gt k:v<CR>u",
        "G started:2026-09-29T0700Z owner:agent2\nB\nC\n",
        "<C-r>",
        "redid: 1 tagged k:v",
    ],
    // of an id it finds no more before the notice of one the line holds
    [
        "A id:b\nB id:c\nC id:c\n",
        ":dep 3 on 1<CR>u",
        "A\nB id:c\nC id:c\n",
        "<C-r>",
        "redid: no task id:b; id:c is on 2 lines of todo.txt",
    ],
    // what a task waits for again, by the id the redo gave its blocker
    [
        ABC,
        ":dep 3 on 1<CR>u",
        ABC,
        "<C-r>",
        "redid: 1 is id:t001; 3 now waits for 1",
    ],
    // a task a finished move names is named where it is now, in a file
    // the undo left as it was
    [
        "B id:b\nA\n|x 2026-09-29 B id:b\n",
        ":reopen done:1<CR>",
        "Z\nB id:b\nA\n",
        "u",
        "undid: finished an interrupted move of 2; id:b is in todo.txt and \
         done.txt; using the todo.txt copy; hides at the next key or in 2 \
         seconds",
    ],
    // the copy the step kept is its line: gone, the undo is refused
    [
        "Z\nB id:b\nA\n|x 2026-09-29 B id:b\n",
        ":reopen done:1<CR>",
        "Z\nA\n",
        "u",
        "can't undo: the list changed — look again",
    ],
    // a copy the step wrote over with its own bytes stays out of view
    [
        "B id:b\n|x 2026-09-29 B id:b\n",
        ":set auto_archive<CR>x",
        "\n",
        "u",
        "undid: 2 done: B; id:b is in todo.txt and done.txt; using the \
         todo.txt copy",
    ],
    // found by its id after on the line the undo put back
    [
        "Z\nB id:b\nA\n|x 2026-09-29 B id:b\n",
        ":reopen done:1<CR>",
        "Z\nB id:b\nA id:b\n",
        "u",
        "undid: id:b is in todo.txt and done.txt; using the todo.txt copy; \
         id:b is on 2 lines of todo.txt; hides at the next key or in 2 \
         seconds",
    ],
    // found as well by an id lsty reads but may not write, where another
    // writer moved its line or not, and both ways; not when two lines
    // share it
    [
        "Z\nB id:b!\nA\n|x 2026-09-29 B id:b!\n",
        ":reopen done:1<CR>",
        "Y\nZ\nB id:b!\nA\n",
        "u",
        "undid: finished an interrupted move of 3; id:b! is in todo.txt and \
         done.txt; using the todo.txt copy; hides at the next key or in 2 \
         seconds",
    ],
    [
        "Z\nB id:b!\nA\n|x 2026-09-29 B id:b!\n",
        ":reopen done:1<CR>",
        "Z\nB id:b!\nA\n",
        "u",
        "undid: finished an interrupted move of 2; id:b! is in todo.txt and \
         done.txt; using the todo.txt copy; hides at the next key or in 2 \
         seconds",
    ],
    [
        "Z\nB id:b!\nA\n|x 2026-09-29 B id:b!\n",
        ":reopen done:1<CR>u",
        "Z\nB id:b!\nA\n",
        "<C-r>",
        "redid: finished an interrupted move of 2",
    ],
    [
        "Z\nB id:b!\nA\n|x 2026-09-29 B id:b!\n",
        ":reopen done:1<CR>",
        "Z\nB id:b!\nA id:b!\n",
        "u",
        "undid: id:b! is in todo.txt and done.txt; using the todo.txt copy; \
         id:b! is on 2 lines of todo.txt; hides at the next key or in 2 \
         seconds",
    ],
    // the nth line put back is the nth taken out of its text, also when a
    // line that fills a blank one comes back before the others
    [
        HELD_TWINS,
        ":set auto_archive<CR>:do 1,3,5<CR>",
        "X\nY\n\n",
        "u",
        "undid: 1 is claimed by agent2; 3 is claimed by agent3; 5 done: A; \
         3 done: B; 1 done: A; 5 is claimed by agent2",
    ],
    [
        HELD_TWINS,
        ":set auto_archive<CR>:do 1,3,5<CR>",
        "X\n\nY\n",
        "u",
        "undid: 1 done: A; 1 is claimed by agent2; 3 done: B; \
         3 is claimed by agent3; 5 done: A; 5 is claimed by agent2",
    ],
    // a stop names the blocker where its id finds it now
    [
        "B id:b\nG started:2026-09-29T0700Z\n",
        "jccG dep:b<CR>u",
        "Z\nB id:b +p\nG started:2026-09-29T0700Z\n",
        "<C-r>",
        "redid: 3 G dep:b; 3 stopped: waits for 2",
    ],
    // the first line of an id two tasks share, and whose claim it ended
    [
        "x 2026-09-28 A id:a\nB dep:a started:2026-09-29T0800Z\n",
        "xu",
        "x 2026-09-28 A id:a\nB dep:a started:2026-09-29T0800Z\nA2 id:a\n",
        "<C-r>",
        "redid: 1 reopened; 2 stopped: waits for 1; id:a is on 2 lines of todo.txt",
    ],
    [
        "Blocker id:b\nG started:2026-09-29T0700Z owner:agent2\n",
        ":dep 2 on 1<CR>u",
        "Blocker id:b\nG started:2026-09-29T0700Z owner:agent2\nB id:b\n",
        "<C-r>",
        "redid: 2 stopped: waits for 1 (was claimed by agent2); id:b is on 2 \
         lines of todo.txt",
    ],
    // the first line of a shared id, whichever line the step named
    [
        "B id:b\nC id:b\nx 2026-09-28 G dep:b started:2026-09-29T0700Z\n",
        "jjxu",
        "A id:b\nB id:b\nC id:b\nx 2026-09-28 G dep:b started:2026-09-29T0700Z\n",
        "<C-r>",
        "redid: 4 reopened; 4 stopped: waits for 1",
    ],
    // and none when no line holds the id
    [
        "B id:b\nC id:b\nx 2026-09-28 G dep:b started:2026-09-29T0700Z\n",
        "jjxu",
        "x 2026-09-28 G dep:b started:2026-09-29T0700Z\n",
        "<C-r>",
        "redid: 1 reopened; 1 stopped",
    ],
    // a claim the undo gives back, after the clause of its task
    [
        "A\nB started:2026-09-29T0700Z owner:agent3\n",
        "jx",
        "|",
        "u",
        "undid: 2 done: B; 2 is claimed by agent3",
    ],
    [
        CLAIMED,
        "3x",
        "|",
        "u",
        "undid: 1 done: A; 1 is claimed by agent2; 2 done: B; \
         2 is claimed by agent2; 3 done: C; 3 is claimed by agent3",
    ],
    // from the done line, whatever another program added after it
    [
        "A started:2026-09-29T0700Z owner:agent2\nB\n",
        ":set auto_archive<CR>x",
        "|x 2026-09-28 Z\n",
        "u",
        "undid: 1 done: A; 1 is claimed by agent2",
    ],
    // a line with an owner and no start holds no claim
    [
        "A owner:agent2\n",
        "ccA started:2026-09-29T0700Z owner:agent2<Esc>",
        "|",
        "u",
        "undid: 1 A started:2026-09-29T0700Z owner:agent2 owner:agent2; \
         1 was claimed by agent2",
    ],
    // in file order: a line that gained a claim before one that changed it
    [
        "A started:2026-09-29T0700Z owner:agent2\n\
         B started:2026-09-29T0700Z owner:agent2 owner:agent3\n",
        "Vj:untag owner:agent2<CR>",
        "|",
        "u",
        "undid: 2 tasks changed; 1 is claimed by agent2; \
         2 was claimed by agent3; 2 is claimed by agent2",
    ],
    // a done line between held ones holds none: given back an owner
    [
        DONE_BETWEEN,
        ":untag 2 owner:agent2<CR>",
        "|",
        "u",
        "undid: 2 untagged owner:agent2",
    ],
    // nor loses one
    [
        DONE_BETWEEN,
        ":untag 2 owner:agent2<CR>u",
        "|",
        "<C-r>",
        "redid: 2 untagged owner:agent2",
    ],
    // twins taken back from the done file, each from a line of its own
    [
        "A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n",
        ":set auto_archive<CR>Vjx",
        "|",
        "u",
        "undid: 2 tasks changed; 1 is claimed by agent2; \
         2 is claimed by agent2",
    ],
    // before the notice its own write finds
    [
        "A id:b\nB\n",
        "ccA started:2026-09-29T0700Z owner:agent2<Esc>",
        "A started:2026-09-29T0700Z owner:agent2 id:b\nB\nC id:b\n",
        "u",
        "undid: 1 A started:2026-09-29T0700Z owner:agent2 id:b; \
         1 was claimed by agent2; id:b is on 2 lines of todo.txt",
    ],
    // after a clause that names a task no row shows
    [
        "Ant started:2026-09-29T0700Z owner:agent2 id:a\n\
         Bee started:2026-09-29T0700Z owner:agent3\n",
        ":set auto_archive<CR>xu/Bee<CR>",
        "|",
        "<C-r>",
        "redid: line 1 done: Ant; archived to done.txt as 1; \
         1 was claimed by agent2; hides at the next key or in 2 seconds",
    ],
    // twins another writer moved down, or up, each from a line of its own
    [
        "A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         B started:2026-09-29T0700Z owner:agent3\n",
        ":set auto_archive<CR>ggVjjxu",
        "Z\nA started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         B started:2026-09-29T0700Z owner:agent3\n",
        "<C-r>",
        "redid: 3 tasks changed; 2 was claimed by agent2; \
         3 was claimed by agent2; 4 was claimed by agent3; hides at the next \
         key or in 2 seconds",
    ],
    [
        "Z\nA started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         B started:2026-09-29T0700Z owner:agent3\n",
        ":set auto_archive<CR>jVjjxu",
        "A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         B started:2026-09-29T0700Z owner:agent3\n",
        "<C-r>",
        "redid: 3 tasks changed; 1 was claimed by agent2; \
         2 was claimed by agent2; 3 was claimed by agent3; hides at the next \
         key or in 2 seconds",
    ],
    // twins another writer split, each from the line of its own number
    [
        "A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n",
        ":set auto_archive<CR>ggVjjxu",
        "A started:2026-09-29T0700Z owner:agent2\nZ\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n",
        "<C-r>",
        "redid: 3 tasks changed; 1 was claimed by agent2; \
         3 was claimed by agent2; 4 was claimed by agent2; hides at the next \
         key or in 2 seconds",
    ],
    // twins whose done lines another writer moved up, each from its own
    [
        "A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         A started:2026-09-29T0700Z owner:agent2\n\
         B0 started:2026-09-29T0700Z owner:agent2\n\
         |x 2026-09-01 old\nx 2026-09-01 old\n",
        ":set auto_archive<CR>ggVGx",
        "||x 2026-09-29 A started:2026-09-29T0700Z ended:2026-09-29T0900Z\n\
         x 2026-09-29 A started:2026-09-29T0700Z ended:2026-09-29T0900Z\n\
         x 2026-09-29 A started:2026-09-29T0700Z ended:2026-09-29T0900Z\n\
         x 2026-09-29 B0 started:2026-09-29T0700Z ended:2026-09-29T0900Z\n",
        "u",
        "undid: 4 tasks changed; 1 is claimed by agent2; \
         2 is claimed by agent2; 3 is claimed by agent2; \
         4 is claimed by agent2",
    ],
    // a task no row shows after those that are, named by its id
    [
        "Ant started:2026-09-29T0700Z owner:agent2 id:a\n\
         Bee started:2026-09-29T0700Z owner:agent2\n",
        "Vjdu/Bee<CR>",
        "|",
        "<C-r>",
        "redid: 2 tasks changed; 1 was claimed by agent2; \
         id:a was claimed by agent2",
    ],
    // in a sorted view, in the order of the rows, both ways
    [
        SORTED,
        ":sort priority<CR>:set auto_archive<CR>ggVjx",
        "|",
        "u",
        "undid: 2 tasks changed; 1 is claimed by agent2; \
         2 is claimed by agent2",
    ],
    [
        SORTED,
        ":sort priority<CR>:set auto_archive<CR>ggVjxu",
        "|",
        "<C-r>",
        "redid: 2 tasks changed; 1 was claimed by agent2; \
         2 was claimed by agent2; hides at the next key or in 2 seconds",
    ],
    // a claimed line a reopen wrote over stood throughout: its claim is as
    // it was, both ways
    [
        HELD_COPY,
        ":reopen done:1<CR>",
        "|",
        "u",
        "undid: finished an interrupted move of 1; id:c is in todo.txt and \
         done.txt; using the todo.txt copy; hides at the next key or in 2 \
         seconds",
    ],
    [
        HELD_COPY,
        ":reopen done:1<CR>u",
        "|",
        "<C-r>",
        "redid: finished an interrupted move of 1",
    ],
    // nor does a copy with no `x` that goes say the claim the task keeps,
    // but it says one of another
    [
        OPEN_COPY,
        ":reopen done:1<CR>u",
        "|",
        "<C-r>",
        "redid: finished an interrupted move of 1",
    ],
    [
        OTHERS_COPY,
        ":reopen done:1<CR>u",
        "|",
        "<C-r>",
        "redid: finished an interrupted move of 1; 2 was claimed by agent2",
    ],
    // one that went onto its copy in the done file gets its claim back, and
    // loses it again at its place in the list
    [
        ON_COPY,
        ":set auto_archive<CR>x",
        "|",
        "u",
        "undid: 2 done: C; 2 is claimed by agent1; id:c is in todo.txt and \
         done.txt; using the todo.txt copy; hides at the next key or in 2 \
         seconds",
    ],
    [
        ON_COPY,
        ":set auto_archive<CR>xu",
        "|",
        "<C-r>",
        "redid: 2 done: C; archived to done.txt as 1; finished an \
         interrupted move of 1; 2 was claimed by agent1; hides at the next \
         key or in 2 seconds",
    ],
    // a done line with no `x` written in place keeps its claim, both ways
    [
        HELD_DONE,
        ":id done:1 k<CR>",
        "|",
        "u",
        "undid: 2 is now id:k (was id:old/k); hides at the next key or in \
         2 seconds",
    ],
    [
        HELD_DONE,
        ":id done:1 k<CR>u",
        "|",
        "<C-r>",
        "redid: 2 is now id:k (was id:old/k); hides at the next key or in \
         2 seconds",
    ],
    // one a task goes onto: a claim they share is said once, of the task
    [
        OPEN_COPY,
        ":set auto_archive<CR>xu",
        "|",
        "<C-r>",
        "redid: 2 done: C; archived to done.txt as 1; finished an \
         interrupted move of 1; 2 was claimed by agent1; hides at the next \
         key or in 2 seconds",
    ],
    // another's is said too, by the row the line had
    [
        LOWER_COPY,
        ":archive<CR>u",
        "|",
        "<C-r>",
        "redid: archived 1 task to done.txt; finished an interrupted move \
         of 1; 2 was claimed by agent2; hides at the next key or in \
         2 seconds",
    ],
    // one they share is not said of a task that was done before either
    [
        DONE_COPY,
        ":archive<CR>u",
        "|",
        "<C-r>",
        "redid: archived 1 task to done.txt; finished an interrupted move \
         of 1; hides at the next key or in 2 seconds",
    ],
    // the copy's claim goes on in the line kept; another's ends
    [
        DONE_COPY,
        "xu",
        "|",
        "<C-r>",
        "redid: finished an interrupted move of 1; 1 reopened; back to agent1",
    ],
    [
        DONE_COPY,
        ":reopen done:1<CR>u",
        "|",
        "<C-r>",
        "redid: finished an interrupted move of 1; 1 reopened; back to agent1",
    ],
    [
        DONE_OTHERS,
        "xu",
        "|",
        "<C-r>",
        "redid: finished an interrupted move of 1; 1 reopened; \
         back to agent1; 2 was claimed by agent2",
    ],
    // a done line an undo puts back on a blank line says none
    [
        DONE_COPY,
        "x",
        "|",
        "u",
        "undid: finished an interrupted move of 1; 1 reopened; id:c is in \
         todo.txt and done.txt; using the todo.txt copy; hides at the \
         next key or in 2 seconds",
    ],
];

/// A task an agent holds, and the copy of it a move of today left.
const ON_COPY: &str = "C id:c started:2026-09-29T0800Z owner:agent1\n\
                       |x 2026-09-29 C id:c\n";

/// The same with a copy of another day.
const HELD_COPY: &str = "C id:c started:2026-09-29T0800Z owner:agent1\n\
                         |x 2026-09-28 C id:c\n";

/// The same with a copy that has no `x`.
const OPEN_COPY: &str = "C id:c started:2026-09-29T0800Z owner:agent1\n\
                         |C id:c started:2026-09-29T0800Z owner:agent1\n";

/// A task an agent holds, and a line of another's with no `x` in the done
/// file.
const HELD_DONE: &str = "T started:2026-09-29T0800Z owner:agent1\n\
                         |D id:old/k started:2026-09-29T0800Z owner:agent2\n";

/// A done task over its copy that has no `x`, and a task an agent holds.
const DONE_COPY: &str = "x 2026-09-29 C id:c started:2026-09-29T0800Z \
                         owner:agent1\nT started:2026-09-29T0800Z \
                         owner:agent2\n\
                         |C id:c started:2026-09-29T0800Z owner:agent1\n";

/// The same with a copy another agent holds, below another line.
const LOWER_COPY: &str = "x 2026-09-29 C id:c\n\
                          T started:2026-09-29T0800Z owner:agent1\n\
                          |E\nC id:c started:2026-09-29T0800Z \
                          owner:agent2\n";

/// A done task over a copy another agent holds.
const DONE_OTHERS: &str = "x 2026-09-29 C id:c started:2026-09-29T0800Z \
                           owner:agent1\n\
                           |C id:c started:2026-09-29T0800Z owner:agent2\n";

/// A task an agent holds over a copy another agent holds.
const OTHERS_COPY: &str = "C id:c started:2026-09-29T0800Z owner:agent1\n\
                           |C id:c started:2026-09-29T0800Z owner:agent2\n";

/// Two tasks an agent holds, the second first by priority.
const SORTED: &str = "B started:2026-09-29T0700Z owner:agent2\n\
                      (A) A started:2026-09-29T0700Z owner:agent2\n";

/// A done line an agent held, between two open lines it holds.
const DONE_BETWEEN: &str = "A started:2026-09-29T0700Z owner:agent2
x 2026-09-28 B started:2026-09-29T0700Z owner:agent2
C started:2026-09-29T0700Z owner:agent2
";

/// Three tasks two agents hold.
const CLAIMED: &str = "A started:2026-09-29T0700Z owner:agent2\n\
                       B started:2026-09-29T0700Z owner:agent2\n\
                       C started:2026-09-29T0700Z owner:agent3\n";

/// An undo or a redo says nothing of its step that is no longer true. A
/// `dep:` it gives back or takes names the task the id finds now in the
/// list that holds the `dep:`, and none it finds no single task for: one
/// it gives back says what an edit says of that id instead, one it takes
/// off the waiting line, as an undo of an edit. A shared id's notice is
/// said as the files hold it after, once; a claim only when the write
/// changed it; a task each clause names, by its place now; a finished move
/// only while its id finds one task.
#[test]
fn a_retold_step_says_what_the_files_hold_now() {
    for &[start, first, edit, key, said] in RETOLD {
        let (_dir, mut model) =
            edited_after((start, first), edit, false, false);
        keys(&mut model, key);
        assert_eq!(model.message.text(), Some(said), "{first} {edit:?}");
    }
}

/// A dim put-back in the gap kept its `steps` and its window: once its
/// lines are read back, `t` is lit and writes.
fn lights_when_read(
    model: &mut Model,
    dir: &Path,
    steps: Option<(usize, usize)>,
    name: &str,
) {
    let Some(steps) = steps else {
        return;
    };
    assert_eq!(kept(model), steps, "{name}: step kept");
    let on_disk = todo_of(dir);
    reload(model);
    assert!(
        !dim(model.answers()(Action::ToggleStart)),
        "{name}: lit again"
    );
    keys(model, "t");
    assert_ne!(todo_of(dir), on_disk, "{name}: wrote");
    assert_eq!(
        model.message.text(),
        Some(errs::Notice::PutBack.words()),
        "{name}"
    );
}

// An undo or redo, or the `t` that puts claims back, that writes on a line
// goes through a shift and refuses anything else, whether the reading has
// drawn it or not; a refused undo or redo drops its step. Once drawn, the
// hint of `t` is dim, and it writes nothing though the lines stand again on
// disk, keeping its step: read back, it lights and writes. One that puts a
// line back always writes, its neighbours only saying where.
#[test]
fn an_outside_edit_under_an_undo_or_redo() {
    for (name, first, edit, key, want) in OUTSIDE_EDITS {
        // A refused undo or redo drops its step; the put-back keeps it.
        let (action, refusal, dropped) = match *key {
            "u" => {
                (Action::Undo, format!("can't undo: {LIST_CHANGED}"), (1, 0))
            }
            "t" => (Action::ToggleStart, LIST_CHANGED.to_owned(), (0, 0)),
            _ => (Action::Redo, format!("can't redo: {LIST_CHANGED}"), (0, 1)),
        };
        for read in [false, true] {
            let name = format!("{name}, read {read}");
            // Dim, `t` writes nothing though its lines stand again on disk.
            let gap = read && want.is_none() && *key == "t";
            let (dir, mut model) = edited_after((ABC, first), edit, read, gap);
            let hint = model.answers()(action);
            assert_eq!(dim(hint), gap, "{name}: {hint:?}");
            let on_disk = todo_of(dir.path());
            let (undo, redo) = kept(&model);
            let steps = gap.then_some((undo, redo));
            keys(&mut model, key);
            assert_eq!(
                todo_of(dir.path()),
                want.unwrap_or(&on_disk),
                "{name}"
            );
            let said = model.message.text().unwrap_or_default();
            assert_eq!(said == refusal, want.is_none(), "{name}: {said}");
            let left = (undo - dropped.0, redo - dropped.1);
            let held = want.is_some() || kept(&model) == left;
            assert!(held, "{name}: step dropped");
            if want.is_none() && !read {
                let shown = model.snap.todo().to_bytes();
                assert_eq!(shown, todo_of(dir.path()).as_bytes(), "{name}");
            }
            lights_when_read(&mut model, dir.path(), steps, &name);
        }
    }
}

// An undo or redo that would put back an id now on another line says so at
// each press and keeps its step: once the id is free, it lands.
#[test]
fn a_step_whose_id_is_on_another_line_lands_once_it_is_free() {
    for (first, edit, key, way) in [
        ("ccA id:a<Esc>dd", "\nB\nC id:a\n", "u", "undo"),
        ("ccA id:a<Esc>u", "A\nB id:a\nC\n", "<C-r>", "redo"),
    ] {
        let said = format!("can't {way}: {LIST_CHANGED} — id:a is now on 2");
        for read in [false, true] {
            let (dir, mut model) =
                edited_after((ABC, first), edit, read, false);
            let steps = kept(&model);
            for _ in 0..2 {
                keys(&mut model, key);
                assert_eq!(model.message.text(), Some(&*said));
                assert_eq!(kept(&model), steps, "{way}: step kept");
                assert_eq!(todo_of(dir.path()), edit, "{way}");
                assert_eq!(model.snap.todo().to_bytes(), edit.as_bytes());
            }
            let free = edit.replace(" id:a", "");
            fs::write(dir.path().join("todo.txt"), free)
                .unwrap_or_else(|e| panic!("{e}"));
            keys(&mut model, key);
            assert_eq!(todo_of(dir.path()), "A id:a\nB\nC\n", "{way}");
        }
    }
}

// An undo on a big file is a check and one write.
#[test]
#[ignore = "timing, run by hand"]
fn undo_of_a_big_file_is_quick() {
    let lines = "task\n".repeat(10_000);
    let dir = workdir(&lines);
    let mut model = model_of(dir.path());
    press(&mut model, "x");
    let start = Instant::now();
    press(&mut model, "u");
    eprintln!("undo of 10000 lines: {:?}", start.elapsed());
    assert_eq!(todo_of(dir.path()), lines);
}

/// Tasks that differ, so that every line is its own.
fn numbered(count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        let line = format!("Task {i} +p{} id:i{i}\n", i % 7);
        out.push_str(&line);
    }
    out
}

#[test]
fn undo_puts_back_a_selection_that_was_done_or_deleted() {
    let lines = numbered(300);
    for seq in ["ggVGx", "ggVGd"] {
        let dir = workdir(&lines);
        let mut model = model_of(dir.path());
        press(&mut model, seq);
        assert_ne!(todo_of(dir.path()), lines, "{seq}");
        press(&mut model, "u");
        assert_eq!(todo_of(dir.path()), lines, "{seq}");
        keys(&mut model, "<C-r>");
        assert_ne!(todo_of(dir.path()), lines, "{seq}");
    }
}

// A bulk change and its undo take time in proportion to the lines.
#[test]
#[ignore = "timing, run by hand"]
fn bulk_changes_and_their_undos_grow_with_the_lines() {
    for (seq, count) in [
        ("ggVGx", 20_000),
        ("ggVGd", 20_000),
        ("ggVGx", 40_000),
        ("ggVGd", 40_000),
    ] {
        let dir = workdir(numbered(count));
        let mut model = model_of(dir.path());
        let start = Instant::now();
        press(&mut model, seq);
        let did = start.elapsed();
        let start = Instant::now();
        press(&mut model, "u");
        eprintln!("{count} lines: {seq} {did:?}, u {:?}", start.elapsed());
    }
}

// An outside edit that hides a long run of rows below the cursor is read
// in time in proportion to the rows.
#[test]
#[ignore = "timing, run by hand"]
fn an_outside_edit_hiding_many_rows_is_read_in_proportion_to_the_rows() {
    let task = |n: usize, done: &str| format!("{done}T{n}\n");
    let list: String = (0..40_000).map(|n| task(n, "")).collect();
    let dir = workdir(&list);
    let config = Config {
        hidden_tasks: vec![Hidden::Done],
        ..alone()
    };
    let mut model = model_with(dir.path(), config);
    keys(&mut model, "G");
    let after: String = (0..40_000)
        .map(|n| task(n, if n < 20_000 { "" } else { "x 2026-12-03 " }))
        .collect();
    fs::write(dir.path().join("todo.txt"), after)
        .unwrap_or_else(|e| panic!("{e}"));
    model.update(Msg::Notice(Notice::Changed));
    let start = Instant::now();
    reload(&mut model);
    eprintln!("read of 20000 hidden rows: {:?}", start.elapsed());
    assert_eq!(cursor_text(&model), "T19999");
}

/// A name, a file, the keys typed on it, the text under the cursor.
type Row<'a> = (&'a str, &'a str, &'a str, &'a str);

/// Types the keys of each row on its file and checks the cursor.
fn lands_on(rows: &[Row<'_>]) {
    for &(name, file, typed, want) in rows {
        let dir = workdir(file);
        let mut model = model_of(dir.path());
        keys(&mut model, typed);
        assert_eq!(cursor_text(&model), want, "{name}");
    }
}

// After an undo or a redo the cursor is on the lines the action was
// about: the first row of lines that appeared, else the nearest row left
// below the line removed, else the topmost row changed. A changed task
// that a search would hide stays listed, so it counts.
#[test]
fn undo_and_redo_put_the_cursor_on_the_changed_task() {
    let done = "x 2026-09-29";
    // The view sorted is the file backwards: `A` is the topmost row and the
    // last line.
    let backwards = "D\nC\nB\nA\n";
    lands_on(&[
        ("undo of a delete", LIST, "jjddu", "C"),
        ("redo of a delete", LIST, "jjddu<C-r>", "D"),
        ("undo of the last row", LIST, "Gddu", "E"),
        ("redo of the last row", LIST, "Gddu<C-r>", "D"),
        ("undo of a count", LIST, "j2ddu", "B"),
        ("redo of a count", LIST, "j2ddu<C-r>", "D"),
        ("undo of a selection", LIST, "jVjdu", "B"),
        ("undo of a done", LIST, "jjxGu", "C"),
        ("redo of a done", LIST, "jjxGu<C-r>", &format!("{done} C")),
        ("undo of several", LIST, "jVjjxGu", "B"),
        (
            "redo of several",
            LIST,
            "jVjjxGu<C-r>",
            &format!("{done} B"),
        ),
        ("undo of a priority", LIST, "jj<C-a>Gu", "C"),
        ("undo of an add", LIST, "jjoN<CR>Gu", "D"),
        (
            "redo of an add",
            LIST,
            "jjoN<CR>Gu<C-r>",
            "2026-09-29 N id:t001",
        ),
        (
            "undo of several, the view's topmost",
            backwards,
            ":sort alpha<CR>ggVjxGu",
            "A",
        ),
        ("undo outside the search", LIST, "jjdd/D<CR>u", "C"),
    ]);
}

// Lines that a write makes beside the action's own (a dependent's `dep:`,
// a paste's relink, the occurrence a `do` spawns) never take the cursor,
// and an action that is only a `dep:` edit still does,
// by undo or by redo, in file order or sorted, with or without a search.
#[test]
fn side_effects_never_take_the_cursor_on_undo_or_redo() {
    let dep = "B dep:a\nA id:a\nC\nD\n";
    let link = "A id:a\nB dep:a\nC\n";
    let arch = "B dep:a\nx 2026-09-29 A id:a\nC\nD\n";
    let archived = "x 2026-09-29 A id:a";
    let pay = "M\nPay rec:1w due:2026-09-30\nZ\n";
    let (open, shut) = ("Pay rec:1w due:2026-09-30", "x 2026-09-29 ");
    let shut = &format!("{shut}{open}");
    lands_on(&[
        ("delete with a dependent", dep, "jdd", "C"),
        ("undo of it", dep, "jddGu", "A id:a"),
        ("redo of it", dep, "jddGu<C-r>", "C"),
        ("undo with a search", dep, "jdd/D<CR>u", "A id:a"),
        ("redo with a search", dep, "jdd/D<CR>u<C-r>", "D"),
        ("undo of a dep edit alone", dep, "gTdep:<CR>Gu", "B dep:a"),
        ("redo of it", dep, "gTdep:<CR>Gu<C-r>", "B"),
        ("undo of a paste with a dependent", link, "ddjpu", "C"),
        ("redo of it", link, "ddjpu<C-r>", "A id:a"),
        ("undo of the delete before it", link, "ddjpuu", "A id:a"),
        ("undo of an archive", arch, "j:archive<CR>u", archived),
        ("redo of it", arch, "j:archive<CR>u<C-r>", archived),
        ("undo of a done that spawns", pay, "jxu", open),
        ("redo of it", pay, "jxugg<C-r>", shut),
        ("redo of it from the end", pay, "jxuG<C-r>", shut),
        ("undo of it, sorted", pay, ":sort alpha<CR>jxu", open),
        ("redo of it, sorted", pay, ":sort alpha<CR>jxugg<C-r>", shut),
        (
            "undo with auto_archive",
            pay,
            ":set auto_archive<CR>jxu",
            open,
        ),
        (
            "redo with auto_archive",
            pay,
            ":set auto_archive<CR>jxuG<C-r>",
            shut,
        ),
    ]);
}

// The id granted to the task a `dep:` points at is a side effect, and
// the id is made up, so only the start of the line is known.
#[test]
fn a_dep_typed_in_keeps_the_cursor_on_its_task_through_undo_and_redo() {
    let dir = workdir("Alpha\nBravo\nCharlie\nDelta\nEcho\n");
    let mut model = model_of(dir.path());
    keys(&mut model, "jjjA dep:Alp<Tab><CR>u");
    assert_eq!(cursor_text(&model), "Delta");
    keys(&mut model, "G<C-r>");
    assert!(cursor_text(&model).starts_with("Delta dep:"));
}

// The cursor stays on the task the action is about, or goes on to the row
// after a completion; the lines it changes beside it never take it.
#[test]
fn side_effects_never_take_the_cursor_on_the_forward_action() {
    let both = "B dep:a\nA id:a\nC dep:a\nD\n";
    let pay = "M\nPay rec:1w due:2026-09-30\nZ\n";
    lands_on(&[
        ("delete a prerequisite", both, "jdd", "C"),
        ("done a prerequisite", both, "jx", "C dep:a"),
        ("recurring done", pay, "jx", "Z"),
    ]);
}

// After a completion the cursor is on the row that followed the last task
// acted on, wherever the task went; on the last row it stays on the task.
// A reopening, and a command naming another row, leave the cursor where it
// is.
#[test]
fn completing_moves_the_cursor_to_the_next_task() {
    let done = "x 2026-09-29";
    let pay = "A\nPay rec:1w due:2026-09-30\nZ\n";
    let rows: &[Row<'_>] = &[
        ("done shown", LIST, "jx", "C"),
        ("done hidden", LIST, "jx", "C"),
        ("auto-archive", LIST, "jx", "C"),
        ("auto-archive, archive shown", LIST, "jx", "C"),
        ("sorted away", LIST, ":sort alpha<CR>jx", "C"),
        ("the last row", LIST, "Gx", &format!("{done} E")),
        ("the last row, hidden", LIST, "Gx", &format!("{done} E")),
        ("the only row", "A\n", "x", &format!("{done} A")),
        ("the last row, archived", LIST, "Gx", &format!("{done} E")),
        (
            "the last row, archive shown",
            LIST,
            "Gx",
            &format!("{done} E"),
        ),
        ("a repeat", LIST, "x.", "C"),
        ("a stop", "A\nB started:2026-09-29T0900Z\nC\n", "jt", "B"),
        ("a won't do", LIST, "jT", "C"),
        ("a recurring task", pay, "jx", "Z"),
        ("a reopened task", "A\nx 2026-09-28 B\nC\n", "jx", "B"),
        (
            "reopened tasks",
            "A\nx 2026-09-28 B\nx 2026-09-28 C\n",
            "jVjx",
            "B",
        ),
        ("a count", LIST, "j2x", "D"),
        ("a selection", LIST, "jVjx", "D"),
        ("a selection upwards", LIST, "jjVkx", "D"),
        ("do with a number", LIST, "j:do 4<CR>", "B"),
        ("do two others", LIST, "j:do 2 4<CR>", "C"),
        ("do without a number", LIST, "j:do<CR>", "B"),
        ("done without a number", LIST, "j:done<CR>", "B"),
        ("undo", LIST, "jxu", "B"),
    ];
    for &(name, file, typed, want) in rows {
        let config = Config {
            auto_archive: name.contains("archive"),
            hidden_tasks: [
                (!name.contains("shown")).then_some(Hidden::Archive),
                name.contains("hidden").then_some(Hidden::Done),
            ]
            .into_iter()
            .flatten()
            .collect(),
            ..alone()
        };
        let (_dir, mut model) = workdir_model(file, config);
        keys(&mut model, typed);
        assert_eq!(cursor_text(&model), want, "{name}");
    }
}

// While a task is kept in view, a command naming other rows leaves the
// cursor on its row.
#[test]
fn a_command_on_other_rows_keeps_the_cursor_while_they_stay_in_view() {
    let pair = "x 2026-09-28 A\nB\nx 2026-09-28 C\nD\n";
    let both = [Hidden::Archive, Hidden::Done];
    let rows = [
        (LIST, "j:do 4<CR>", &both[..], "B"),
        (LIST, "j:do 4 5<CR>", &both, "B"),
        (LIST, "j:do 1<CR>", &both, "B"),
        (LIST, "G:do 4 5<CR>", &both, "x 2026-09-29 E"),
        (LIST, "G:do 4 5<CR>", &both[..0], "x 2026-09-29 E"),
        (pair, "jj:archive<CR>", &both[..1], "x 2026-09-28 C"),
    ];
    for auto_archive in [true, false] {
        for (file, typed, hidden, want) in rows {
            let config = Config {
                auto_archive,
                hidden_tasks: hidden.to_vec(),
                ..alone()
            };
            let (_dir, mut model) = workdir_model(file, config);
            keys(&mut model, typed);
            assert_eq!(cursor_text(&model), want, "{typed} {auto_archive}");
        }
    }
}

#[test]
fn the_id_of_a_twin_is_changed_in_the_field_and_undone() {
    // An id on two lines names no task, so the field lets it change; undo
    // makes the line its twin again, and redo changes it.
    let list = "Buy id:k\nCall id:k\n";
    let (dir, mut model) = workdir_model(list, alone());
    keys(&mut model, "A<End>m<CR>");
    assert_eq!(todo_of(dir.path()), "Buy id:km\nCall id:k\n");
    press(&mut model, "u");
    assert_eq!(todo_of(dir.path()), list);
    keys(&mut model, "<C-r>");
    assert_eq!(todo_of(dir.path()), "Buy id:km\nCall id:k\n");
}

/// What follows `T` and the number of each of `n` rows, the keys pressed
/// over them, then the undo or redo key, and how what it says ends.
type Walk = (
    &'static str,
    fn(usize) -> String,
    &'static str,
    fn(usize) -> String,
);

/// Steps that say a clause or two per row, each told again: a claim of each
/// row a redo takes, from rows it takes out or keeps, or an undo gives back
/// or changes (`claimed::changed`), and what each row now waits for an undo
/// gives back (`relinked`).
const WALKS: &[Walk] = &[
    (
        " started:2026-12-01T1000Z owner:agent2",
        |_| "VGdu".to_owned(),
        "<C-r>",
        |n| format!("; {n} was claimed by agent2"),
    ),
    (
        "",
        |n| {
            let rows: Vec<String> = (2..=n).map(|i| i.to_string()).collect();
            format!(":dep {} on 1<CR>", rows.join(","))
        },
        "u",
        |n| format!("; {n} now waits for 1"),
    ),
    (
        " started:2026-12-01T1000Z owner:agent2",
        |_| "VGtu".to_owned(),
        "<C-r>",
        |n| format!("; {n} was claimed by agent2"),
    ),
    (
        " started:2026-12-01T1000Z owner:agent2",
        |_| "VGx".to_owned(),
        "u",
        |n| format!("; {n} is claimed by agent2"),
    ),
    // every odd row agent3's after agent2's: two notes each, in order
    (
        " started:2026-12-01T1000Z owner:agent2",
        |n| {
            let odd: Vec<String> =
                (1..=n).step_by(2).map(|i| i.to_string()).collect();
            format!(
                ":tag {} owner:agent3<CR>ggVG:untag owner:agent2<CR>",
                odd.join(",")
            )
        },
        "u",
        |n| {
            let note = |i: usize| match i % 2 {
                1 => format!(
                    "; {i} was claimed by agent3; {i} is claimed by agent2"
                ),
                _ => format!("; {i} is claimed by agent2"),
            };
            (1..=n).map(note).collect()
        },
    ),
];

/// How many lines the undo or redo of `walk` walks over `n` rows, having
/// checked what it says.
fn walked_by((row, first, key, ends): Walk, n: usize) -> usize {
    let rows: Vec<String> = (1..=n).map(|i| format!("T{i}{row}\n")).collect();
    let (_dir, mut model) = workdir_model(&rows.concat(), alone());
    keys(&mut model, &first(n));
    crate::track::WALKED.set(0);
    keys(&mut model, key);
    let said = model.message.text().unwrap_or_default();
    assert!(said.ends_with(&ends(n)), "{key} over {n}: {said}");
    crate::track::WALKED.get()
}

/// An undo or a redo follows the lines of the files once, however many
/// clauses of its step it tells again: four times the rows walk about four
/// times the lines, not sixteen.
#[test]
fn a_retold_step_walks_the_files_once() {
    for &walk in WALKS {
        let (small, large) = (walked_by(walk, 25), walked_by(walk, 100));
        assert!(large < 5 * small, "{}: {small} lines, then {large}", walk.2);
    }
}

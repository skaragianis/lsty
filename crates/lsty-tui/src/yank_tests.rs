use std::{fs, path::Path};

use lsty_core::{config::Config, keys::Mode};

use crate::{
    Deps,
    model::Model,
    msg::Cmd,
    test_util::{
        Board, alone, deps, each_key, held_lock, keys, press, reload, started,
        todo_of, workdir,
    },
    yank::Given,
};

mod refused;

use refused::REFUSED_EDITS;

fn model_with(dir: &Path, board: &Board) -> Model {
    model_of(dir, board, alone())
}

/// A model that shows the archive too, and archives what it finishes.
fn model_with_archive(dir: &Path, board: &Board) -> Model {
    let config = Config {
        hidden_tasks: Vec::new(),
        auto_archive: true,
        ..alone()
    };
    model_of(dir, board, config)
}

fn model_of(dir: &Path, board: &Board, config: Config) -> Model {
    let deps = Deps {
        clipboard: Box::new(board.clone()),
        ..deps(dir, config)
    };
    started(deps)
}

const SAMPLE: &str = "(A) Call client +work\nBuy milk +home\nPlan trip\n";

fn copy(text: &str) -> Vec<Cmd> {
    vec![Cmd::Copy(text.as_bytes().to_vec())]
}

#[test]
fn a_yank_asks_the_terminal_to_copy_the_lines() {
    let rows: [(&str, &str, &str); 4] = [
        ("yy", "(A) Call client +work", "yanked 1 task"),
        (
            "2yy",
            "(A) Call client +work\nBuy milk +home",
            "yanked 2 tasks",
        ),
        (
            "2Y",
            "(A) Call client +work\nBuy milk +home",
            "yanked 2 tasks",
        ),
        ("9yy", SAMPLE.trim_end(), "yanked 3 tasks"),
    ];
    for (keys, text, message) in rows {
        let dir = workdir(SAMPLE);
        let mut model = model_with(dir.path(), &Board::default());
        assert_eq!(press(&mut model, keys), copy(text), "{keys}");
        assert_eq!(model.message.text(), Some(message), "{keys}");
    }
}

// The change that `.` repeats copies too.
#[test]
fn repeating_a_delete_copies_the_next_task() {
    let dir = workdir(SAMPLE);
    let mut model = model_with(dir.path(), &Board::default());
    press(&mut model, "dd");
    assert_eq!(press(&mut model, "."), copy("Buy milk +home"));
}

#[test]
fn a_yank_writes_nothing_and_is_not_an_undo_step() {
    for yank in ["y", "Y"] {
        let dir = workdir(SAMPLE);
        let mut model = model_with(dir.path(), &Board::default());
        press(&mut model, &format!("vj{yank}"));
        assert_eq!(model.mode(), Mode::Normal, "{yank}");
        assert_eq!(todo_of(dir.path()), SAMPLE, "{yank}");
        assert!(model.hist.undo.is_empty(), "{yank}");
        assert_eq!(model.message.text(), Some("yanked 2 tasks"), "{yank}");
    }
}

/// A yanked archive row pastes a copy, whatever todo lines share its
/// text: here a twin that an outside write removes before the paste. Its
/// twin in the todo file, yanked, is no move while it is still there.
#[test]
fn an_archive_row_can_be_yanked() {
    let twin = "A\nx 2026-09-01 Old\n";
    for (todo, yank, now) in [
        ("A\n", "jyy", "A\n"),
        (twin, "Gyy", "A\n"),
        (twin, "jyy", twin),
    ] {
        let dir = workdir(todo);
        let done = dir.path().join("done.txt");
        fs::write(&done, "x 2026-09-01 Old\n")
            .unwrap_or_else(|e| panic!("{e}"));
        let board = Board::default();
        let mut model = model_with_archive(dir.path(), &board);
        let copied = press(&mut model, yank);
        assert_eq!(copied, copy("x 2026-09-01 Old"), "{todo:?} {yank}");
        board.take(&copied);
        fs::write(dir.path().join("todo.txt"), now)
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut model);
        keys(&mut model, "ggp");
        let pasted = now.replacen('\n', "\n2026-09-29 Old id:t001\n", 1);
        assert_eq!(todo_of(dir.path()), pasted, "{todo:?} {yank}");
        let archive = fs::read_to_string(&done).unwrap_or_default();
        assert_eq!(archive, "x 2026-09-01 Old\n", "{todo:?} {yank}");
        assert_eq!(model.message.text(), Some("pasted 1 task"), "{yank}");
    }
}

// 34.x with 43: a delete yanks what it deletes
#[test]
fn a_delete_yanks_the_lines_before_they_are_blanked() {
    for (keys, text) in [
        ("dd", "(A) Call client +work"),
        ("vjd", "(A) Call client +work\nBuy milk +home"),
    ] {
        let dir = workdir(SAMPLE);
        let mut model = model_with(dir.path(), &Board::default());
        assert_eq!(press(&mut model, keys), copy(text), "{keys}");
    }
}

#[test]
fn a_refused_delete_yanks_nothing_and_keeps_the_last_yank() {
    let dir = workdir("A\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let board = Board::default();
    let mut model = model_with_archive(dir.path(), &board);
    board.take(&press(&mut model, "yy"));
    press(&mut model, "j");
    assert_eq!(press(&mut model, "dd"), Vec::new());
    keys(&mut model, "kp");
    assert_eq!(todo_of(dir.path()), "A\n2026-09-29 A id:t001\n");
}

#[test]
fn a_refused_paste_writes_nothing() {
    let dir = workdir("A\nX marks a line far too long to name id:a id:b\nB\n");
    let board = Board::default();
    let mut model = model_with(dir.path(), &board);
    press(&mut model, "p");
    assert_eq!(model.message.text(), Some("nothing to paste"));
    board.set(" \n\t ");
    press(&mut model, "p");
    assert_eq!(model.message.text(), Some("nothing to paste"));
    board.take(&press(&mut model, "jdd"));
    let cut = todo_of(dir.path());
    // named by the start of its words: the row it would take is the one
    // of B now
    keys(&mut model, "kp");
    let said = "X marks a line far too \u{2026} already has id:a \u{2014} a task has one id";
    assert_eq!(model.message.text(), Some(said));
    assert_eq!(todo_of(dir.path()), cut);
}

#[test]
fn an_unreadable_clipboard_pastes_the_last_yank() {
    let dir = workdir("A\nB\n");
    let mut model = model_with(dir.path(), &Board::default());
    keys(&mut model, "2yyjp");
    let said = model.message.text().unwrap_or_default().to_owned();
    assert!(
        said.ends_with(
            "; clipboard not readable \u{2014} pasted the last yank"
        ),
        "{said}"
    );
    assert_eq!(
        todo_of(dir.path()),
        "A\nB\n2026-09-29 A id:t001\n2026-09-29 B id:t002\n"
    );
}

/// A dep that a line names twice, past the eighth, is lost once.
#[test]
fn a_dep_named_twice_among_many_is_lost_once() {
    let many = "B dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:a dep:a";
    assert_eq!(
        crate::yank::lost_deps(many.as_bytes(), b"B dep:b", |_| true),
        [b"c", b"d", b"e", b"f", b"g", b"h", b"i", b"a"].map(|d| d.to_vec())
    );
}

/// The writes of another program, each to the todo file and the done
/// file, the todo file after the paste, and what the paste says about the
/// dependent, whether a reading drew the last write or not.
type OutsideEdit = (
    &'static [(&'static str, Option<&'static str>)],
    &'static str,
    &'static str,
);

const CHANGED: &str = "a dependent of a changed since; dep:a not restored";
const GONE: &str = "a dependent of a is gone";
const MOVED_GONE: &str = "moved 1 task; a dependent of a is gone";
const MOVED_CHANGED: &str =
    "moved 1 task; a dependent of a changed since; dep:a not restored";
const RELINKED: &str = "moved 1 task; relinked 1";

const OUTSIDE_EDITS: &[OutsideEdit] = &[
    (
        &[("\nB\nC +x\n", None)],
        "\nB dep:a\nC +x\nA id:a\n",
        "relinked 1",
    ),
    (
        &[("\nB\nC\nZ\n", None)],
        "\nB dep:a\nC\nZ\nA id:a\n",
        "relinked 1",
    ),
    (
        &[("X\nY\n\nB\nC\n", None)],
        "X\nY\n\nB dep:a\nC\nA id:a\n",
        "relinked 3",
    ),
    (
        &[("\nB\nC\n", Some(""))],
        "\nB dep:a\nC\nA id:a\n",
        "relinked 1",
    ),
    (&[("\nB +x\n", None)], "\nB +x\nA id:a\n", CHANGED),
    (&[("\nB +x\nC\n", None)], "\nB +x\nC\nA id:a\n", CHANGED),
    (
        &[("\nB dep:a\nC\n", None)],
        "\nB dep:a\nC\nA id:a\n",
        CHANGED,
    ),
    (&[("\nC\nB\n", None)], "\nC\nB\nA id:a\n", CHANGED),
    (&[("\nC\nB +x\n", None)], "\nC\nB +x\nA id:a\n", CHANGED),
    (
        &[("\nC\nB dep:a\n", None)],
        "\nC\nB dep:a\nA id:a\n",
        CHANGED,
    ),
    (&[("\nB\nB\nC\n", None)], "\nB\nB\nC\nA id:a\n", CHANGED),
    (&[("\nC\n", None)], "\nC\nA id:a\n", GONE),
    (&[("C\n", None)], "C\nA id:a\n", GONE),
    (&[("\n", None)], "\nA id:a\n", GONE),
    (&[("", None)], "A id:a\n", GONE),
    (&[("\n\nC\n", None)], "\n\nC\nA id:a\n", GONE),
    (&[("\n \nC\n", None)], "\n \nC\nA id:a\n", GONE),
    (&[("\n\t\nC\n", None)], "\n\t\nC\nA id:a\n", GONE),
    (&[("\n\n\nC\n", None)], "\n\n\nC\nA id:a\n", GONE),
    (&[("\nC\n\n", None)], "\nC\n\nA id:a\n", GONE),
    (&[("C\n\n\n", None)], "C\n\n\nA id:a\n", GONE),
    (&[("\nC\n", Some(""))], "\nC\nA id:a\n", GONE),
    (&[("\n# note\nC\n", None)], "\n# note\nC\nA id:a\n", CHANGED),
    (&[("\nZ\nC\n", None)], "\nZ\nC\nA id:a\n", CHANGED),
    (&[("Z\nB +x\nC\n", None)], "Z\nB +x\nC\nA id:a\n", CHANGED),
    (&[("X\nC\n", None)], "X\nC\nA id:a\n", CHANGED),
    (&[("\nC +x\n", None)], "\nC +x\nA id:a\n", CHANGED),
    (&[("\n\nZ\nC\n", None)], "\n\nZ\nC\nA id:a\n", CHANGED),
    (&[("\nZ\n\nC\n", None)], "\nZ\n\nC\nA id:a\n", CHANGED),
    (&[("\n \nZ\nC\n", None)], "\n \nZ\nC\nA id:a\n", CHANGED),
    (&[("\n\nZ\n", None)], "\n\nZ\nA id:a\n", CHANGED),
    (&[("\nC\nZ\n", None)], "\nC\nZ\nA id:a\n", CHANGED),
    (&[("Z\n\nC\n", None)], "Z\n\nC\nA id:a\n", CHANGED),
    (
        &[("\nC\n", Some("x 2026-09-01 Old\nx 2026-09-02 B\n"))],
        "\nC\nA id:a\n",
        CHANGED,
    ),
    (
        &[("\nC\n", Some("x 2026-09-01 Old\nx 2026-09-02 New\n"))],
        "\nC\nA id:a\n",
        CHANGED,
    ),
    // taken out, then put back as the delete left it
    (
        &[("\nC\n", None), ("\nB\nC\n", None)],
        "\nB\nC\nA id:a\n",
        CHANGED,
    ),
];

/// The keys pressed before each write after the first and after the writes,
/// and the writes. Another program copies at each newline of the keys after.
type Keyed = (&'static str, &'static str, OutsideEdit);

/// Rows of [`OUTSIDE_EDITS`] with keys pressed after the cut, before each
/// write after the first (after a newline), and after the writes, and the
/// whole message: the dependent the list blanked is gone, changed since
/// when a write added a task, back after an undo whatever the writes did,
/// and gone again after its redo.
const BLANKED_EDITS: &[Keyed] = &[
    (
        ":del 1<CR>",
        "",
        (&[("\n\n", None)], "\n\nA id:a\n", MOVED_GONE),
    ),
    (
        ":del 1<CR>",
        "u",
        (&[("\n\n", None)], "\nB dep:a\nA id:a\n", RELINKED),
    ),
    (
        ":del 1<CR>",
        "",
        (&[("\n\nC\nZ\n", None)], "\n\nC\nZ\nA id:a\n", MOVED_CHANGED),
    ),
    (
        ":del 1<CR>",
        "u",
        (
            &[("\n\nC\nZ\n", None)],
            "\nB dep:a\nC\nZ\nA id:a\n",
            RELINKED,
        ),
    ),
    (
        ":del 1<CR>",
        "u",
        (&[("\n\n\nC\n", None)], "\nB dep:a\n\nC\nA id:a\n", RELINKED),
    ),
    (
        ":del 1<CR>",
        "u",
        (&[("\nC\n", None)], "\nB dep:a\nC\nA id:a\n", RELINKED),
    ),
    (
        ":del 1<CR>",
        "u",
        (&[("\nZ\nC\n", None)], "\nB dep:a\nZ\nC\nA id:a\n", RELINKED),
    ),
    (
        ":del 1<CR>",
        "uu",
        (
            &[("\n\nC\nZ\n", None)],
            "A id:a\nB dep:a\nC\nZ\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    (
        ":del 1<CR>",
        "u<C-r>",
        (&[("\n\nC\nZ\n", None)], "\n\nC\nZ\nA id:a\n", MOVED_GONE),
    ),
    (
        ":del 1<CR>",
        "u<C-r>u",
        (&[("\nC\n", None)], "\nB dep:a\nC\nA id:a\n", RELINKED),
    ),
    // gone when the undo of a later write gives back another line with its
    // text, which stood while it was out
    (
        ":del 1<CR>",
        "u:del 2<CR>:del 1<CR>u",
        (&[("B\n\nC\n", None)], "B\n\nC\nA id:a\n", MOVED_GONE),
    ),
    // nor back when a write moves another line with its text
    (
        ":del 1<CR>",
        "u:del 2<CR>ggJ",
        (&[("B\n\nC\n", None)], "\nC\nB\nA id:a\n", MOVED_GONE),
    ),
    // back on its own line of the two the undo writes with its text, also
    // when a write puts them back out of order
    (
        ":del 1<CR>\nu:del 1,2<CR>",
        "u",
        (
            &[("B\n\nC\n", None), ("B\n\nC\n", None)],
            "B\nB\nB dep:a\nC\nA id:a\n",
            "moved 1 task; relinked 3",
        ),
    ),
    (
        ":del 1<CR>",
        "u:del 1,2<CR>u",
        (
            &[("B\n\nC\n", None)],
            "B\nB dep:a\nC\nA id:a\n",
            "moved 1 task; relinked 2",
        ),
    ),
    // brought back by another write than the undo of the one that took it
    // out, it may be the dependent or not: reopened, done or won't do, or
    // restored, the files then written again as they stand
    ("", "xGx", (&[], "\n\nC\nB\nA id:a\n", MOVED_CHANGED)),
    ("", "TGx", (&[], "\n\nC\nB\nA id:a\n", MOVED_CHANGED)),
    // also with longer lines whose text comes first
    (
        "",
        "ggxGVkkkx",
        (
            &[(
                "\nB\nC\n",
                Some("x 2026-09-01 Ad\nx 2026-09-01 Ag\nx 2026-09-01 As\n"),
            )],
            "\n\nC\nAd\nAg\nAs\nB\nA id:a\n",
            MOVED_CHANGED,
        ),
    ),
    // the undo of the write that may have brought it back takes that back,
    // its redo does it again; of two such writes, the undo of the first
    ("", "xGxu", (&[], "\n\nC\nA id:a\n", MOVED_GONE)),
    ("", "xGxu<C-r>", (&[], "\n\nC\nB\nA id:a\n", MOVED_CHANGED)),
    (
        "",
        "xGxggA<BS>B<CR>u",
        (&[], "\n\nC\nB\nA id:a\n", MOVED_CHANGED),
    ),
    (
        "",
        "xGxggA<BS>B<CR>uu",
        (&[], "\n\nC\nA id:a\n", MOVED_GONE),
    ),
    // so when the second took the first's line out again
    ("", "xGxggjxuu", (&[], "\n\nC\nA id:a\n", MOVED_GONE)),
    // nothing waits once the cut is undone, though a paste undone before
    // it unlinked the dependent and the line was yanked since
    (
        "Pyyuu",
        "",
        (
            &[("A id:a\nB dep:a\nB dep:a\nC\n", None)],
            "A id:a\nB dep:a\nB dep:a\nC\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    (
        "Pdduuu",
        "",
        (
            &[("A id:a\nB dep:a\nB dep:a\nC\n", None)],
            "A id:a\nB dep:a\nB dep:a\nC\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    (
        "Pyyu",
        "uggjA<BS><BS><BS><BS><BS><BS><CR>",
        (
            &[("\nB\nC\nZ\n", None)],
            "A id:a\nB\nC\nZ\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    // the redo of the cut or the undo of its paste finds the dependent
    // that a twin or a word, come and gone, had lost
    (
        "",
        "u<C-r>",
        (
            &[("\nB\nB\nC\n", None), ("\nB\nC\n", None)],
            "\nB dep:a\nC\nA id:a\n",
            RELINKED,
        ),
    ),
    (
        "P",
        "u",
        (
            &[
                ("\nA id:a\nB dep:a\nB dep:a\nC\n", None),
                ("\nA id:a\nB dep:a\nC\n", None),
            ],
            "\nB dep:a\nC\nA id:a\n",
            RELINKED,
        ),
    ),
    (
        "",
        "u<C-r>",
        (
            &[("\nB +x\nC\n", None), ("\nB\nC\n", None)],
            "\nB dep:a\nC\nA id:a\n",
            RELINKED,
        ),
    ),
    (
        "ujjA<BS>B dep:a<CR>ggdd",
        "u<C-r>",
        (
            &[("\nB\nB\nB\n", None), ("\nB\nB\n", None)],
            "\nB dep:a\nB dep:a\nA id:a\n",
            "moved 1 task; relinked 1, 2",
        ),
    ),
    // nothing waits either where an outside edit lost the dependent: not
    // once the cut is undone, whichever write took the link last
    (
        "",
        "u",
        (
            &[("\nB\nB\nC\n", None), ("\nB\nC\n", None)],
            "A id:a\nB dep:a\nC\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    (
        "Pyyu",
        "u",
        (
            &[("\nB\nB\nC\n", None), ("\nB\nC\n", None)],
            "A id:a\nB dep:a\nC\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    (
        "Pggpggyyuu",
        "u",
        (
            &[("\nB\nB\nC\n", None), ("\nB\nC\n", None)],
            "A id:a\nB dep:a\nC\n2026-09-29 A id:t002\n",
            "pasted 1 task",
        ),
    ),
    (
        "Gpdd",
        "u",
        (
            &[("\nB\nB\nC\n\n", None), ("\nB\nC\n\n", None)],
            "\nB dep:a\nC\nA id:a\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    // nor once its paste is redone
    (
        "Pyyu",
        "<C-r>",
        (
            &[("\nB\nB\nC\n", None), ("\nB\nC\n", None)],
            "\nA id:a\nB dep:a\nC\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    // a copy's dependent is found by the id it had and by the copy's
    (
        "GoA id:a<CR><Esc>pyyuu",
        "u<C-r>",
        (
            &[("\nB\nB\nC\n", None), ("\nB\nC\n", None)],
            "\nB dep:t001\nC\n2026-09-29 A id:t001\n",
            RELINKED,
        ),
    ),
    (
        "\nGp",
        "u",
        (
            &[
                ("\nB\nC\nA id:a\n", None),
                (
                    "\nB dep:t001\nB dep:t001\nC\nA id:a\n\
                     2026-09-29 A id:t001\n",
                    None,
                ),
                ("\nB dep:t001\nC\nA id:a\n2026-09-29 A id:t001\n", None),
            ],
            "\nB dep:t002\nC\nA id:a\n2026-09-29 A id:t002\n",
            "pasted 1 task; relinked 1",
        ),
    ),
    // of two cuts of one line, the undo of the last leaves nothing waiting
    // of what a paste took from both, and its redo finds only its own
    (
        "\n:del 3<CR>Gpyyuu",
        "",
        (
            &[
                ("\nB\nC dep:a\nA id:a\n", None),
                ("\nB\nC dep:a\nA id:a\n", None),
            ],
            "\nB\nC dep:a\nA id:a\n2026-09-29 A id:t001\n",
            "pasted 1 task",
        ),
    ),
    (
        "\n:del 3<CR>",
        "u<C-r>u",
        (
            &[
                ("\nB\nB dep:a\nA id:a\n", None),
                ("\nB\nB\nB\n\n", None),
                ("\nB\nB\n\n", None),
            ],
            "\nB\nB dep:a\nA id:a\n2026-09-29 A id:t001\n",
            "pasted 1 task; a dependent of a changed since; dep:a not restored",
        ),
    ),
    // one that stands again, though the undo that would say so was refused,
    // is no longer out
    (
        "ggx",
        "uu<C-r>",
        (
            &[("\nB\nC\n", Some("x 2026-09-01 Old\n"))],
            "\nB dep:a\nC\nA id:a\n",
            RELINKED,
        ),
    ),
    // one gone stays gone when the undone paste put back its twin, which
    // is found though a twin came and went; one out then may be back
    (
        "",
        "ujjA<BS>B dep:a<CR>ggdd:del 1<CR>Gpu",
        (
            &[],
            "\n\nB dep:a\nA id:a\n",
            "moved 1 task; relinked 1; a dependent of a is gone",
        ),
    ),
    (
        "ujjA<BS>B dep:a<CR>ggdd:del 1<CR>Gp",
        "u",
        (
            &[
                ("\n\nB dep:a\nB dep:a\nA id:a\n", None),
                ("\n\nB dep:a\nA id:a\n", None),
            ],
            "\n\nB dep:a\nA id:a\n",
            "moved 1 task; relinked 1; a dependent of a changed since; dep:a not restored",
        ),
    ),
    // and its own undo finds it still
    (
        "ujjA<BS>B dep:a<CR>ggdd:del 1<CR>Gp",
        "uu",
        (
            &[
                ("\n\nB dep:a\nB dep:a\nA id:a\n", None),
                ("\n\nB dep:a\nA id:a\n", None),
            ],
            "\nB dep:a\nB dep:a\nA id:a\n",
            "moved 1 task; relinked 1, 2",
        ),
    ),
    // not that of a later write, undone and redone, that a refused undo
    // then dropped
    (
        "\nggjjA<BS><CR>ggxGkkxGkvjxu<C-r>ggjvjx",
        "uuu",
        (
            &[
                ("\nB\nC\nBq\nY\n", Some("x 2026-09-02 B\nx 2026-09-03 Z\n")),
                ("\n\nC\n\n\nB\nB\n", Some("\n\n\nx 2026-09-29 B\n")),
            ],
            "\n\nC\n\n\nB\nA id:a\n",
            MOVED_CHANGED,
        ),
    ),
    // not what another program did meanwhile
    (
        "\nxGx",
        "u",
        (
            &[("\nB\nC\n", None), ("\n\nC\nB\nZ\n", None)],
            "\n\nC\nZ\nA id:a\n",
            MOVED_CHANGED,
        ),
    ),
    (
        "\nGx",
        "",
        (
            &[
                ("\n\nC\n", Some("x 2026-09-01 Old\nB\n")),
                ("\n\nC\nB\n", Some("x 2026-09-01 Old\n")),
            ],
            "\n\nC\nB\nA id:a\n",
            MOVED_CHANGED,
        ),
    ),
];

/// Types `text`, with the clipboard written as each key asks.
fn type_keys(model: &mut Model, board: &Board, text: &str) {
    each_key(model, text, |cmds| board.take(&cmds));
}

/// Types `text`, where another program copies at each newline.
fn type_after(model: &mut Model, board: &Board, text: &str) {
    for (n, keys) in text.split('\n').enumerate() {
        if n > 0 {
            board.set("Other");
        }
        type_keys(model, board, keys);
    }
}

/// The list, the keys of the cut, and rows as in [`BLANKED_EDITS`], whose
/// last keys paste: what a paste says of the dependents it did not put back.
type Counted = (&'static str, &'static str, &'static [Keyed]);

const CHANGED_ALL: &str = "\nB +x\nC +x\nD +x\nE\n";
const CHANGED_PASTED: &str = "\nB +x\nC +x\nD +x\nE\nA id:a\n";

const COUNTED_EDITS: &[Counted] = &[
    (
        "A id:a\nB dep:a\nC dep:a\nD dep:a\nE\n",
        "dd",
        &[
            (
                "",
                "Gp",
                (
                    &[(CHANGED_ALL, None)],
                    CHANGED_PASTED,
                    "moved 1 task; 3 dependents of a changed since; \
                     dep:a not restored",
                ),
            ),
            (
                "",
                "Gp",
                (
                    &[("\nE\n", None)],
                    "\nE\nA id:a\n",
                    "moved 1 task; 3 dependents of a are gone",
                ),
            ),
            (
                "",
                "Gp",
                (
                    &[("\nB\nE\n", None)],
                    "\nB dep:a\nE\nA id:a\n",
                    "moved 1 task; relinked 1; 2 dependents of a are gone",
                ),
            ),
            (
                "",
                ":append 1 +x<CR>:append 2 +x<CR>:append 3 +x<CR>Gp",
                (
                    &[],
                    CHANGED_PASTED,
                    "moved 1 task; 1, 2, 3 changed since; dep:a not restored",
                ),
            ),
            // said in the order of the rows, not of the cut
            (
                "",
                "ggjK:append 1 +x<CR>:append 2 +x<CR>Gp",
                (
                    &[],
                    "\nC +x\nB +x\nD dep:a\nE\nA id:a\n",
                    "moved 1 task; relinked 3; 1, 2 changed since; \
                     dep:a not restored",
                ),
            ),
            (
                ":append 2 +x<CR>",
                "Gp",
                (
                    &[("\nB\nC +x\nE\n", None)],
                    "\nB dep:a\nC +x\nE\nA id:a\n",
                    "moved 1 task; relinked 1; a dependent of a is gone; \
                     2 changed since; dep:a not restored",
                ),
            ),
            (
                "",
                ":append 1 +x<CR>Gp",
                (
                    &[("\nB\nC\nD +y\nE\n", None)],
                    "\nB +x\nC dep:a\nD +y\nE\nA id:a\n",
                    "moved 1 task; relinked 2; a dependent of a changed since; \
                     1 changed since; dep:a not restored",
                ),
            ),
        ],
    ),
    // by the rows of a sort, which are not in the order of the file
    (
        "A id:a\n(C) B dep:a\n(A) C dep:a\n",
        "sdd",
        &[
            (
                "",
                "Gp",
                (
                    &[],
                    "\n(C) B dep:a\n(A) C dep:a\nA id:a\n",
                    "moved 1 task; relinked 1, 2",
                ),
            ),
            (
                "",
                ":append 1,2 +x<CR>Gp",
                (
                    &[],
                    "\n(C) B +x\n(A) C +x\nA id:a\n",
                    "moved 1 task; 1, 2 changed since; dep:a not restored",
                ),
            ),
        ],
    ),
    (
        "A id:a\nP id:p\nB dep:a\nC dep:a\nD dep:p\nE\n",
        "Vjd",
        &[(
            "",
            "Gp",
            (
                &[("\n\nB +x\nC +x\nD +x\nE\n", None)],
                "\n\nB +x\nC +x\nD +x\nE\nA id:a\nP id:p\n",
                "moved 2 tasks; 2 dependents of a changed since; \
                     dep:a not restored; a dependent of p changed since; \
                     dep:p not restored",
            ),
        )],
    ),
    (
        "A id:a\nA id:a\nB dep:a\nC dep:a\nE\n",
        "Vjd",
        &[(
            "",
            "Gp",
            (
                &[("\n\nB +x\nC +x\nE\n", None)],
                "\n\nB +x\nC +x\nE\nA id:a\n2026-09-29 A id:t001\n",
                "pasted 2 tasks (1 task moved); 2 dependents of a changed since; \
                     dep:a not restored",
            ),
        )],
    ),
    // cut again after one of two was linked again: each once, by row, put
    // back too when it has the words an older cut left it
    (
        "2026-09-29 A id:a\nB dep:a\nC dep:a\nE\n",
        "dd",
        &[
            // a copy whose redo is refused, its dependent given by hand the
            // link of the copy before it
            (
                "Go2026-09-29 A id:a<CR><Esc>GpuGpu",
                "<C-r>GoX id:t001<CR><Esc>ggjA dep:t001<CR>Gp",
                (
                    &[("\nBq\nC\nE\n2026-09-29 A id:a\n", None)],
                    "\nBq\nC dep:t001\nE\n2026-09-29 A id:a\n\
                     2026-09-29 X id:t001\n2026-09-29 A id:t002\n",
                    "moved 1 task; a dependent of t002 changed since; \
                     dep:t002 not restored",
                ),
            ),
            (
                "",
                "GoA id:a<CR><Esc>:append 1 dep:a<CR>:del 4<CR>\
                 :append 1 +x<CR>:append 2 +x<CR>Gp",
                (
                    &[],
                    "\nB +x\nC +x\nE\n\n2026-09-29 A id:a\n",
                    "moved 1 task; 1, 2 changed since; dep:a not restored",
                ),
            ),
            (
                "GoA id:a<CR><Esc>:append 1 dep:a<CR>:del 4<CR>",
                "Gp",
                (
                    &[("\nE\n\n", None)],
                    "\nE\n\n2026-09-29 A id:a\n",
                    "moved 1 task; 2 dependents of a are gone",
                ),
            ),
            // the dependents change rows between the cuts: each is relinked
            // by the words of the cut it went through
            (
                "",
                ":append 1 +x<CR>:append 2 +x<CR>GoA id:a<CR><Esc>\
                 :append 1 dep:a<CR>:append 2 dep:a<CR>ggJ:del 4<CR>\
                 ggA<BS><BS><BS><CR><Esc>jA<BS><BS><BS><CR><Esc>Gp",
                (
                    &[],
                    "\nC dep:a\nB dep:a\nE\n\n2026-09-29 A id:a\n",
                    "moved 1 task; relinked 1, 2",
                ),
            ),
        ],
    ),
    (
        "2026-09-29 A id:a\nB dep:a\nE\n",
        "dd",
        &[
            (
                "",
                ":append 1 +x<CR>GoA id:a<CR><Esc>:append 1 dep:a<CR>\
                 :del 3<CR>ggA<BS><BS><BS><CR><Esc>Gp",
                (
                    &[],
                    "\nB dep:a\nE\n\n2026-09-29 A id:a\n",
                    "moved 1 task; relinked 1",
                ),
            ),
            // cut three times, back to the words of the first
            (
                "",
                ":append 1 +x<CR>GoA id:a<CR><Esc>:append 1 dep:a<CR>\
                 :del 3<CR>:append 1 +y<CR>GoA id:a<CR><Esc>\
                 :append 1 dep:a<CR>:del 3<CR>\
                 ggA<BS><BS><BS><BS><BS><BS><CR><Esc>Gp",
                (
                    &[],
                    "\nB dep:a\nE\n\n\n2026-09-29 A id:a\n",
                    "moved 1 task; relinked 1",
                ),
            ),
        ],
    ),
    // the redo of the key that gave the link back closes a loop another
    // program wrote: it goes, and what the cut left off does not
    (
        "2026-09-29 A id:a\nH id:h dep:a\nE\n",
        "dd",
        &[(
            "GoA id:a<CR><Esc>:append 1 dep:a<CR>u",
            "<C-r>:del 3<CR>Gp",
            (
                &[("\nH id:h\nE\nA id:a dep:h\n", None)],
                "\nH id:h dep:a\nE\n\n2026-09-29 A id:a\n",
                "moved 1 task; relinked 1",
            ),
        )],
    ),
    // cut again and lost by an outside edit: a redo of the later cut finds
    // the line for that cut, not for the one it took the link from
    (
        "2026-09-29 A id:a\nB dep:a\nE\n",
        "dd",
        &[(
            "GoA id:a<CR><Esc>:append 1 dep:a<CR>:del 3<CR>u\n",
            "<C-r>Gp",
            (
                &[
                    ("\nZ\nE\n2026-09-29 A id:a\n", None),
                    ("\nB dep:a\nE\n2026-09-29 A id:a\n", None),
                ],
                "\nB dep:a\nE\n\n2026-09-29 A id:a\n",
                "moved 1 task; relinked 1",
            ),
        )],
    ),
    // an undone cut gives no words to the next
    (
        "2026-09-29 A id:a\nB dep:a\nE\n",
        "dd",
        &[(
            "",
            "u:append 2 +x<CR>:del 1<CR>ggA<BS><BS><BS><CR><Esc>Gp",
            (
                &[],
                "\nB\nE\n2026-09-29 A id:a\n",
                "moved 1 task; 1 changed since; dep:a not restored",
            ),
        )],
    ),
    // an undo that takes the id from a line that stays cuts nothing
    (
        "2026-09-29 A\nB\nE\n",
        ":dep 2 on 1<CR>ggyy",
        &[(
            "",
            "uGp",
            (
                &[],
                "2026-09-29 A\nB\nE\n2026-09-29 A id:t001\n",
                "moved 1 task",
            ),
        )],
    ),
    // twins cut in two steps, each with a dependent of its own
    (
        "2026-09-29 A id:a\n2026-09-29 Q id:a\nB dep:a\nD\nE\n",
        "Vjy",
        &[(
            "",
            ":del 2<CR>:del 1<CR>GoQ id:a<CR><Esc>:append 2 dep:a<CR>\
             :del 4<CR>:append 1 +x<CR>:append 2 +x<CR>Gp",
            (
                &[],
                "\n\nB +x\nD +x\nE\n\n2026-09-29 A id:a\n\
                 2026-09-29 Q id:t001\n",
                "pasted 2 tasks (1 task moved); 1, 2 changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // a yanked line that changed before the delete is still the task its
    // dependents wait for, and a link the person took off since stays off
    (
        "A id:a\nB id:b\nH dep:a dep:b\nI dep:a dep:b\nD\n",
        "gg2yy",
        &[
            (
                "",
                ":append 1 +z<CR>:del 1,2<CR>Gp",
                (
                    &[],
                    "\n\nH dep:a dep:b\nI dep:a dep:b\nD\nA id:a\nB id:b\n",
                    "moved 2 tasks; relinked 1, 2",
                ),
            ),
            (
                "",
                ":append 2 +z<CR>:del 1,2<CR>Gp",
                (
                    &[],
                    "\n\nH dep:a dep:b\nI dep:a dep:b\nD\nA id:a\nB id:b\n",
                    "moved 2 tasks; relinked 1, 2",
                ),
            ),
            (
                "",
                ":append 1 +z<CR>:del 1,2<CR>GoA id:a<CR><Esc>\
                 gggtdep:a<CR>gTdep:a<CR>Gp",
                (
                    &[],
                    "\n\nH dep:b\nI dep:t001 dep:b\nD\n2026-09-29 A id:a\n\
                     2026-09-29 A id:t001\nB id:b\n",
                    "pasted 2 tasks (1 task moved); relinked 1, 2",
                ),
            ),
        ],
    ),
    (
        "A id:a\nH dep:a\nD\n",
        "ggyy",
        &[(
            "",
            ":append 1 +z<CR>:del 1<CR>Gp",
            (&[], "\nH dep:a\nD\nA id:a\n", "moved 1 task; relinked 1"),
        )],
    ),
    // an id after a tab
    (
        "A\tid:a\nH dep:a\nD\n",
        "dd",
        &[(
            "",
            "Gp",
            (&[], "\nH dep:a\nD\nA\tid:a\n", "moved 1 task; relinked 1"),
        )],
    ),
    // an older cut is followed too when it changed a line that waited on
    // what the refused one cut
    (
        "A id:a\nC id:c dep:a\nH dep:a dep:c\nD\n",
        "ggdd",
        &[(
            "ggdd",
            "uuGp",
            (
                &[("\n\nH dep:c\nD\n", None)],
                "\n\nH dep:c\nD\nC id:c\nA id:a\n",
                "moved 2 tasks; a dependent of c changed since; \
                 dep:c not restored; 2 dependents of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // a link typed back and taken off again is the person's, wherever it
    // stands among others
    (
        "2026-09-29 A id:a\nB dep:a\nC id:c\nD id:d\n",
        "dd",
        &[(
            "",
            "Go2026-09-29 A id:a<CR><Esc>ggA dep:d dep:c dep:a<CR>\
             A<BS><BS><BS><BS><BS><BS><CR>Gp",
            (
                &[],
                "\nB dep:d dep:c\nC id:c\nD id:d\n2026-09-29 A id:a\n\
                 2026-09-29 A id:t001\n",
                "pasted 1 task",
            ),
        )],
    ),
    // two lines of one id: the first is the one that moves
    (
        "A id:a\nB id:a\nH dep:a\nD\n",
        "gg2yy",
        &[(
            "",
            ":append 1 +z<CR>:del 1,2<CR>Gp",
            (
                &[],
                "\n\nH dep:a\nD\nA id:a\n2026-09-29 B id:t001\n",
                "pasted 2 tasks (1 task moved); relinked 1",
            ),
        )],
    ),
    // a refused undo yanks its lines with their dependents, where another
    // program left those, whatever was yanked before
    (
        "A id:a\nB id:b\nH dep:a dep:b\nI dep:a dep:b\nD\n",
        "",
        &[
            (
                "ggyy:del 1,2<CR>",
                "uGp",
                (
                    &[("\n\nHq\nI\nD\n", None)],
                    "\n\nHq\nI dep:a dep:b\nD\nA id:a\nB id:b\n",
                    "moved 2 tasks; relinked 2; a dependent of a changed since; \
                     dep:a not restored; \
                     a dependent of b changed since; dep:b not restored",
                ),
            ),
            (
                ":del 1,2<CR>",
                "uGp",
                (
                    &[("\nHq\nI\nD\n", None)],
                    "\nHq\nI dep:a dep:b\nD\nA id:a\nB id:b\n",
                    "moved 2 tasks; relinked 2; a dependent of a changed since; \
                     dep:a not restored; \
                     a dependent of b changed since; dep:b not restored",
                ),
            ),
            (
                ":del 1,2<CR>Gyy",
                "uGp",
                (
                    &[("\nN\n\nHq\nI\nD\n", None)],
                    "\nN\n\nHq\nI dep:a dep:b\nD\nA id:a\nB id:b\n",
                    "moved 2 tasks; relinked 3; a dependent of a changed since; \
                     dep:a not restored; \
                     a dependent of b changed since; dep:b not restored",
                ),
            ),
            // also the redo of the paste that put them back
            (
                "gg2ddGpuGyy",
                "<C-r>ggP",
                (
                    &[("\n\nHq\nI\nD\n", None)],
                    "\n\nA id:a\nB id:b\nHq\nI dep:a dep:b\nD\n",
                    "moved 2 tasks; relinked 4; a dependent of a changed since; \
                     dep:a not restored; \
                     a dependent of b changed since; dep:b not restored",
                ),
            ),
        ],
    ),
    // one that reads as the cut left it has not changed, whatever stood there
    // between and whatever link to another id came off
    (
        "A id:a\nH dep:a\nI dep:a\nD dep:b\n",
        "",
        &[(
            ":del 1<CR>",
            "uGp",
            (
                &[("\nHq\nI\nD\n", None), ("\nH\nIq\nD\n", None)],
                "\nH dep:a\nIq\nD\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // each of two cuts is followed, not only the first
    (
        "A id:a\nB id:b\nH dep:a dep:b\nI dep:a dep:b\nD\n",
        ":del 1<CR>:del 1<CR>",
        &[(
            "",
            "uGp",
            (
                &[
                    ("\n\nH dep:a dep:b\nI dep:a dep:b\nD\n", None),
                    ("\n\nHq\nI\nD\n", None),
                    ("\n\nH\nIq\nD\n", None),
                ],
                "\n\nH\nIq\nD\nB id:b\n",
                "moved 1 task; 2 dependents of b changed since; \
                 dep:b not restored",
            ),
        )],
    ),
    // also past a step that wrote the done file alone
    (
        "A id:a\nH dep:a\nI dep:a\nD\n",
        ":del 1<CR>",
        &[(
            "\n:do done:1<CR>",
            "uuGp",
            (
                &[
                    ("\nH\nI\nD\n", Some("Old\n")),
                    ("\nH\nI dep:a\nD\n", None),
                    ("\nH\nIq\nD\n", None),
                ],
                "\nH dep:a\nIq\nD\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // but not those that would close the loop it was refused for
    (
        "A id:a dep:b\nB id:b\nH id:h dep:a\nD\n",
        "",
        &[(
            ":del 1<CR>",
            "uGp",
            (
                &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                "\nB id:b dep:h\nH id:h\nD\nA id:a dep:b\n",
                "moved 1 task",
            ),
        )],
    ),
    // nor a link taken off by a step that left its task there
    (
        "A +x id:a\nH +x dep:a\nI dep:a\nD\n",
        "ggyy",
        &[(
            ":untag 1,2,3 dep:a +x<CR>",
            "uGp",
            (
                &[("A id:a\nHq\nI\nD\n", None)],
                "A id:a\nHq\nI\nD\n2026-09-29 A +x id:t001\nH +x dep:a\n",
                "pasted 2 tasks (1 task moved)",
            ),
        )],
    ),
    // one id cut by two steps, each with its own dependents
    (
        "A id:a\nH dep:a\nJ\nD\n",
        "",
        &[(
            ":del 1<CR>GoB id:a<CR><Esc>:tag 2 dep:a<CR>:del 4<CR>",
            "uuuuGp",
            (
                &[("\nHq\nJq\nD\n\n", None)],
                "\nHq\nJq\nD\n\n2026-09-29 B id:a\n2026-09-29 A id:t001\n",
                "pasted 2 tasks (1 task moved); 2 dependents of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // one dependent of two ids, each cut again without the other
    (
        "2026-09-29 P id:p\n2026-09-29 A id:a\nB dep:a dep:p\nE\n",
        "Vjd",
        &[(
            "",
            "GoA id:a<CR><Esc>:append 1 dep:a<CR>:del 3<CR>\
             GoP id:p<CR><Esc>:append 1 dep:p<CR>:del 3<CR>Gp",
            (
                &[],
                "\n\nB dep:p dep:a\nE\n\n\n2026-09-29 P id:p\n\
                 2026-09-29 A id:a\n",
                "moved 2 tasks; relinked 1",
            ),
        )],
    ),
];

const THREE: &str = "A id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n";

/// Lists, keys that leave the line to cut out of the last yank and keys that
/// have it there, and what follows, to the same end: a link that the cut
/// took off came back and was taken off again.
type Back = (&'static str, [&'static str; 2], Keyed);

const BACK_EDITS: &[Back] = &[
    // by another program
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>",
            "uGp",
            (
                &[
                    ("\nH dep:a\nI\nJ\nD\nA id:a\n", None),
                    ("\nH\nIq\nJ\nD\n", None),
                ],
                "\nH\nIq\nJ dep:a\nD\nA id:a\n",
                "moved 1 task; relinked 3; 2 dependents of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // the same, and the step that is refused is a redo
    (
        THREE,
        ["ggddGpuGyy", "ggddGpu"],
        (
            "",
            "<C-r>Gp",
            (
                &[("\nH dep:a\nI\nJ\nD\n", None), ("\nH\nIq\nJ\nD\n", None)],
                "\nH\nIq\nJ dep:a\nD\nA id:a\n",
                "moved 1 task; relinked 3; 2 dependents of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // by steps that are undone: the cut has it again
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>GoA id:a<CR><Esc>:tag 1 dep:a<CR>\
             :untag 1 dep:a<CR>:del 5<CR>",
            "uuuuuGp",
            (
                &[("\nH\nIq\nJ\nD\n\n", None)],
                "\nH dep:a\nIq\nJ dep:a\nD\nA id:a\n",
                "moved 1 task; relinked 1, 3; a dependent of a changed \
                 since; dep:a not restored",
            ),
        ),
    ),
    // by steps that stand, their undo refused
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>GoA id:a<CR><Esc>:tag 1,4 dep:a<CR>\
             :untag 1,4 dep:a<CR>:del 5<CR>",
            "uuuuuGp",
            (
                &[("\nH\nIq\nJ\nDq\n\n", None)],
                "\nH\nIq\nJ dep:a\nDq\nA id:a\n",
                "moved 1 task; relinked 3; a dependent of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // by undos whose redo is refused
    (
        "A id:a\nD\nE\nF\n",
        [
            ":tag 2,3 dep:a<CR>ggddGpuuuGyy",
            ":tag 2,3 dep:a<CR>ggddGpuuu",
        ],
        (
            "",
            "<C-r><C-r><C-r>Gp",
            (
                &[("\nD\nEq\nF\n", None)],
                "\nD\nEq\nF\nA id:a\n",
                "moved 1 task",
            ),
        ),
    ),
    // off by an edit that the undo of a step on a dependent reads
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>\n:append 1 z<CR>",
            "uuGp",
            (
                &[
                    ("\nH\nIq\nJ\nD dep:a\n", None),
                    ("\nH z\nIq\nJ\nDq\n", None),
                ],
                "\nH dep:a\nIq\nJ dep:a\nDq\nA id:a\n",
                "moved 1 task; relinked 1, 3; a dependent of a changed \
                 since; dep:a not restored",
            ),
        ),
    ),
    // back by a step that stands, off by another program
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>GoA id:a<CR><Esc>:tag 1,4 dep:a<CR>",
            "uuuGp",
            (
                &[("\nH\nIq\nJ\nDq\n\n", None)],
                "\nH\nIq\nJ dep:a\nDq\n\nA id:a\n",
                "moved 1 task; relinked 3; a dependent of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // back by another program, off by a step that stands
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>\n:untag 1,4 dep:a<CR>",
            "uuGp",
            (
                &[
                    ("\nH dep:a\nI\nJ\nD dep:a\nA id:a\n", None),
                    ("\nH\nIq\nJ\nDq\n", None),
                ],
                "\nH\nIq\nJ dep:a\nDq\nA id:a\n",
                "moved 1 task; relinked 3; 2 dependents of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // by steps that stand, after another program did it to another
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>\n\nGoA id:a<CR><Esc>:tag 3,4 dep:a<CR>\
             :untag 3,4 dep:a<CR>:del 5<CR>",
            "uuuuuGp",
            (
                &[
                    ("\nH dep:a\nI\nJ\nD\nA id:a\n", None),
                    ("\nH\nI\nJ\nD\n", None),
                    ("\nH\nIq\nJ\nDq\n\n", None),
                ],
                "\nH\nIq\nJ\nDq\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // by steps that stand, below a line that one put in
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>ggOZ<CR><Esc>GoA id:a<CR><Esc>:tag 2,5 dep:a<CR>\
             :untag 2,5 dep:a<CR>:del 6<CR>",
            "uuuuuuGp",
            (
                &[("\nZ\nH\nIq\nJ\nDq\n\n", None)],
                "\nZ\nH\nIq\nJ dep:a\nDq\nA id:a\n",
                "moved 1 task; relinked 4; a dependent of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // back and cut again by steps that stand
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>GoA id:a<CR><Esc>:tag 1,4 dep:a<CR>:del 5<CR>",
            "uuuuGp",
            (
                &[("\nH\nIq\nJ\nDq\n\n", None)],
                "\nH dep:a\nIq\nJ dep:a\nDq\n\n2026-09-29 A id:a\n\
                 2026-09-29 A id:t001\n",
                "pasted 2 tasks (1 task moved); relinked 1, 3; \
                 2 dependents of a changed since; dep:a not restored",
            ),
        ),
    ),
    // by steps after the one that cut it was dropped
    (
        THREE,
        ["", "ggyy"],
        (
            ":del 1<CR>",
            "uGoA id:a<CR><Esc>:tag 1 dep:a<CR>:untag 1 dep:a<CR>:del 5<CR>Gp",
            (
                &[("\nH\nIq\nJ\nD\n", None)],
                "\nH\nIq\nJ dep:a\nD\n\nA id:a\n",
                "moved 1 task; relinked 3; a dependent of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
    // of two lines with the id, the first has the dependents: the second
    // is another program's again
    (
        "A id:a\nB id:a\nC id:c\nH dep:a\nJ dep:a\nK dep:c\n",
        ["", "ggVjy"],
        (
            ":del 3<CR>:del 1,2<CR>\nu",
            "uGp",
            (
                &[
                    ("\n\n\nHq\nJ\nK\n", None),
                    ("\nB id:a\n\nHq\nJ\nKq\n", None),
                ],
                "\nB id:a\n\nHq\nJ dep:t001\nKq\n2026-09-29 A id:t001\nC id:c\n",
                "pasted 2 tasks (1 task moved); relinked 3; \
                 a dependent of a changed since; dep:a not restored; \
                 a dependent of c changed since; dep:c not restored",
            ),
        ),
    ),
    // the lines cut in another order than they were yanked
    (
        "A id:a\nB\nC\nH dep:a\nI dep:a\nD\n",
        ["ggVjjyggjKGkkK", "ggVjjyggjKGkkK"],
        (
            ":del 1,2,3<CR>",
            "uGp",
            (
                &[("\n\n\nHq\nI\nD\n", None)],
                "\n\n\nHq\nI dep:a\nD\nA id:a\nB\nC\n",
                "moved 3 tasks; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        ),
    ),
];

/// Whether a line of `file` waits for the id a link of `given` is noted by.
fn awaited(given: &[Given], file: &str) -> bool {
    given.iter().any(|g| {
        let dep = [b" dep:", &g.id[..]].concat();
        file.as_bytes().windows(dep.len()).any(|w| w == dep)
    })
}

// The dependent is relinked where it stands when it only shifted, said gone
// when it is surely taken out, and otherwise left out and named, in the
// same words whether the reading has drawn the last edit or not.
#[test]
fn a_kept_dependent_through_an_outside_change() {
    let one = |before, after: String, edit| {
        (("A id:a\nB dep:a\nC\n", "dd"), (before, after, edit))
    };
    let rows = OUTSIDE_EDITS.iter().map(|&(writes, want, said)| {
        let said = format!("moved 1 task; {said}");
        one("", "Gp".to_owned(), (writes, want, said))
    });
    let blanked = BLANKED_EDITS.iter().map(|&(b, a, (writes, want, said))| {
        one(b, format!("{a}Gp"), (writes, want, said.to_owned()))
    });
    let counted = COUNTED_EDITS.iter().chain(REFUSED_EDITS);
    let counted = counted.flat_map(|&(list, cut, rows)| {
        rows.iter().map(move |&(b, a, (writes, want, said))| {
            let edit = (writes, want, said.to_owned());
            ((list, cut), (b, a.to_owned(), edit))
        })
    });
    let back = BACK_EDITS.iter().flat_map(|&(list, yanks, (b, a, edit))| {
        let (writes, want, said) = edit;
        yanks.map(|yank| {
            let edit = (writes, want, said.to_owned());
            ((list, yank), (b, a.to_owned(), edit))
        })
    });
    let runs = rows
        .chain(blanked)
        .chain(counted)
        .chain(back)
        .flat_map(|row| [(row.clone(), true), (row, false)]);
    for (((list, cut), (before, after, edit)), read) in runs {
        let (writes, want, said) = edit;
        let name =
            format!("{list:?} {cut} {before} {writes:?} {after}, read {read}");
        let dir = workdir(list);
        let done = dir.path().join("done.txt");
        fs::write(&done, "x 2026-09-01 Old\n")
            .unwrap_or_else(|e| panic!("{e}"));
        let board = Board::default();
        let mut model = model_with_archive(dir.path(), &board);
        type_keys(&mut model, &board, cut);
        let mut before = before.split('\n');
        for (n, (todo, done_now)) in writes.iter().enumerate() {
            type_keys(&mut model, &board, before.next().unwrap_or_default());
            fs::write(dir.path().join("todo.txt"), todo)
                .unwrap_or_else(|e| panic!("{e}"));
            if let Some(text) = done_now {
                fs::write(&done, text).unwrap_or_else(|e| panic!("{e}"));
            }
            if read || n + 1 < writes.len() {
                reload(&mut model);
            }
        }
        type_after(&mut model, &board, &after);
        assert_eq!(todo_of(dir.path()), want, "{name}");
        assert_eq!(model.message.text(), Some(said.as_str()), "{name}");
        let noted = &model.hist.given;
        let relinked = said.contains("relinked");
        assert!(!relinked || awaited(noted, want), "{name}: {noted:?}");
    }
}

// The undo of a step older than the one that took the dependent out can
// give the dependent itself back, once the steps between were refused: it is
// not said gone while it stands.
#[test]
fn a_dependent_the_undo_of_an_older_step_gave_back_is_not_said_gone() {
    let dir = workdir("B\nA id:a\nC\nB\n");
    let (todo, done) =
        (dir.path().join("todo.txt"), dir.path().join("done.txt"));
    fs::write(&done, "x 2026-09-01 Old\nx 2026-09-02 B\nx 2026-09-02 Z\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let board = Board::default();
    let mut model = model_with_archive(dir.path(), &board);
    // another program takes the line `nr`, which holds `text`, out
    let take_out = |path: &Path, nr: usize, text: &str| {
        let file = fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
        let mut lines: Vec<&str> = file.lines().collect();
        assert!(lines.remove(nr - 1).ends_with(text), "{file:?}");
        fs::write(path, lines.join("\n") + "\n")
            .unwrap_or_else(|e| panic!("{e}"));
    };
    keys(&mut model, "Gkvjxgg2jvjxGxggGoP<CR><Esc>gg4jA dep:a<CR>");
    board.take(&press(&mut model, "ggjdd"));
    keys(&mut model, "gg3jvjxggxu");
    take_out(&done, 7, "P id:t001");
    reload(&mut model);
    keys(&mut model, "uuuuuuu");
    take_out(&todo, 2, "C");
    take_out(&done, 3, "Z");
    reload(&mut model);
    keys(&mut model, "<C-r><C-r><C-r>");
    assert_eq!(todo_of(dir.path()), "\nB\n\n\n\n");
    keys(&mut model, "Gp");
    assert_eq!(model.message.text(), Some(MOVED_CHANGED));
}

// A write is walked once for all the dependents of a cut line: when it
// takes them out, puts them back, or changes as many others while they are
// out. Four times the lines walk about four times the lines, not sixteen.
// So does the redo that archives them, alike but for their owners, as it
// looks for where each done line stood.
#[test]
fn a_write_is_walked_once_for_all_kept_dependents() {
    const CHANGED: &str = "# tasks changed";
    let walked = |[own, out, key, ends]: [&str; 4], n: usize| {
        let nth = |text: &str, i: usize| text.replace('#', &i.to_string());
        let waiting = (1..=n).map(|i| format!("B dep:a{}\n", nth(own, i)));
        let waiting = waiting.collect::<Vec<_>>().concat();
        let dir = workdir(format!("A id:a\n{waiting}{}", "C\n".repeat(n)));
        let mut model = model_with(dir.path(), &Board::default());
        keys(&mut model, &format!("ggddggV{}j{out}", n - 1));
        crate::track::WALKED.set(0);
        keys(&mut model, key);
        let said = model.message.text().unwrap_or_default();
        assert!(said.ends_with(&nth(ends, n)), "{key}: {said}");
        crate::track::WALKED.get()
    };
    for row in [
        ["", "", ":del<CR>", CHANGED],
        ["", ":del<CR>", "u", CHANGED],
        ["", ":del<CR>ggVG", ":pri A<CR>", CHANGED],
        [
            " owner:o#",
            "<Esc>:set auto_archive<CR>gvxu",
            "<C-r>",
            "redid: # tasks changed; hides at the next key or in 2 seconds",
        ],
    ] {
        let (small, large) = (walked(row, 25), walked(row, 100));
        assert!(large < 5 * small, "{}: {small}, then {large}", row[2]);
    }
}

// A refused delete reads with the last yank in its place, which follows it.
#[test]
fn a_refused_delete_leaves_the_kept_dependents_to_follow_their_lines() {
    // also while it owes the text of a refused undo
    for owes in [false, true] {
        let dir = workdir("A id:a\nB dep:a\nC\nD\n");
        let write = |name: &str, text: &str| {
            fs::write(dir.path().join(name), text)
                .unwrap_or_else(|e| panic!("{e}"));
        };
        write("done.txt", "x 2026-09-01 Old\n");
        let board = Board::default();
        let mut model = model_with_archive(dir.path(), &board);
        board.take(&press(&mut model, "dd"));
        let (now, list, said) = if owes {
            // with a line the paste leaves out
            keys(&mut model, "ugg2yy:del 1<CR>");
            write("todo.txt", "\nB q\nC\nD\n");
            reload(&mut model);
            keys(&mut model, "u");
            let lost = "can't undo: the list changed — look again; p pastes \
                        the lost text, if any";
            assert_eq!(model.message.text(), Some(lost));
            let said = "moved 1 task; a dependent of a changed since; dep:a \
                        not restored";
            ("X\nY\n\nB q\nC\n", "X\nY\n\nB q\nC\nA id:a\n", said)
        } else {
            let said = "moved 1 task; relinked 3";
            ("X\nY\n\nB\nC\n", "X\nY\n\nB dep:a\nC\nA id:a\n", said)
        };
        // `D`, above the archived row
        keys(&mut model, "Gk");
        write("todo.txt", now);
        press(&mut model, "dd");
        let refused = Some("the list changed — look again");
        assert_eq!(model.message.text(), refused);
        reload(&mut model);
        if owes {
            board.set("other");
        }
        keys(&mut model, "Gp");
        assert_eq!(todo_of(dir.path()), list);
        assert_eq!(model.message.text(), Some(said));
    }
}

const LINKED: &str = "\nB dep:a\nC\n2026-09-29 A id:a\n";
const COPIED: &str = "\nB dep:a\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n";
const BLANKED: &str = "\n\nC\n2026-09-29 A id:a\n";

/// Keys typed after the cut, the file and the message.
const KEPT_PASTES: &[(&str, &str, &str)] = &[
    ("jjpp", COPIED, "pasted 1 task"),
    (
        "P",
        "\n2026-09-29 A id:a\nB dep:a\nC\n",
        "moved 1 task; relinked 2",
    ),
    ("Gpup", LINKED, "moved 1 task; relinked 1"),
    ("Gpupup", LINKED, "moved 1 task; relinked 1"),
    // an undo says the links it took back, as the paste said them
    (
        "Go2026-09-29 A id:a<CR><Esc>pu",
        "\nB\nC\n2026-09-29 A id:a\n",
        "undid: pasted 1 task; relinked 1",
    ),
    // a paste after the one that took them does not take them
    (
        "GpGpuGp",
        "\nB dep:a\nC\n2026-09-29 A id:a\n2026-09-29 A id:t002\n",
        "pasted 1 task",
    ),
    // one a paste left waiting is let go, also when a redo unlinks it
    (
        "Go2026-09-29 A id:a<CR><Esc>ggA dep:a<CR>p\
             ggA<BS><BS><BS><BS><BS><BS><CR>u<C-r>p",
        "\nB\n2026-09-29 A id:t002\n2026-09-29 A id:t001\nC\n\
             2026-09-29 A id:a\n",
        "pasted 1 task",
    ),
    // a second paste does not take what the first took
    (
        "Go2026-09-29 A id:a<CR><Esc>ppuup",
        "\nB dep:t003\nC\n2026-09-29 A id:a\n2026-09-29 A id:t003\n",
        "pasted 1 task; relinked 1",
    ),
    ("Gpupu<C-r>", LINKED, "redid: moved 1 task; relinked 1"),
    ("uyy<C-r>Gp", LINKED, RELINKED),
    // a second delete of the cut line keeps its links again
    ("u:del 1<CR>Gp", LINKED, RELINKED),
    (
        "GpG:del 3<CR>Gp",
        "\nB dep:a\nC\n2026-09-29 A id:a\n\n",
        RELINKED,
    ),
    (":del 1<CR>Gp", BLANKED, MOVED_GONE),
    (":del 1<CR>u<C-r>uGp", LINKED, RELINKED),
    (":del 1<CR>GoZ<CR><Esc>uuGp", LINKED, RELINKED),
    // an undo of a paste gives back what it said gone, and the undo of
    // the delete gives the line back
    (":del 1<CR>GpuGp", BLANKED, MOVED_GONE),
    // one a paste said gone is not given to the next
    (
        ":del 1<CR>GpGpuGp",
        "\n\nC\n2026-09-29 A id:a\n2026-09-29 A id:t002\n",
        "pasted 1 task",
    ),
    (":del 1<CR>GpuuGp", LINKED, RELINKED),
    (":del 1<CR>Gpuu<C-r>Gp", BLANKED, MOVED_GONE),
    (":del 1<CR>Gpuu<C-r>uGp", LINKED, RELINKED),
    ("Gpu<C-r>p", COPIED, "pasted 1 task"),
    // nor what a redo of an edit changed
    (
        "GpggA<BS><BS><BS><BS><BS><BS> +x<CR>u<C-r>p",
        "\nB +x\n2026-09-29 A id:t001\nC\n2026-09-29 A id:a\n",
        "pasted 1 task",
    ),
    // what a paste took and an edit unlinked is not the clipboard's
    (
        "GpggA<BS><BS><BS><BS><BS><BS><CR>p",
        "\nB\n2026-09-29 A id:t001\nC\n2026-09-29 A id:a\n",
        "pasted 1 task",
    ),
    // a copy takes the links the cut left
    (
        "Go2026-09-29 A id:a<CR><Esc>p",
        "\nB dep:t001\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n",
        "pasted 1 task; relinked 1",
    ),
    // undone, the copy's links go back to the cut line, each time
    (
        "Go2026-09-29 A id:a<CR><Esc>pupup",
        "\nB dep:t003\nC\n2026-09-29 A id:a\n2026-09-29 A id:t003\n",
        "pasted 1 task; relinked 1",
    ),
    // redone, they are its copy's again
    (
        "Go2026-09-29 A id:a<CR><Esc>pu<C-r>p",
        "\nB dep:t001\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n\
             2026-09-29 A id:t002\n",
        "pasted 1 task",
    ),
    // what an undone paste unlinked goes with its cut, whatever was yanked
    // or cut since: the person took the link off
    (
        "PyyuuggjA<BS><BS><BS><BS><BS><BS><CR>ggP",
        "2026-09-29 A id:t001\n2026-09-29 A id:a\nB\nC\n",
        "pasted 1 task",
    ),
    (
        "Pyyuu<C-r><C-r>ggjA<BS><BS><BS><BS><BS><BS><CR>ggP",
        "\n2026-09-29 A id:t001\n2026-09-29 A id:a\nB\nC\n",
        "pasted 1 task",
    ),
    (
        "PdduuuggjA<BS><BS><BS><BS><BS><BS><CR>ggP",
        "2026-09-29 A id:t001\n2026-09-29 A id:a\nB\nC\n",
        "pasted 1 task",
    ),
    (
        "GxPyyuuuggjA<BS><BS><BS><BS><BS><BS><CR>ggP",
        "2026-09-29 A id:t001\n2026-09-29 A id:a\nB\nC\n",
        "pasted 1 task",
    ),
    // also a copy's, by the id the link had before
    (
        "Go2026-09-29 A id:a<CR><Esc>pyyuuuggjA<BS><BS><BS><BS><BS><BS><CR>ggP",
        "2026-09-29 A id:t001\n2026-09-29 A id:a\nB\nC\n",
        "moved 1 task",
    ),
    (
        "Go2026-09-29 A id:a<CR><Esc>pyyuuuggP",
        "2026-09-29 A id:t001\n2026-09-29 A id:a\nB dep:a\nC\n",
        "moved 1 task",
    ),
    // a link typed back and taken off again is the person's, also after a
    // redo of what typed it
    (
        "Go2026-09-29 A id:a<CR><Esc>ggA dep:a<CR>A<BS><BS><BS><BS><BS><BS><CR>Gp",
        "\nB\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n",
        "pasted 1 task",
    ),
    (
        "Go2026-09-29 A id:a<CR><Esc>pyyuggA dep:a<CR>A<BS><BS><BS><BS><BS><BS><CR>Gp",
        "\nB\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n",
        "moved 1 task",
    ),
    (
        "Go2026-09-29 A id:a<CR><Esc>ggA dep:a<CR>uuuggyy<C-r><C-r><C-r>ggA<BS><BS><BS><BS><BS><BS><CR>Gp",
        "\nB\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n",
        "pasted 1 task",
    ),
    // but a tag whose key only ends in `dep` is no link
    (
        "ggA xdep:a<CR>Gp",
        "\nB xdep:a\nC\n2026-09-29 A id:a\n",
        "moved 1 task; 1 changed since; dep:a not restored",
    ),
    // what a paste took is not given again by a later write that gives the
    // link back, undone and redone
    (
        "GpkkA<BS><BS><BS><BS><BS><BS><CR>u<C-r>Gp",
        "\nB\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n",
        "pasted 1 task",
    ),
    // an add of the cut's text is not its paste coming back
    (
        "Go2026-09-29 A id:a<CR><Esc>uGp",
        LINKED,
        "moved 1 task; relinked 1",
    ),
];

// What the cascade kept is used once; undoing its paste gives it back
// and a redo takes it again. A dependent a delete blanked is gone, and
// back when an undo gives its line back. What an undone paste gave is let
// go by the next, so pasting and undoing over and over holds no more.
#[test]
fn the_kept_links_are_used_by_one_paste() {
    for &(typed, file, said) in KEPT_PASTES {
        let dir = workdir("2026-09-29 A id:a\nB dep:a\nC\n");
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        board.take(&press(&mut model, "dd"));
        type_keys(&mut model, &board, typed);
        assert_eq!(todo_of(dir.path()), file, "{typed}");
        assert_eq!(model.message.text(), Some(said), "{typed}");
        let steps = model.hist.undo.len() + model.hist.redo.len();
        assert!(model.hist.given.len() <= steps, "{typed}");
    }
}

/// The dependents of `A id:a` and `B id:b`, the keys after the cut of both,
/// and the todo file and the message at the end.
const TWO_CUT: &[[&str; 4]] = &[
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>pup",
        "\n\nC dep:t003 dep:t004\nD\n2026-09-29 A id:a\n\
         2026-09-29 B id:b\n2026-09-29 A id:t003\n\
         2026-09-29 B id:t004\n",
        "pasted 2 tasks; relinked 1",
    ],
    [
        "C dep:b dep:a\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>pup",
        "\n\nC dep:t004 dep:t003\nD\n2026-09-29 A id:a\n\
         2026-09-29 B id:b\n2026-09-29 A id:t003\n\
         2026-09-29 B id:t004\n",
        "pasted 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>pu<C-r>up",
        "\n\nC dep:t003 dep:t004\nD\n2026-09-29 A id:a\n\
         2026-09-29 B id:b\n2026-09-29 A id:t003\n\
         2026-09-29 B id:t004\n",
        "pasted 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>puuup",
        "\n\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>puuGp",
        "\n\nC dep:t003 dep:b\nD\n2026-09-29 A id:a\n\
         2026-09-29 A id:t003\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>puuGp",
        "\n\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C dep:b dep:a\n",
        "GoA id:a<CR><Esc>puuGp",
        "\n\nC dep:b dep:a\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    // both cuts undone, and one of the links taken off
    [
        "C dep:a dep:b\n",
        "Pgg2yyuugg2jgTdep:a<CR>Gp",
        "A id:a\nB id:b\nC dep:b\nD\n2026-09-29 A id:t001\n\
         2026-09-29 B id:t002\n",
        "pasted 2 tasks",
    ],
    // one of the two cut, the other a copy: the link no cut took stays
    [
        "C dep:a dep:b\n",
        "ugg2yy:del 2<CR>Gp",
        "A id:a\n\nC dep:a dep:b\nD\n2026-09-29 A id:t001\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 2",
    ],
    [
        "C dep:a dep:b\n",
        "u:del 2<CR>Gp",
        "A id:a\n\nC dep:a dep:b\nD\n2026-09-29 A id:t001\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 2",
    ],
    // each waits for its own line, though both read alike
    [
        "C dep:a\nC dep:b\n",
        ":del 1<CR>GpuGp",
        "\n\n\nC dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1; a dependent of a is gone",
    ],
    [
        "C dep:a\nC dep:b\n",
        ":del 2<CR>GpuGp",
        "\n\nC dep:a\n\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1; a dependent of b is gone",
    ],
    [
        "C dep:a\nC dep:b\n",
        ":del 1<CR>GpuuGp",
        "\n\nC dep:a\nC dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1, 2",
    ],
    [
        "C dep:a\nC dep:b\n",
        ":del 2<CR>GpuuGp",
        "\n\nC dep:a\nC dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1, 2",
    ],
    [
        "C dep:a\nC dep:b\n",
        "GoA id:a<CR><Esc>:del 2<CR>GpuGp",
        "\n\nC dep:t002\n\nD\n2026-09-29 A id:a\n\
         2026-09-29 A id:t002\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 1; a dependent of b is gone",
    ],
    // one of the two pasted: the link on the other stays off, also redone
    [
        "C dep:a dep:b\n",
        "uggyy:del 1,2<CR>Gp",
        "\n\nC dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "uggyy:del 1,2<CR>Gpu<C-r>",
        "\n\nC dep:a\nD\nA id:a\n",
        "redid: moved 1 task; relinked 1",
    ],
    // and when a task has the other's id again
    [
        "C dep:a dep:b\n",
        "uggyy:del 1,2<CR>GoB id:b<CR><Esc>Gp",
        "\n\nC dep:a\nD\n2026-09-29 B id:b\nA id:a\n",
        "moved 1 task; relinked 1",
    ],
    // a link the person took off again since the cut
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>gggtdep:a<CR>gTdep:a<CR>Gp",
        "\n\nC dep:b\nD\n2026-09-29 A id:a\n2026-09-29 A id:t001\n\
         B id:b\n",
        "pasted 2 tasks (1 task moved); relinked 1",
    ],
    // where the text would become a date, the link goes at the end
    [
        "dep:b 2026-01-01 Foo dep:a\n",
        "uggyy:del 1,2<CR>Gp",
        "\n\n2026-09-29 2026-01-01 Foo dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 1",
    ],
];

// A dependent of two cut lines waits for each as pasted, copied or moved,
// also after an undo, whatever the order of its links, and for none that is
// not.
#[test]
fn a_dependent_of_two_cut_lines_waits_for_both_as_pasted() {
    for [waits, typed, file, said] in TWO_CUT {
        let dir = workdir(format!("A id:a\nB id:b\n{waits}D\n"));
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        board.take(&press(&mut model, "2dd"));
        type_keys(&mut model, &board, typed);
        assert_eq!(todo_of(dir.path()), *file, "{waits:?} {typed}");
        assert_eq!(model.message.text(), Some(*said), "{waits:?} {typed}");
    }
}

// What the first paste took of the cascade is not given to the next, also
// when the first was undone and redone, nor what an undo of the cut gave
// back.
#[test]
fn a_second_paste_does_not_link_the_dependents_again() {
    let pasted = "\nB dep:a\nC\nA id:a\n";
    for (first, file) in [
        ("Gp", pasted),
        ("Gpu<C-r>", pasted),
        ("u", "A id:a\nB dep:a\nC\n"),
    ] {
        let dir = workdir("A id:a\nB dep:a\nC\n");
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        board.take(&press(&mut model, "dd"));
        fs::write(dir.path().join("todo.txt"), "\nB\nC\n").unwrap();
        reload(&mut model);
        keys(&mut model, first);
        assert_eq!(todo_of(dir.path()), file, "{first}");
        fs::write(dir.path().join("todo.txt"), "\nB\nC\n").unwrap();
        reload(&mut model);
        keys(&mut model, "Gp");
        assert_eq!(todo_of(dir.path()), "\nB\nC\nA id:a\n", "{first}");
        assert_eq!(model.message.text(), Some("moved 1 task"), "{first}");
    }
}

#[test]
fn a_busy_lock_pastes_nothing() {
    let dir = workdir("A\n");
    let board = Board::default();
    board.set("Buy milk");
    let mut model = model_with(dir.path(), &board);
    let want = "todo.txt is busy (locked by another writer) — nothing changed, try again";
    let mut held = held_lock(dir.path());
    model.deps.config.lock_timeout = std::time::Duration::from_millis(50);
    press(&mut model, "p");
    drop(held.release());
    assert_eq!(model.message.text(), Some(want));
    assert_eq!(todo_of(dir.path()), "A\n");
}

#[test]
fn a_yank_and_a_delete_write_the_clipboard_and_still_ask_the_terminal() {
    for (keys, text) in [
        ("yy", "(A) Call client +work"),
        ("dd", "(A) Call client +work"),
    ] {
        let dir = workdir(SAMPLE);
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        assert_eq!(press(&mut model, keys), copy(text), "{keys}");
        assert_eq!(board.written(), vec![text.as_bytes().to_vec()], "{keys}");
    }
}

#[test]
fn a_failed_write_of_the_clipboard_is_noted_and_the_yank_stands() {
    let dir = workdir(SAMPLE);
    let board = Board::default();
    board.fail_writes("write the clipboard with mine: run mine: boom");
    let mut model = model_with(dir.path(), &board);
    assert_eq!(press(&mut model, "yy"), copy("(A) Call client +work"));
    assert_eq!(
        model.message.text(),
        Some("yanked 1 task; write the clipboard with mine: run mine: boom")
    );
}

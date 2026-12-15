use std::{fs, path::Path};

use lsty_core::{config::Config, keys::Mode};

use crate::{
    Deps,
    model::Model,
    msg::Cmd,
    test_util::{
        Board, alone, deps, held_lock, keys, press, reload, started, todo_of,
        workdir,
    },
};

fn model_with(dir: &Path, board: &Board) -> Model {
    model_of(dir, board, alone())
}

/// A model that shows the archive too.
fn model_with_archive(dir: &Path, board: &Board) -> Model {
    let config = Config {
        hidden_tasks: Vec::new(),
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

#[test]
fn an_archive_row_can_be_yanked() {
    let dir = workdir("A\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut model = model_with_archive(dir.path(), &Board::default());
    assert_eq!(press(&mut model, "jyy"), copy("x 2026-09-01 Old"));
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
fn nothing_to_paste_without_text_or_yank() {
    let dir = workdir("A\n");
    let board = Board::default();
    let mut model = model_with(dir.path(), &board);
    press(&mut model, "p");
    assert_eq!(model.message.text(), Some("nothing to paste"));
    board.set(" \n\t ");
    press(&mut model, "p");
    assert_eq!(model.message.text(), Some("nothing to paste"));
    assert_eq!(todo_of(dir.path()), "A\n");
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

/// The file an outside edit leaves, whether a reading drew it, the file after
/// the paste, and what the paste says about the dependent.
type OutsideEdit = (&'static str, bool, &'static str, &'static str);

const OUTSIDE_EDITS: &[OutsideEdit] = &[
    (
        "X\nY\n\nB\nC\n",
        true,
        "X\nY\n\nB dep:a\nC\nA id:a\n",
        "relinked 3",
    ),
    (
        "X\nY\n\nB\nC\n",
        false,
        "X\nY\n\nB dep:a\nC\nA id:a\n",
        "relinked 3",
    ),
    (
        "\nC\nB\n",
        true,
        "\nC\nB\nA id:a\n",
        "2 changed since; dep:a not restored",
    ),
    (
        "\nC\nB\n",
        false,
        "\nC\nA id:a\nB\n",
        "a dependent of a changed since; dep:a not restored",
    ),
    (
        "\nB\nB\nC\n",
        true,
        "\nB\nB\nC\nA id:a\n",
        "1 changed since; dep:a not restored",
    ),
    (
        "\nB\nB\nC\n",
        false,
        "\nB\nB\nC\nA id:a\n",
        "a dependent of a changed since; dep:a not restored",
    ),
    ("\nC\n", true, "\nC\nA id:a\n", "a dependent of a is gone"),
    (
        "\nC\n",
        false,
        "\nC\nA id:a\n",
        "a dependent of a changed since; dep:a not restored",
    ),
];

// The dependent is relinked where it stands when it only shifted, and
// otherwise left out and named, whether the reading has drawn the edit or not.
#[test]
fn a_kept_dependent_through_an_outside_change() {
    for (edit, read, want, said) in OUTSIDE_EDITS {
        let name = format!("{edit:?}, read {read}");
        let dir = workdir("A id:a\nB dep:a\nC\n");
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        board.take(&press(&mut model, "dd"));
        fs::write(dir.path().join("todo.txt"), edit)
            .unwrap_or_else(|e| panic!("{e}"));
        if *read {
            reload(&mut model);
        }
        keys(&mut model, "Gp");
        assert_eq!(todo_of(dir.path()), *want, "{name}");
        let message = format!("moved 1 task; {said}");
        assert_eq!(model.message.text(), Some(message.as_str()), "{name}");
    }
}

// A refused delete reads with the last yank in its place, which follows it.
#[test]
fn a_refused_delete_leaves_the_kept_dependents_to_follow_their_lines() {
    let dir = workdir("A id:a\nB dep:a\nC\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let board = Board::default();
    let mut model = model_with_archive(dir.path(), &board);
    board.take(&press(&mut model, "dd"));
    keys(&mut model, "G");
    fs::write(dir.path().join("todo.txt"), "X\nY\n\nB\nC\n")
        .unwrap_or_else(|e| panic!("{e}"));
    press(&mut model, "dd");
    reload(&mut model);
    keys(&mut model, "Gkp");
    assert_eq!(todo_of(dir.path()), "X\nY\n\nB dep:a\nC\nA id:a\n");
}

// What the cascade kept is used once; undoing its paste gives it back
// and a redo takes it again.
#[test]
#[expect(clippy::too_many_lines, reason = "a table")]
fn the_kept_links_are_used_by_one_paste() {
    let linked = "\nB dep:a\nC\n2026-09-29 A id:a\n";
    let copied = "\nB dep:a\nC\n2026-09-29 A id:a\n2026-09-29 A id:t001\n";
    for (typed, file, said) in [
        ("jjpp", copied, "pasted 1 task"),
        (
            "P",
            "\n2026-09-29 A id:a\nB dep:a\nC\n",
            "moved 1 task; relinked 2",
        ),
        ("Gpup", linked, "moved 1 task; relinked 1"),
        ("Gpupup", linked, "moved 1 task; relinked 1"),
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
        ("Gpupu<C-r>", linked, "redid: moved 1 task; relinked 1"),
        ("Gpu<C-r>p", copied, "pasted 1 task"),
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
        // an add of the cut's text is not its paste coming back
        (
            "Go2026-09-29 A id:a<CR><Esc>uGp",
            linked,
            "moved 1 task; relinked 1",
        ),
    ] {
        let dir = workdir("2026-09-29 A id:a\nB dep:a\nC\n");
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        board.take(&press(&mut model, "dd"));
        keys(&mut model, typed);
        assert_eq!(todo_of(dir.path()), file, "{typed}");
        assert_eq!(model.message.text(), Some(said), "{typed}");
    }
}

// A dependent of two cut lines waits for each as pasted, copied or moved,
// also after an undo, whatever the order of its links: typed back (`A` or
// both), the keys, the dependent written and the lines below it.
#[test]
fn a_dependent_of_two_cut_lines_waits_for_both_as_pasted() {
    let twice = "2026-09-29 A id:a\n2026-09-29 B id:b\n\
                 2026-09-29 A id:t003\n2026-09-29 B id:t004\n";
    let mixed = "2026-09-29 A id:a\n2026-09-29 A id:t003\nB id:b\n";
    let moved = "A id:a\nB id:b\n";
    let (a, ab) = ("GoA id:a<CR><Esc>", "GoA id:a<CR><Esc>GoB id:b<CR><Esc>");
    for (waits, back, typed, dependent, rest, said) in [
        ("a b", ab, "pup", "t003 t004", twice, "pasted 2 tasks"),
        ("b a", ab, "pup", "t004 t003", twice, "pasted 2 tasks"),
        ("a b", ab, "pu<C-r>up", "t003 t004", twice, "pasted 2 tasks"),
        ("a b", ab, "puuup", "a b", moved, "moved 2 tasks"),
        (
            "a b",
            ab,
            "puuGp",
            "t003 b",
            mixed,
            "pasted 2 tasks (1 task moved)",
        ),
        ("a b", a, "puuGp", "a b", moved, "moved 2 tasks"),
        ("b a", a, "puuGp", "b a", moved, "moved 2 tasks"),
    ] {
        let deps = |ids: &str| ids.replace(' ', " dep:");
        let start = format!("A id:a\nB id:b\nC dep:{}\nD\n", deps(waits));
        let dir = workdir(&start);
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        board.take(&press(&mut model, "2dd"));
        keys(&mut model, &format!("{back}{typed}"));
        let file = format!("\n\nC dep:{}\nD\n{rest}", deps(dependent));
        assert_eq!(todo_of(dir.path()), file, "{back} {typed}");
        let said = format!("{said}; relinked 1");
        assert_eq!(model.message.text(), Some(&said[..]), "{back} {typed}");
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

use std::fs;

use lsty_core::{
    config::{Config, Hidden},
    errs::Notice,
    keys::Mode,
    ops::LIST_CHANGED,
};

use crate::{
    messages,
    model::Model,
    test_util::{
        alone, deps, keys, model_of, press, reload, screen, settled, started,
        todo_of, workdir,
    },
};

const LIST: &str = "A\nB\nC\nD\nE\n";

/// The keys, the rows selected, as `(first, last)`.
type Case = (&'static str, &'static str, Option<(usize, usize)>);

const SELECTIONS: [Case; 11] = [
    ("jv", "start", Some((1, 1))),
    ("jvjj", "extend down", Some((1, 3))),
    ("jvkk", "extend up, the anchor stays", Some((0, 1))),
    ("jVG", "to the last row", Some((1, 4))),
    ("jv2j", "count motion", Some((1, 3))),
    ("vv", "v leaves", None),
    ("vV", "V leaves", None),
    ("jvjjok", "o: k moves the other end", Some((0, 3))),
    ("jvjjoOj", "O swaps back", Some((1, 4))),
    ("jvjj?<Esc>", "help keeps the selection", Some((1, 3))),
    ("jvjj<F1><Esc>", "F1 too", Some((1, 3))),
];

#[test]
fn a_selection_runs_from_the_anchor_to_the_cursor() {
    for (strokes, name, want) in SELECTIONS {
        let dir = workdir(LIST);
        let mut model = model_of(dir.path());
        keys(&mut model, strokes);
        assert_eq!(model.selected_rows(), want, "{name}");
        let mode = if want.is_some() {
            Mode::Visual
        } else {
            Mode::Normal
        };
        assert_eq!(model.mode(), mode, "{name}");
        assert_eq!(todo_of(dir.path()), LIST, "{name}");
    }
}

#[test]
fn escape_leaves_and_the_cursor_stays() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "vjj<Esc>");
    assert_eq!((model.mode(), model.cursor), (Mode::Normal, 2));
}

/// Reads `after` as the file once the selection of `typed` is left, then
/// presses `keys` and checks they write nothing.
fn then_after(file: &str, typed: &str, after: &str, then: &str) -> Model {
    let dir = workdir(file);
    let mut model = model_of(dir.path());
    keys(&mut model, typed);
    fs::write(dir.path().join("todo.txt"), after)
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    keys(&mut model, then);
    let todo = fs::read_to_string(dir.path().join("todo.txt"));
    assert_eq!(todo.ok().as_deref(), Some(after), "{then}: nothing written");
    model
}

/// The file, the file once the keys have left a selection, the keys, and the
/// rows `gv` selects after it (none: dim, with the reason).
type Outside = (
    &'static str,
    &'static str,
    &'static str,
    Option<(usize, usize)>,
);

#[test]
fn gv_after_an_outside_edit_selects_the_same_tasks_or_says_why_not() {
    let moved = "A id:a\nC id:c\nB id:b\nD id:d\nE id:e\n";
    let twins = "A\nB\nC\nD\nC\n";
    let rows: [Outside; 13] = [
        // The lines moved: gv follows them, not the rows they were on.
        (LIST, "Z\nA\nB\nC\nD\nE\n", "jvjj<Esc>", Some((2, 4))),
        // So too when selected from below, and when a filter had the rows
        // built again before the edit.
        (LIST, "Z\nA\nB\nC\nD\nE\n", "jjjvkk<Esc>", Some((2, 4))),
        (
            LIST,
            "Z\nA\nB\nC\nD\nE\n",
            "jvjj<Esc>/A<CR>/<C-u><CR>",
            Some((2, 4)),
        ),
        // The person's own edits are followed by line: of the selected C,
        // then of A to the same text, lit; of the twin C past the end, then
        // the selected C rewritten the same way by another program, dim.
        (
            LIST,
            "C z\nB\nC z\nD\nE\n",
            "jvjj<Esc>kA z<CR>ggccC z<CR>",
            Some((1, 3)),
        ),
        (
            twins,
            "A\nB\nx 2026-09-29 C\nD\nx 2026-09-29 C\n",
            "jvjj<Esc>jx",
            None,
        ),
        // Reordered, with ids, among themselves: still by task, whichever
        // of them is the end.
        (
            IDS,
            "A id:a\nB id:b\nD id:d\nC id:c\nE id:e\n",
            "jvjj<Esc>",
            Some((1, 3)),
        ),
        (IDS, moved, "jvjj<Esc>", Some((1, 3))),
        // A task between the ends gone.
        (LIST, "A\nB\nD\nE\n", "jvjj<Esc>", None),
        // A task rewritten, at another length or at the same.
        (LIST, "Z\nA\nB +k\nC\nD\nE\n", "jvjj<Esc>", None),
        (LIST, "A\nB\nQ\nD\nE\n", "jvjj<Esc>", None),
        // Reordered without ids: not known to be the same tasks.
        (LIST, "B\nA\nC\nD\nE\n", "ggvjj<Esc>", None),
        // A task put between the ends: all shown, not as one run.
        (LIST, "A\nZ\nB\nC\nD\nE\n", "ggvj<Esc>", None),
        // Every task of it gone.
        (LIST, "A\nE\n", "jvjj<Esc>", None),
    ];
    for (file, after, typed, want) in rows {
        let mut model = then_after(file, typed, after, "gv");
        assert_eq!(model.selected_rows(), want, "{typed} {after:?}");
        if want.is_none() {
            // Dim with the reason, which looking again finds again: a dim
            // press drops nothing.
            assert_eq!(model.message.text(), Some(LIST_CHANGED), "{after:?}");
            press(&mut model, "gv");
            assert_eq!(model.message.text(), Some(LIST_CHANGED), "{after:?}");
        }
    }
}

/// On the list, after the keys typed, the rows `gv` selected, the reason
/// it said when it was dim (none: not checked), and the file once `d` is
/// pressed.
type GvThenD = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
    Option<(usize, usize)>,
);

/// What `gv` says when it is dim, and the lists of [`GV_THEN_D`].
const GONE: Option<&str> = Some(Notice::NoLastVisual.words());
const HIDDEN: Option<&str> = Some(Notice::VisualNotShown.words());
const CHANGED: Option<&str> = Some(LIST_CHANGED);
const KEEP: &str = "A\nB k\nC\nD k\nE\n";
const PASTED: &str = "A\nB\n2026-09-29 A id:t001\nC\nD\nE\n";
const TAKEN: &str = "A\n\n\n\nE\n";
const REV: &str = "A\nD\nC\nB\nE\n";
const MIXED: &str = "B\nA\nC\nD\nE\n";
const Z_LIST: &str = "A\nB\nZ\nC\nE\n";
const SORTED_EDIT: &str = "jvjj<Esc>:sort alpha<CR>GA q<CR>:sort<CR>gv";
const TWINS: &str = "C\nB\nA\nB\n";
const FOUR: &str = "A z\nB k\nC z\nB k\n";
const GIVEN: &str = "A z\n(D) B k\nC z\n(B) B k\n";
const LIT: Option<(usize, usize)> = Some((1, 3));
const TOP: Option<(usize, usize)> = Some((0, 2));

const GV_THEN_D: &[GvThenD] = &[
    (LIST, "jvjj<Esc>/D<CR>gv", HIDDEN, LIST, None),
    (LIST, "jvjj<Esc>/A<CR>gv", HIDDEN, LIST, None),
    (KEEP, "jvjj<Esc>/k<CR>gv", HIDDEN, KEEP, None),
    (KEEP, "jvjj<Esc>/k<CR>gv/<C-u><CR>gv", None, TAKEN, LIT),
    (LIST, "jvjjdgv", GONE, TAKEN, None),
    (LIST, "jvjj<Esc>kddgv", CHANGED, "A\nB\n\nD\nE\n", None),
    (LIST, "jvjj<Esc>kddgvugv", None, TAKEN, LIT),
    (LIST, "jvjj<Esc>ggyyjpgv", CHANGED, PASTED, None),
    (LIST, "jvjj<Esc>ggyyjpugv", None, TAKEN, LIT),
    (LIST, "jvjj<Esc>kA z<CR>gv", None, TAKEN, LIT),
    (LIST, "jvjj<Esc>A z<CR>ugv", None, TAKEN, LIT),
    (LIST, "jvjj<Esc>gg:'<lt>,'>append z<CR>gv", None, TAKEN, LIT),
    (REV, "jvjj<Esc>:sort alpha<CR>gv", None, TAKEN, LIT),
    (REV, "jvjj<Esc>:sort alpha<CR>A z<CR>gv", None, TAKEN, LIT),
    (MIXED, "jvjj<Esc>:sort alpha<CR>gv", CHANGED, MIXED, None),
    (
        MIXED,
        "jvjj<Esc>:sort alpha<CR>:sort manual<CR>gv",
        None,
        "B\n\n\n\nE\n",
        LIT,
    ),
    (Z_LIST, SORTED_EDIT, None, "A\n\n\n\nE\n", LIT),
    (LIST, "jvjjdugv", None, TAKEN, LIT),
    (LIST, "jvjjduugv", None, TAKEN, LIT),
    (LIST, "jvjjdu<C-r>gv", GONE, TAKEN, None),
    (LIST, "jvjj<Esc>ddgv", CHANGED, "A\nB\nC\n\nE\n", None),
    (LIST, "jvjj<Esc>ddugv", None, TAKEN, LIT),
    (LIST, "jvjj<Esc>ddu<C-r>gv", CHANGED, "A\nB\nC\n\nE\n", None),
    (
        LIST,
        "jvjj<Esc>ddggA z<CR>gv",
        CHANGED,
        "A z\nB\nC\n\nE\n",
        None,
    ),
    (LIST, "jvjj<Esc>ddggA z<CR>uugv", None, TAKEN, LIT),
    (LIST, "jvjj<Esc>dduGA z<CR>gv", None, "A\n\n\n\nE z\n", LIT),
    // Several writes took them: gone when none stands, however many did,
    // and each undo gives back what its write took, the ends with it.
    (LIST, "ggjvjj<Esc>ggjjddddggjddgv", GONE, TAKEN, None),
    (
        LIST,
        "ggjvjj<Esc>ggjjdddduggjddgv",
        CHANGED,
        "A\n\n\nD\nE\n",
        None,
    ),
    (LIST, "ggjvjj<Esc>ggjjddddggjdduuugv", None, TAKEN, LIT),
    (
        LIST,
        "ggjvjj<Esc>ggjjddddggjddugv",
        CHANGED,
        "A\nB\n\n\nE\n",
        None,
    ),
    (
        LIST,
        "ggjvjj<Esc>ggjjddddggjdduuu<C-r><C-r><C-r>gv",
        GONE,
        TAKEN,
        None,
    ),
    (
        "B z\nx 2026-01-01 X z\nC\n",
        "Gkvk<Esc>:archive<CR>u/z<CR>gvj",
        None,
        "B z\n\nC\n",
        Some((1, 1)),
    ),
    (
        // The undo of an archive leaves out the blank line.
        "\nx 2026-01-01 X\nC\nD\n",
        "ggv<Esc>:archive<CR>ugv",
        CHANGED,
        "x 2026-01-01 X\nC\nD\n",
        None,
    ),
    // Only the undo of the very write gives it back, or its redo, which the
    // next write ends.
    (
        LIST,
        "jvjj<Esc>ddggA z<CR>ugv",
        CHANGED,
        "A\nB\nC\n\nE\n",
        None,
    ),
    (
        LIST,
        "GoN<Esc>vk<Esc>uggA z<CR>gv",
        CHANGED,
        "A z\nB\nC\nD\nE\n",
        None,
    ),
    (LIST, "GoN<Esc>vk<Esc>uggA z<CR>ugv", CHANGED, LIST, None),
    (
        LIST,
        "GoN<Esc>v<Esc>uggA z<CR>gv",
        GONE,
        "A z\nB\nC\nD\nE\n",
        None,
    ),
    // Twins: one rewritten or put back is never taken for the other.
    (
        TWINS,
        "ggvjj<Esc>:sort alpha<CR>gg4<C-a>:sort manual<CR>gv",
        None,
        "\n\n\n(D) B\n",
        TOP,
    ),
    (
        FOUR,
        "ggvjj<Esc>/k<CR>GA q<CR>/<C-u><CR>gv",
        None,
        "\n\n\nB k q\n",
        TOP,
    ),
    (
        FOUR,
        "ggvjj<Esc>/k<CR>ggA q<CR>/<C-u><CR>gv",
        None,
        "\n\n\nB k\n",
        TOP,
    ),
    (
        GIVEN,
        "ggvjj<Esc>/k<CR>gg:pri 1 B<CR>u/<C-u><CR>gv",
        None,
        "\n\n\n(B) B k\n",
        TOP,
    ),
    (
        GIVEN,
        "ggvjj<Esc>:pri 2 B<CR>/k<CR>u/<C-u><CR>gv",
        None,
        "\n\n\n(B) B k\n",
        TOP,
    ),
    // A selected task that is not shown, whatever stands beside it in the
    // file and however it left the view: a sort, a filter, a switch, an
    // edit, a blocker opened again. One deleted since is the change that is
    // said. An edit of a task never selected takes nothing from it.
    (
        "D k\nC k\nX\nB\nA k\n",
        ":sort alpha<CR>ggvjjj<Esc>/k<CR>gv",
        HIDDEN,
        "D k\nC k\nX\nB\nA k\n",
        None,
    ),
    (
        "A k\nX\nB\nC k\n",
        ":sort alpha<CR>ggvjj<Esc>/k<CR>gv",
        HIDDEN,
        "A k\nX\nB\nC k\n",
        None,
    ),
    (
        "A k\nX k\nB\nC k\n",
        ":sort alpha<CR>ggvjj<Esc>:sort<CR>/k<CR>gv",
        HIDDEN,
        "A k\nX k\nB\nC k\n",
        None,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>Gvkk<Esc>/<C-u>z<CR>gv",
        HIDDEN,
        "A k z\nX\nB k\nC k z\n",
        None,
    ),
    (
        "A k\nx 2026-01-01 B\nC k\n",
        "ggvjj<Esc><C-w>5x<CR>/k<CR>gv",
        HIDDEN,
        "A k\nx 2026-01-01 B\nC k\n",
        None,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>ggvjj<Esc>kA<C-w>q<CR>/<C-u>z<CR>gv",
        HIDDEN,
        "A k z\nX\nB q\nC k z\n",
        None,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>ggvjj<Esc>kA<C-w><C-w>X<CR>/<C-u><CR>ggjjA q<CR>/z<CR>gv",
        HIDDEN,
        "A k z\nX\nX q\nC k z\n",
        None,
    ),
    (
        "A k z\nB k\nB k\nC k z\n",
        "/k<CR>ggvjjj<Esc>ggjA<C-w><C-w>Q<CR>ggjA<C-w><C-w>Q<CR>\
         /<C-u><CR>ggjA r<CR>/z<CR>gv",
        HIDDEN,
        "A k z\nQ r\nQ\nC k z\n",
        None,
    ),
    (
        "A k z\nQ\nB k\nB k\nC k z\n",
        "/k<CR>ggvjjj<Esc>ggjA<C-w><C-w>Q<CR>ggjA<C-w><C-w>Q<CR>\
         /<C-u><CR>ggjj2<C-a>/z<CR>gv",
        HIDDEN,
        "A k z\nQ\n(D) Q\n(D) Q\nC k z\n",
        None,
    ),
    (
        "A k\nX\nB\nC k\n",
        "ggvjjj<Esc>ggjdd/k<CR>gv",
        CHANGED,
        "A k\n\nB\nC k\n",
        None,
    ),
    (
        "(A) A z\n(B) B\n(C) C z\nX\n",
        ":sort priority<CR>ggvjj<Esc>ggj<C-a><C-a>/z<CR>gv",
        HIDDEN,
        "(A) A z\nB\n(C) C z\nX\n",
        None,
    ),
    (
        "A k\nB\nC k\nD\n",
        ":sort alpha<CR>ggvjj<Esc>kIZ<CR>/k<CR>gv",
        HIDDEN,
        "A k\nZB\nC k\nD\n",
        None,
    ),
    (
        "A z\nB dep:x\nC z\nX id:x\n",
        "<C-w>5jjx<CR>Gxggvjj<Esc>ugv",
        HIDDEN,
        "A z\nB dep:x\nC z\nX id:x\n",
        None,
    ),
    (
        "A z\nB dep:x\nC z\nX id:x\n",
        "Gx/-is:blocked<CR>ggvjj<Esc>/<C-u><CR>u/-is:blocked<CR>gv",
        HIDDEN,
        "A z\nB dep:x\nC z\nX id:x\n",
        None,
    ),
    (
        "A k z\nC k\nB k z\n",
        "/k<CR>Gcc<C-u>B q z<CR>vkk<Esc>/<C-u>z<CR>gv",
        HIDDEN,
        "A k z\nC k\nB q z\n",
        None,
    ),
    (
        "A k\nX\nB\nC k\n",
        ":sort alpha<CR>ggvjj<Esc>:add Bb<CR>/k<CR>gv",
        HIDDEN,
        "A k\nX\nB\nC k\n2026-09-29 Bb id:t001\n",
        None,
    ),
    (
        "A k\nB\nB\nC k\nD\n",
        "ggvjjj<Esc>ggjdd/k<CR>gv",
        CHANGED,
        "A k\n\nB\nC k\nD\n",
        None,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>ggvjj<Esc>/<C-u><CR>ggjA q<CR>/k<CR>gv",
        None,
        "\nX q\n\n\n",
        TOP,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>ggvjj<Esc>/<C-u><CR>ggj<C-a>/k<CR>gv",
        None,
        "\n(D) X\n\n\n",
        TOP,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>ggvjj<Esc>/<C-u><CR>ggj2<C-a>/k<CR>gv",
        None,
        "\n(D) X\n\n\n",
        TOP,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>ggvjj<Esc>/<C-u><CR>gg4<C-a>/k<CR>gv",
        None,
        "\n(D) X\n\n\n",
        TOP,
    ),
    (
        "A k z\nX\nB k\nC k z\n",
        "/k<CR>ggvjj<Esc>/<C-u><CR>ggjA q<CR>/z<CR>gv",
        HIDDEN,
        "A k z\nX q\nB k\nC k z\n",
        None,
    ),
    (
        "B\nA\nC\nD\nE\n",
        "jvjj<Esc>:sort alpha<CR>ggjA z<CR>:sort manual<CR>gv",
        None,
        "B z\n\n\n\nE\n",
        LIT,
    ),
    (
        "C\nB\nB\nA\n",
        ":sort alpha<CR>ggvj<Esc>j2<C-a>gv",
        None,
        "(D) C\n\n(D) B\n\n",
        Some((0, 1)),
    ),
    // The ends go with their tasks: `j` moves the end the cursor was on.
    (LIST, "jvjj<Esc>gvj", None, "A\n\n\n\n\n", Some((1, 4))),
    (
        "Z\nY\nA\nB\n",
        "Gvk<Esc>ggyyp:sort alpha<CR>gvj",
        None,
        "Z\n2026-09-29 Z id:t001\nY\nA\n\n",
        Some((1, 1)),
    ),
    // Archived tasks, which take no `d`.
    (
        "A\nx 2026-01-01 B\nx 2026-01-01 C\n",
        ":archive<CR><C-w>5x<C-w>5jjjx<CR>Gvkk<Esc>ggA z<CR>gv",
        None,
        "A z\n",
        TOP,
    ),
    // Without the open task on the same line of its own file.
    (
        "A\nx 2026-01-01 B\nx 2026-01-01 C\n",
        ":archive<CR><C-w>5x<C-w>5jjjx<CR>Gvk<Esc>ggA z<CR>A q<CR>gv",
        None,
        "A z q\n",
        Some((1, 2)),
    ),
    // One the undo took out of done.txt, whose redo a new write drops: the
    // undo of that write does not give it back.
    (
        "A\nx 2026-01-01 B\n",
        ":archive<CR><C-w>5x<C-w>5jjjx<CR>Gvk<Esc>uggA z<CR>ugv",
        CHANGED,
        "A\nx 2026-01-01 B\n",
        None,
    ),
];

fn gv_then_d((list, typed, says, file, want): GvThenD) {
    let dir = workdir(list);
    let mut model = model_of(dir.path());
    keys(&mut model, typed);
    assert_eq!(model.selected_rows(), want, "{typed}");
    let said = model.message.text();
    assert_eq!(says.or(said), said, "{typed}");
    keys(&mut model, "d");
    assert_eq!(todo_of(dir.path()), file, "{typed}");
}

#[test]
fn gv_follows_the_last_selection_across_a_reading() {
    // No selection ever made.
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "gv");
    assert_eq!(model.message.text(), Some(Notice::NoLastVisual.words()));

    // A write that keeps the tasks: gv selects them again, the cursor
    // on the end it was on, not the end a write happened to land on.
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "jvjjt");
    assert_eq!(model.mode(), Mode::Normal);
    keys(&mut model, "gv");
    assert_eq!(model.selection_ends(), Some((1, 3)));
    keys(&mut model, "j");
    assert_eq!(model.selected_rows(), Some((1, 4)));

    // A recalled range after an outside edit that puts a task between
    // them is dim, as gv is.
    let put = "A\n(A) B\nZ\n(A) C\n(A) D\nE\n";
    let mut model = then_after(LIST, "jvjj:pri A<CR>", put, ":<Up><CR>");
    assert_eq!(model.message.text(), Some(LIST_CHANGED));
    keys(&mut model, "<Esc>gv");
    assert_eq!(model.message.text(), Some(LIST_CHANGED));

    // A filter that hides an end, or a task between the ends, without
    // deleting its line: dim, with the reason that it is not shown. A
    // write that removes the tasks: nothing to select again until it is
    // undone. One that removes some, an end or not, or puts a task
    // between the ends: dim. Then `d` writes nothing; undone, gv is lit
    // again, and `d` takes B to D. The person's own edit of a selected
    // task keeps it, wherever the task is sorted and whatever twins it has.
    // A sort that keeps the tasks in one run keeps them; one that puts a
    // task between them is dim, and lit again when sorted back.
    for row in GV_THEN_D {
        gv_then_d(*row);
    }

    // An outside edit that takes the tasks while they are selected ends
    // the selection: nothing to select again either.
    let model = then_after(LIST, "jvj", "A\nD\nE\n", "gv");
    assert_eq!(model.message.text(), Some(Notice::NoLastVisual.words()));
}

// The lines kept for the undo of a delete no longer fit the file once another
// program wrote it.
#[test]
fn a_delete_undone_after_an_outside_edit_leaves_gv_dim() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "jvjj<Esc>kdd");
    fs::write(dir.path().join("todo.txt"), "A\nB\n\nD\nE z\n")
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    keys(&mut model, "ugv");
    assert_eq!(todo_of(dir.path()), "A\nB\nC\nD\nE z\n");
    assert_eq!(model.message.text(), CHANGED);
}

#[test]
fn v_does_nothing_on_an_empty_list() {
    let dir = workdir("");
    let mut model = model_of(dir.path());
    press(&mut model, "v");
    assert_eq!(model.mode(), Mode::Normal);
}

#[test]
fn only_the_visual_keys_act() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "v/sju");
    assert_eq!(model.mode(), Mode::Visual);
    assert!(model.line.is_none());
    assert_eq!(todo_of(dir.path()), LIST);
}

#[test]
fn the_status_line_counts_the_selection() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "jvj");
    let lines = screen(&model, 80, 24);
    let status = lines.last().map_or("", String::as_str);
    assert!(status.starts_with(" V  sort(manual)"), "{status}");
    assert!(status.contains(" 3|5\u{2502}2 "), "{status}");
}

#[test]
fn a_selection_is_one_write_and_ends_on_its_first_task() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "jvjjd");
    assert_eq!(todo_of(dir.path()), "A\n\n\n\nE\n");
    assert_eq!(model.mode(), Mode::Normal);
    // The cursor is on E, the next shown row.
    assert_eq!(model.cursor, 1);
    press(&mut model, "u");
    assert_eq!(todo_of(dir.path()), LIST);
}

#[test]
fn a_refused_action_keeps_the_selection() {
    let dir = workdir("A\nx 2026-01-01 B\nC\n");
    let mut model = model_of(dir.path());
    press(&mut model, "vjt");
    assert_eq!(model.mode(), Mode::Visual);
    assert_eq!(model.selected_rows(), Some((0, 1)));
    assert_eq!(model.message.text(), Some(Notice::SomeDone.words()));
}

#[test]
fn a_delete_or_a_priority_takes_tasks_of_any_state() {
    const DOING: &str = "B started:2026-09-28T0700Z owner:me";
    for (strokes, want) in [
        ("vjd", "\n\nC\n".to_owned()),
        ("vj<C-x>", format!("(A) A\n(A) {DOING}\nC\n")),
    ] {
        let dir = workdir(format!("A\n{DOING}\nC\n"));
        let mut model = model_of(dir.path());
        keys(&mut model, strokes);
        assert_eq!(todo_of(dir.path()), want, "{strokes}");
    }
}

#[test]
fn a_counted_action_never_shows_visual() {
    let dir = workdir("A\nx 2026-01-01 B\nC\n");
    let mut model = model_of(dir.path());
    press(&mut model, "2t");
    assert_eq!(model.mode(), Mode::Normal);
    assert_eq!(model.message.text(), Some(Notice::SomeDone.words()));
}

#[test]
fn a_block_moves_and_the_selection_stays() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "vjJ");
    assert_eq!(todo_of(dir.path()), "C\nA\nB\nD\nE\n");
    assert_eq!(model.mode(), Mode::Visual);
    assert_eq!(model.selected_rows(), Some((1, 2)));
    press(&mut model, "JKK");
    assert_eq!(todo_of(dir.path()), LIST);
    assert_eq!(model.selected_rows(), Some((0, 1)));
}

#[test]
fn a_block_at_the_end_stays_put() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "GkvjJ");
    assert_eq!(todo_of(dir.path()), LIST);
    assert_eq!(model.selected_rows(), Some((3, 4)));
}

#[test]
fn dot_after_a_block_move_moves_that_many_rows() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "vjJ<Esc>gg.");
    assert_eq!(todo_of(dir.path()), "B\nC\nA\nD\nE\n");
}

#[test]
fn dot_after_a_selection_repeats_over_as_many_tasks() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "vjxj.");
    let want =
        "x 2026-09-29 A\nx 2026-09-29 B\nC\nx 2026-09-29 D\nx 2026-09-29 E\n";
    assert_eq!(todo_of(dir.path()), want);
}

#[test]
fn a_reload_that_empties_the_list_ends_the_selection() {
    // Then the next writing key is about no line that was selected, and
    // looks again, as does the same key after a refill.
    for (then, says) in [("", None), ("P\nQ\n", LOOK)] {
        let dir = workdir(LIST);
        let mut model = model_of(dir.path());
        press(&mut model, "jv");
        fs::write(dir.path().join("todo.txt"), "")
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut model);
        assert_eq!(model.mode(), Mode::Normal);
        assert_eq!(model.visual, None);
        fs::write(dir.path().join("todo.txt"), then)
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut model);
        keys(&mut model, "x");
        assert_eq!(todo_of(dir.path()), then);
        assert_eq!(model.message.text(), says);
    }
}

const IDS: &str = "A id:a\nB id:b\nC id:c\nD id:d\nE id:e\n";

#[test]
fn a_reload_that_swaps_or_takes_selected_lines_never_grows_the_selection() {
    // The list, the keys, the readings split on `|`, the rows selected and
    // the cursor after.
    let cases = [
        (LIST, "jvj", "A\nE\nC\nD\nB\n", None, 2),
        (LIST, "Gvkk", "A\nB\nC\nD\n", Some((2, 3)), 2),
        // Both ends gone: the task between them is all that is left.
        (LIST, "jvjj", "C\nE\n", Some((0, 0)), 0),
        // A task never selected comes between the selected ones.
        (
            IDS,
            "jvj",
            "A id:a\nB id:b\nZ\nC id:c\nD id:d\nE id:e\n",
            None,
            3,
        ),
        (
            IDS,
            "jvj",
            "A id:a\nB id:b\nD id:d\nE id:e\nC id:c\n",
            None,
            4,
        ),
        // Selected tasks reordered among themselves stay all selected; the
        // cursor goes to the end on its task's side of the anchor's, which
        // may be another selected task.
        (
            IDS,
            "vjj",
            "A id:a\nC id:c\nB id:b\nD id:d\nE id:e\n",
            Some((0, 2)),
            2,
        ),
        (
            IDS,
            "vjj",
            "B id:b\nA id:a\nC id:c\nD id:d\nE id:e\n",
            Some((0, 2)),
            2,
        ),
        (
            IDS,
            "jjvkk",
            "B id:b\nA id:a\nC id:c\nD id:d\nE id:e\n",
            Some((0, 2)),
            0,
        ),
    ];
    for (todo, typed, now, lit, cursor) in cases {
        let dir = workdir(todo);
        let mut model = model_of(dir.path());
        press(&mut model, typed);
        for reading in now.split('|') {
            fs::write(dir.path().join("todo.txt"), reading)
                .unwrap_or_else(|e| panic!("{e}"));
            reload(&mut model);
        }
        assert_eq!(model.selected_rows(), lit, "{typed} {now:?}");
        assert_eq!(model.cursor, cursor, "{typed} {now:?}");
    }
}

#[test]
fn a_prompt_cancelled_keeps_the_selection_and_a_written_one_ends_it() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "vjgt");
    assert_eq!(model.mode(), Mode::Command);
    keys(&mut model, "<Esc>");
    assert_eq!(
        (model.mode(), model.selected_rows()),
        (Mode::Visual, Some((0, 1)))
    );
    keys(&mut model, "gt+x<CR>");
    assert_eq!(todo_of(dir.path()), "A +x\nB +x\nC\nD\nE\n");
    assert_eq!(model.mode(), Mode::Normal);
}

#[test]
fn a_prompt_that_changes_nothing_keeps_the_lines_selected_through_an_insert() {
    let dir = workdir("A +x\nB +x\nC\n");
    let mut model = model_of(dir.path());
    press(&mut model, "vjgt+x");
    fs::write(dir.path().join("todo.txt"), "N\nA +x\nB +x\nC\n")
        .unwrap_or_else(|e| panic!("{e}"));
    keys(&mut model, "<CR>");
    assert_eq!(todo_of(dir.path()), "N\nA +x\nB +x\nC\n");
    assert_eq!(model.selected_rows(), Some((1, 2)));
    assert_eq!(model.mode(), Mode::Visual);
}

#[test]
fn a_count_before_an_action_in_visual_mode_is_dropped() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "vj3x");
    let todo = todo_of(dir.path());
    let done = todo.lines().filter(|l| l.starts_with("x ")).count();
    assert_eq!(done, 2, "{todo}");
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    press(&mut model, "vj3J");
    assert_eq!(todo_of(dir.path()), "C\nA\nB\nD\nE\n");
}

#[test]
fn dot_after_a_prompt_over_a_selection_repeats_over_as_many_tasks() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "vjgt+x<CR>jj.");
    assert_eq!(todo_of(dir.path()), "A +x\nB +x\nC +x\nD +x\nE\n");
}

#[test]
fn a_pane_key_digit_is_no_count_in_visual_mode() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "V<C-w>2j");
    assert_eq!(model.selected_rows(), Some((0, 1)));
}

// A reading leaves what is typed on an open line, even one that empties the
// list and so ends the selection, or in a field.
#[test]
fn a_reload_keeps_the_keys_typed_on_an_open_line_or_in_a_field() {
    for (mode, typed, read) in [
        ("command", "jvgdj", ""),
        ("insert", "jccj", "A\nB\nC\nD\nE\nF\n"),
    ] {
        let dir = workdir(LIST);
        fs::write(
            dir.path().join("keys.toml"),
            format!("[{mode}]\ncancel = [\"jk\"]\n"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let mut model = model_of(dir.path());
        press(&mut model, typed);
        fs::write(dir.path().join("todo.txt"), read)
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut model);
        press(&mut model, "k");
        let closed = model.line.is_none() && model.edit.is_none();
        assert!(closed, "{mode}: j then k closes it");
    }
}

const ABC: &str = "A\nB\nC\n";
const ABCD: &str = "A\nB\nC\nD\n";
const BNC: &str = "A\nB\nN\nC\nD\n";
const ZABCD: &str = "Z\nA\nB\nC\nD\n";
const LOOK: Option<&str> = Some(LIST_CHANGED);
/// What a prompt says of the same, as a field does.
const KEPT: Option<&str> = Some(Notice::Refused.words());
const SAME: &str = "A\nB +k\nC\n";
const LINKED: &str = "A https://a.test +k\nB\n";
const CLOSED: &str = "x 2026-09-01 A\nx 2026-09-01 B\n";
const CLOSED_K: &str = "x 2026-09-01 A +k\nx 2026-09-01 B\n";
const TWIN: &str = "A\n(A) B\nC\n";
const TWINNED: &str = "A\nA\n(A) B\nC\n";
const AT_END: &str = "A\n(A) B\nC\nA\n";
const ARCHIVED_C: &str = "A\nB\n|x 2026-09-01 C\n";
const BDUE: &str = "B due:2026-10-02\n";
const DUE_AB: &str = "A due:2026-09-29\nB due:2026-09-29\nC\nD\n";
const DUE_ABD: &str = "A due:2026-09-29\nB due:2026-09-29\nD\n";
const DUE: Option<&str> = Some(Notice::DueToday.words());
const PASTE: Option<&str> = Some("nothing to paste");
const WAITS: &str = "A dep:z\nC\nZ id:z\n";
const WAITS_Z: &str = "A dep:z\nZ id:z\n";
const SOME_ARCHIVED: Option<&str> = Some(Notice::SomeArchived.words());

/// The file, the done file after a `|`, keys to where they are typed, those
/// typed before each reading, split by `|` as the readings are, what it
/// reads, each reading after a `|`, those typed after, the file left, and
/// the word said.
type Under = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const UNDER_WAY: &[Under] = &[
    (ABC, "j", "d", "A\nC\n", "d", "A\nC\n", LOOK),
    (ABC, "j", "d", "A\nC\n", "ddd", "A\n", None),
    (ABC, "j", "d", "A\nB2\nC\n", "d", "A\nB2\nC\n", LOOK),
    (ABC, "j", "d", "A\nB +k\nC\n", "d", "A\nB +k\nC\n", LOOK),
    (ABC, "j", "d", "C\nB\nA\n", "d", "C\nB\nA\n", LOOK),
    (ABC, "j", "d", "A\nB\nB\nC\n", "d", "A\nB\nB\nC\n", LOOK),
    // A field or prompt opens, and its commit says so.
    (
        ABC,
        "j",
        "g",
        "A\nB +k\nC\n",
        "dfri<CR>",
        "A\nB +k\nC\n",
        KEPT,
    ),
    (
        ABC,
        "j",
        "g",
        "A\nB +k\nC\n",
        "dfri<CR><CR>",
        "A\nB +k due:2026-10-02\nC\n",
        None,
    ),
    (
        ABC,
        "j",
        "c",
        "A\nB +k\nC\n",
        "cN<CR>",
        "A\nB +k\nC\n",
        LOOK,
    ),
    (ABC, "j", "g", "A\nB +k\nC\n", "g", "A\nB +k\nC\n", None),
    (ABC, "j", "2", "A\nB +k\nC\n", "j", "A\nB +k\nC\n", None),
    (ABC, "j", "2", "A\nB +k\nC\n", "J", "A\nB +k\nC\n", LOOK),
    (CLOSED, "gg", "2", CLOSED_K, "<C-x>", CLOSED_K, None),
    // A key that reads the count judges the tasks it still covers, as the
    // footer does; the one it shows refused stays refused.
    (ARCHIVED_C, "gg", "2", "B\n", "gdfri<CR>", "B\n", KEPT),
    (ARCHIVED_C, "gg", "2", "B\n", "gdfri<CR><CR>", BDUE, None),
    (ARCHIVED_C, "gg", "2", "B\n", "dd", "B\n", LOOK),
    (ABC, "j", "y", "A\nC\n", "yP", "A\nC\n", PASTE),
    (ABCD, "j", "vj", "A\nB\nD\n", "yP", "A\nB\nD\n", PASTE),
    (ARCHIVED_C, "gg", "2", "B\n", "yyP", "B\n", PASTE),
    // A dim key refuses over them, never over a row it never covered.
    (DUE_AB, "gg", "3", DUE_ABD, "gD", DUE_ABD, DUE),
    (
        WAITS,
        "gg",
        "2",
        WAITS_Z,
        "x",
        WAITS_Z,
        Some(
            "task 1 is blocked by 2 (Z) — finish what it waits for first, \
             or use :do 1 --ignore-blocked",
        ),
    ),
    // One that covers none stays lit, for no task it never covered.
    (ARCHIVED_C, "gg", "2", "Z\n", "dd", "Z\n", LOOK),
    (
        ARCHIVED_C,
        "j",
        "2",
        "Z\nA\nB\n",
        "gd",
        "Z\nA\nB\n",
        SOME_ARCHIVED,
    ),
    (CLOSED, "gg", "vj", CLOSED_K, "<C-x>", CLOSED_K, None),
    (
        "A due:2030-01-01\nB\nC\n",
        "Ggd2030-01-01<CR>|gg",
        "2",
        "A due:2030-01-01 +k\nB\nC due:2030-01-01\n",
        ".",
        "A due:2030-01-01 +k\nB\nC due:2030-01-01\n",
        LOOK,
    ),
    (
        ABC,
        "j",
        "g",
        "A\nB +k\nC\n",
        "oN<CR>",
        "A\nB +k\nC\n",
        LOOK,
    ),
    (
        ABC,
        "j",
        "g",
        "A\nZ id:z\nC\n",
        "oN<CR>",
        "A\nZ id:z\nC\n",
        LOOK,
    ),
    (
        ABC,
        "<C-a>j",
        "2",
        "(A) A\nB +k\nC\n",
        ".",
        "(A) A\nB +k\nC\n",
        LOOK,
    ),
    (ABC, "j", "2", "A\nB\n", "x", "A\nB\n", LOOK),
    (
        ABC,
        "jyyp",
        "2",
        "A\nB\nB\nC +k\n",
        ".",
        "A\nB\nB\n2026-09-29 B id:t002\nC +k\n",
        None,
    ),
    (
        "(A) B\n|x 2026-09-01 Done\n",
        "s",
        "2",
        "(B) N\n(A) B\n",
        "x",
        "(B) N\n(A) B\n",
        LOOK,
    ),
    (
        ABC,
        "j",
        "d",
        "A\nB +k\nC\n|N\nA\nB +k\nC\n",
        "d",
        "N\nA\nB +k\nC\n",
        LOOK,
    ),
    (
        ABC,
        "j",
        "?g",
        SAME,
        "gqx",
        "A\nx 2026-09-29 B +k\nC\n",
        None,
    ),
    (ABC, "j", "2", SAME, "o", SAME, None),
    (ABC, "j", "2", SAME, "O", SAME, None),
    (
        ABC,
        "yyj",
        "2",
        SAME,
        "p",
        "A\nB +k\n2026-09-29 A id:t001\nC\n",
        None,
    ),
    (
        ABC,
        "yyj",
        "2",
        SAME,
        "P",
        "A\n2026-09-29 A id:t001\nB +k\nC\n",
        None,
    ),
    (
        "A https://a.test\nB\n",
        "gg",
        "g",
        LINKED,
        "x",
        LINKED,
        None,
    ),
    (ABC, "j", "d", "A\nB +k\nC\n", "<Esc>dd", "A\nC\n", None),
    (ABC, "j", "d", "Z\nA\nB\nC\n", "d", "Z\nA\nC\n", None),
    (ABC, "j", "d", "B\nC\n", "d", "C\n", None),
    (ABC, "j", "d", "A\nB\nC +k\n", "d", "A\nC +k\n", None),
    (ABCD, "j", "2", "A\nC\nD\n", "dd", "A\nC\nD\n", LOOK),
    (
        ABCD,
        "j",
        "2",
        "A\nB\nN\nC\nD\n",
        "dd",
        "A\nB\nN\nC\nD\n",
        LOOK,
    ),
    // A count typed across a reading is refused once, though its lines
    // only shifted.
    (ABCD, "j", "2", ZABCD, "dd", ZABCD, LOOK),
    (ABCD, "j", "2", ZABCD, "3gd", ZABCD, LOOK),
    (
        ABCD,
        "j",
        "2",
        ZABCD,
        "gdfri<CR><CR>",
        "Z\nA\nB due:2026-10-02\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        "A due:2030-01-01\nB\nC\n",
        "Ggd2030-01-01<CR>|gg",
        "2",
        "Z\nA due:2030-01-01\nB\nC due:2030-01-01\n",
        ".",
        "Z\nA due:2030-01-01\nB\nC due:2030-01-01\n",
        LOOK,
    ),
    // A refusal left over opens a later prompt on its own tasks, refused
    // once.
    (
        ABC,
        "j",
        "2gd",
        "A\nB2\nC\n",
        "fri<Esc>jgdfri<CR><CR>",
        "A\nB2\nC due:2026-10-02\n",
        None,
    ),
    (
        ABC,
        "v<Esc>j",
        "g",
        "A\nB2\nC\n",
        "d<Esc>gvgdfri<CR><CR>",
        "A due:2026-10-02\nB2\nC\n",
        None,
    ),
    // A prompt opened right after a reading ended the selection keeps the
    // refusal past its `<Esc>`.
    (ABCD, "j", "vj", "A\nD\n", "gd<Esc>x", "A\nD\n", LOOK),
    (
        ABCD,
        "j",
        "vj",
        "A\nD\n",
        "gd<Esc>gdfri<CR>",
        "A\nD\n",
        KEPT,
    ),
    (
        ABC,
        "j",
        "gd",
        "A2\nB2\nC\n",
        "fri<CR>",
        "A2\nB2\nC\n",
        KEPT,
    ),
    (ABC, "j", "gd", SAME, "fri<CR>", SAME, KEPT),
    (ABC, "j", "gd", "C\nB\nA\n", "fri<CR>", "C\nB\nA\n", KEPT),
    (ABC, "gg", "2gd", "B\nC\n", "fri<CR>", "B\nC\n", KEPT),
    // A prompt opened after the reading on a count typed before it is
    // about the tasks the count covered, narrowed as a selection is, not
    // the rows now below the cursor; digits typed after it add nothing.
    (
        ABCD,
        "j",
        "2",
        "A\nB\nC2\nD\n",
        "3gd",
        "A\nB\nC2\nD\n",
        LOOK,
    ),
    (ABCD, "j", "2", BNC, "gdfri<CR>", BNC, KEPT),
    (ABCD, "j", "2", BNC, "gdfri<CR><CR><CR>", BNC, KEPT),
    (ABCD, "j", "2", BNC, "gt+k<CR><CR><CR>", BNC, KEPT),
    // A twin of a covered task refuses until `<Esc>`, before the prompt
    // opens as after: nothing tells which of the two was counted.
    (TWIN, "gg", "2", TWINNED, "gdfri<CR><CR><CR>", TWINNED, KEPT),
    (TWIN, "gg", "vj", AT_END, "gdfri<CR><CR><CR>", AT_END, KEPT),
    (TWIN, "gg", "2gd", TWINNED, "fri<CR><CR><CR>", TWINNED, KEPT),
    (TWIN, "gg", "2gd", AT_END, "fri<CR><CR><CR>", AT_END, KEPT),
    // An insert between the tasks of an open prompt refuses its `<CR>`
    // once, for a count as for a selection.
    (ABCD, "j", "vjgd", BNC, "fri<CR>", BNC, KEPT),
    // That refusal is the prompt's: its `<Esc>` drops it.
    (
        ABCD,
        "j",
        "2gd",
        BNC,
        "fri<Esc>x",
        "A\nx 2026-09-29 B\nN\nC\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vjgd",
        BNC,
        "fri<Esc>gdfri<CR>",
        "A\nB\nN\nC due:2026-10-02\nD\n",
        None,
    ),
    (ABCD, "j", "2gd", BNC, "fri<CR>", BNC, KEPT),
    (
        ABCD,
        "j",
        "2gd",
        BNC,
        "fri<CR><CR>",
        "A\nB due:2026-10-02\nN\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vjgd",
        BNC,
        "fri<CR><CR>",
        "A\nB due:2026-10-02\nN\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        "A\nB +k\nC +k\nD\n",
        "j",
        "2",
        "A\nB +k\nN\nC +k\nD\n",
        "gT+k<CR><CR><CR>",
        "A\nB +k\nN\nC +k\nD\n",
        KEPT,
    ),
    (
        ABCD,
        "j",
        "2",
        "A\nC\nD\n",
        "gdfri<CR><CR>",
        "A\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "2",
        "A\nB\nC t:2099-01-01\nD\n",
        "gdfri<CR><CR>",
        "A\nB due:2026-10-02\nC t:2099-01-01\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "2",
        "A\nB\nN\nC\nD\n|A\nB\nC\nD\n",
        "gdfri<CR><CR><CR>",
        ABCD,
        KEPT,
    ),
    // Nothing the count covered is shown: no task is written.
    (
        ABCD,
        "j",
        "2",
        "A\nD\n",
        "gdfri<CR><CR><CR>",
        "A\nD\n",
        KEPT,
    ),
    (
        ABCD,
        "j",
        "2",
        "A\nB t:2099-01-01\nC t:2099-01-01\nD\n",
        "gdfri<CR><CR><CR>",
        "A\nB t:2099-01-01\nC t:2099-01-01\nD\n",
        KEPT,
    ),
    // Two readings narrow a count as they do a selection.
    (
        ABCD,
        "j",
        "2",
        "A\nB\nC t:2099-01-01\nD\n|A\nB\nC\nD\n",
        "gdfri<CR><CR>",
        "A\nB due:2026-10-02\nC\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nB\nC t:2099-01-01\nD\n|A\nB\nC\nD\n",
        "gdfri<CR><CR>",
        "A\nB due:2026-10-02\nC\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nD\n",
        "gdfri<CR><CR><CR>",
        "A\nD\n",
        KEPT,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nB\nN\nC\nD\n|A\nB\nC\nD\n",
        "gdfri<CR><CR><CR>",
        ABCD,
        KEPT,
    ),
    (
        ABCD,
        "j",
        "2",
        "A\nB2\nC\nD\n",
        "gdfri<CR><CR>",
        "A\nB2 due:2026-10-02\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "2gd",
        "A\nC\nD\n",
        "fri<CR><CR><CR>",
        "A\nC\nD\n",
        KEPT,
    ),
    (
        ABCD,
        "j",
        "2gd",
        "A\nB\nC t:2099-01-01\nD\n",
        "fri<CR><CR><CR>",
        "A\nB\nC t:2099-01-01\nD\n",
        KEPT,
    ),
    (
        ABCD,
        "j",
        "2gd",
        "A\nB\nN\nC\nD\n",
        "fri<CR><CR>",
        "A\nB due:2026-10-02\nN\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "2gd",
        "A\nB2\nC\nD\n",
        "fri<CR><CR>",
        "A\nB2 due:2026-10-02\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nC\nD\n",
        "gdfri<CR><CR>",
        "A\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nB\nC t:2099-01-01\nD\n",
        "gdfri<CR><CR>",
        "A\nB due:2026-10-02\nC t:2099-01-01\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nB\nN\nC\nD\n",
        "gdfri<CR><CR><CR>",
        BNC,
        KEPT,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nB2\nC\nD\n",
        "gdfri<CR><CR>",
        "A\nB2 due:2026-10-02\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vjgd",
        "A\nC\nD\n",
        "fri<CR><CR><CR>",
        "A\nC\nD\n",
        KEPT,
    ),
    (
        ABCD,
        "j",
        "vjgd",
        "A\nB\nC t:2099-01-01\nD\n",
        "fri<CR><CR><CR>",
        "A\nB\nC t:2099-01-01\nD\n",
        KEPT,
    ),
    (
        ABCD,
        "j",
        "vjgd",
        "A\nB\nN\nC\nD\n",
        "fri<CR><CR>",
        "A\nB due:2026-10-02\nN\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vjgd",
        "A\nB2\nC\nD\n",
        "fri<CR><CR>",
        "A\nB2 due:2026-10-02\nC due:2026-10-02\nD\n",
        None,
    ),
    ("A\nA\n", "gg", "gd", "A\n", "fri<CR>", "A\n", KEPT),
    (
        ABC,
        "gg",
        "vjgd",
        "A\nB2\nC\n",
        "fri<CR>",
        "A\nB2\nC\n",
        KEPT,
    ),
    (ABC, "gg", "vj", "A\nB2\nC\n", "x", "A\nB2\nC\n", LOOK),
    (ABC, "gg", "vj", "A\nC\n", "x", "A\nC\n", LOOK),
    (ABC, "gg", "vj", "A\nN\nB\nC\n", "x", "A\nN\nB\nC\n", LOOK),
    (ABC, "gg", "vj", "A2\nB\nC\n", "jd", "A2\nB\nC\n", LOOK),
    (
        ABC,
        "gg",
        "vj",
        "A\nB2\nC\n",
        "gdfri<CR>",
        "A\nB2\nC\n",
        KEPT,
    ),
    (
        ABC,
        "gg",
        "vj",
        "A\nB2\nC\n",
        "gdfri<CR><CR>",
        "A due:2026-10-02\nB2 due:2026-10-02\nC\n",
        None,
    ),
    (ABC, "gg", "vjgd", SAME, "<Esc>x", SAME, LOOK),
    (
        ABC,
        "gg",
        "vj",
        "A\nB2\nC\n",
        ":tag w<CR>",
        "A\nB2\nC\n",
        LOOK,
    ),
    (
        "A\nB\nC\nD\nE\n",
        "j",
        "vj",
        "A\nE\nC\nD\nB\n",
        "dd",
        "A\nE\nC\nD\nB\n",
        LOOK,
    ),
    (LIST, "j", "vj", "A\nD\nE\n", "x", "A\nD\nE\n", LOOK),
    (
        LIST,
        "j",
        "vj",
        "A\nC\nD\nE\n|A\nD\nE\n",
        "x",
        "A\nD\nE\n",
        LOOK,
    ),
    // Keys that act on no task come between: the refusal waits for the
    // first that writes. A selection the reading ended holds no task, so
    // `yy` copies the row drawn.
    (LIST, "j", "vj", "A\nD\nE\n", "kx", "A\nD\nE\n", LOOK),
    (LIST, "j", "vj", "A\nD\nE\n", "yyx", "A\nD\nE\n", LOOK),
    (LIST, "j", "vj", "A\nD\nE\n", "d<Esc>x", "A\nD\nE\n", LOOK),
    (LIST, "j", "vj", "A\nD\nE\n", ":<Esc>x", "A\nD\nE\n", LOOK),
    // A field opens on the task now shown; its commit says so once, the
    // text kept, and the next writes it.
    (LIST, "j", "vj", "A\nD\nE\n", "ccN<CR>", "A\nD\nE\n", LOOK),
    (
        LIST,
        "j",
        "vj",
        "A\nD\nE\n",
        "ccN<CR><CR>",
        "A\nN\nE\n",
        None,
    ),
    // The person's own write shows them the list.
    (
        LIST,
        "j",
        "vj",
        "A\nD\nE\n",
        "oN<CR><Esc>x",
        "A\nD\nx 2026-09-29 2026-09-29 N id:t001\nE\n",
        None,
    ),
    // So does a refusal of the core that the list changed.
    (
        LIST,
        "jjjx|ggj",
        "vj",
        "A\nx 2026-09-29 D2\nE\n",
        "ux",
        "A\nD2\nE\n",
        None,
    ),
    (
        LIST,
        "Gdd|ggj",
        "vj",
        "A\nD\n",
        "ux",
        "A\nD\nx 2026-09-29 E\n",
        None,
    ),
    (
        ABC,
        "gg",
        "vj",
        "A\nB2\nC\n",
        "<Esc>x",
        "A\nx 2026-09-29 B2\nC\n",
        None,
    ),
    (ABC, "gg", "vj", "Z\nA\nB\nC\n", "d", "Z\nC\n", None),
    (ABC, "gg", "vj", "A\nB\nC2\n", "d", "C2\n", None),
    (
        ABC,
        "gg",
        "2gd",
        "C\n",
        "fri<CR><Esc>x",
        "x 2026-09-29 C\n",
        None,
    ),
    (
        "A +k\nB +k\nC +k\n",
        "<C-w>3x|<C-w>1j",
        "d",
        "A +k\nB\nC +k\n",
        "d",
        "A +k\nB\nC +k\n",
        LOOK,
    ),
    // A count typed across a reading, after an earlier reading ended a
    // selection, opens on the tasks it covered, or on none; the refusal
    // owed outlives the keys.
    (
        ABC,
        "",
        "vj|j3",
        "C\n|C\nN\n",
        "gdfri<CR><CR>",
        "C due:2026-10-02\nN\n",
        None,
    ),
    (ABC, "", "vj|j3", "\n|N\n", "gdfri<CR><CR>", "N\n", KEPT),
    (ABC, "", "vj|j3", "C\n|C\nN\n", "jx", "C\nN\n", LOOK),
    (
        ABCD,
        "j",
        "2",
        ZABCD,
        "jx",
        "Z\nA\nB\nC\nx 2026-09-29 D\n",
        None,
    ),
    (
        ABCD,
        "j",
        "2",
        "Z\nA\nB\nC\nD\n|Y\nZ\nA\nB\nC\nD\n",
        "gdfri<CR><CR>",
        "Y\nZ\nA\nB due:2026-10-02\nC due:2026-10-02\nD\n",
        None,
    ),
    (
        ABCD,
        "j",
        "vj",
        "A\nB +k\nC\nD\n|A\nD\n",
        "jgdfri<CR><CR>",
        "A\nD due:2026-10-02\n",
        None,
    ),
];

// Keys typed on a task refuse at the last of them when a reading took the
// line from under them, or cannot tell it did not, and read the files again;
// so does a count typed before any reading. `y` refuses as a key that writes
// does. Keys with no count on a line that only shifted go on.
#[test]
fn a_reading_taking_the_line_from_under_the_keys_typed_refuses_the_last() {
    for &(todo, to, typed, outside, then, want, says) in UNDER_WAY {
        let (todo, done) = todo.split_once('|').unwrap_or((todo, ""));
        let dir = workdir(todo);
        fs::write(dir.path().join("done.txt"), done)
            .unwrap_or_else(|e| panic!("{e}"));
        let config = Config {
            hidden_tasks: vec![Hidden::Later],
            ..alone()
        };
        let mut model = started(deps(dir.path(), config));
        to.split('|').for_each(|part| settled(&mut model, part));
        let mut before = typed.split('|');
        for reading in outside.split('|') {
            keys(&mut model, before.next().unwrap_or(""));
            fs::write(dir.path().join("todo.txt"), reading)
                .unwrap_or_else(|e| panic!("{e}"));
            reload(&mut model);
        }
        keys(&mut model, then);
        let file = todo_of(dir.path());
        let lines: Vec<&str> =
            file.lines().filter(|l| !l.is_empty()).collect();
        let name = format!("{typed} {outside} {then}");
        assert_eq!(lines.join("\n") + "\n", want, "{name}");
        let said = model.message.text();
        if says.is_some() {
            assert_eq!(said, says, "{name}");
            assert!(model.visual.is_none(), "{name}: it ends");
            let colon = then.starts_with(':') && model.line.is_some();
            assert!(!colon, "{name}: the `:` line closes");
        } else {
            assert_ne!(said, LOOK, "{name}");
        }
    }
}

/// The text of the `:` line open, if one is.
fn typed(model: &Model) -> Option<String> {
    model.line.as_ref().map(|l| l.field.text().to_owned())
}

/// What keys after the range of the selection of B and C leave: the file,
/// the `:` line open, the rows selected and the message.
struct Ranged {
    list: &'static str,
    keys: &'static str,
    file: &'static str,
    line: Option<&'static str>,
    rows: Option<(usize, usize)>,
    says: Option<&'static str>,
    cursor: Option<usize>,
}

const ONLY: &str = "the selected tasks are the only tasks \u{2014} leave out the task numbers or ids";

const B_AND_C: Option<(usize, usize)> = Some((1, 2));

const fn ran(keys: &'static str, file: &'static str) -> Ranged {
    Ranged {
        list: LIST,
        keys,
        file,
        line: None,
        rows: None,
        says: None,
        cursor: None,
    }
}

/// A refusal: the file as it was, the line and the selection kept.
const fn kept(
    keys: &'static str,
    line: &'static str,
    says: &'static str,
) -> Ranged {
    Ranged {
        list: LIST,
        keys,
        file: LIST,
        line: Some(line),
        rows: B_AND_C,
        says: Some(says),
        cursor: None,
    }
}

const RANGED: &[Ranged] = &[
    // The cursor goes to the first selected task, and stays without a range.
    Ranged {
        cursor: Some(1),
        ..ran("jvj:append z<CR>", "A\nB z\nC z\nD\nE\n")
    },
    ran("jvj:pri A<CR>", "A\n(A) B\n(A) C\nD\nE\n"),
    ran("jvj: prepe z<CR>", "A\nz B\nz C\nD\nE\n"),
    ran("jvj:down<CR>", "A\nD\nB\nC\nE\n"),
    ran("jvj:reorder --after 5<CR>", "A\nD\nE\nB\nC\n"),
    ran("jvj:del<CR>", "A\n\n\nD\nE\n"),
    ran("jvj:show<CR>", LIST),
    // The range deleted: the line runs as usual, and ends VISUAL.
    ran("jvj:<C-u>append 3 z<CR>", "A\nB\nC z\nD\nE\n"),
    ran("jvj:<C-u>sort<CR>", LIST),
    ran("jvj:<C-u>undo<CR>", LIST),
    Ranged {
        cursor: Some(2),
        ..ran("jvj:<C-u>help<CR>", LIST)
    },
    ran("jvj:<C-u>4<CR>x", "A\nB\nC\nx 2026-09-29 D\nE\n"),
    // Leaving, and coming back with `gv`; an empty range runs nothing.
    ran("jvj:<Esc>", LIST),
    Ranged {
        rows: B_AND_C,
        ..ran("jvj:<Esc>gv", LIST)
    },
    ran("jvj:<C-c>", LIST),
    ran("jvj:<CR>", LIST),
    // A recalled range takes the last selection.
    ran("jvj:<Esc>:'<lt>,'>append z<CR>", "A\nB z\nC z\nD\nE\n"),
    // The done ones move and the rest is counted.
    Ranged {
        list: "A\nx B\nC\nx D\n",
        says: Some(
            "archived 2 tasks to done.txt; 1 task not done; hides at the next \
                 key or in 2 seconds",
        ),
        ..ran("jvjj:arch<CR>", "A\n\nC\n\n")
    },
    // The selection stays lit, the line open, when the line is refused.
    kept("jvj:sort<CR>", "'<,'>sort", "sort takes no selected tasks"),
    kept("jvj:undo<CR>", "'<,'>undo", "undo takes no selected tasks"),
    kept("jvj:help<CR>", "'<,'>help", "help takes no selected tasks"),
    kept("jvj:add x<CR>", "'<,'>add x", "add takes no selected tasks"),
    kept(
        "jvj:report<CR>",
        "'<,'>report",
        "report takes no selected tasks",
    ),
    kept("jvj:5<CR>", "'<,'>5", "unknown command \"5\""),
    kept("jvj:nope<CR>", "'<,'>nope", "unknown command \"nope\""),
    // Typed tasks beside the range: refused, nothing written.
    kept("jvj:pri 5 A<CR>", "'<,'>pri 5 A", ONLY),
    kept("jvj:do 5<CR>", "'<,'>do 5", ONLY),
    kept("jvj:show 5<CR>", "'<,'>show 5", ONLY),
    kept("jvj:archive 5<CR>", "'<,'>archive 5", ONLY),
    kept("jvj:reorder 3 5<CR>", "'<,'>reorder 3 5", ONLY),
    kept("jvj:dep 3 on 5<CR>", "'<,'>dep 3 on 5", ONLY),
    // A task between the ends gone, or hidden: the line stays, with gv's
    // reason; undone, the range is the selection again.
    Ranged {
        file: "A\nB\n\nD\nE\n",
        rows: None,
        ..kept(
            "jvjj<Esc>kdd:'<lt>,'>append z<CR>",
            "'<,'>append z",
            LIST_CHANGED,
        )
    },
    ran(
        "jvjj<Esc>kddu:'<lt>,'>append z<CR>",
        "A\nB z\nC z\nD z\nE\n",
    ),
    Ranged {
        list: "A\nB k\nC\nD k\nE\n",
        file: "A\nB k\nC\nD k\nE\n",
        rows: None,
        ..kept(
            "jvjj<Esc>/k<CR>:'<lt>,'>append z<CR>",
            "'<,'>append z",
            Notice::VisualNotShown.words(),
        )
    },
    // No selection was ever made: the line stays, with gv's reason.
    Ranged {
        rows: None,
        ..kept(
            ":'<lt>,'>append z<CR>",
            "'<,'>append z",
            Notice::NoLastVisual.words(),
        )
    },
];

#[test]
fn a_range_runs_the_command_on_the_selected_tasks() {
    for &Ranged {
        list,
        keys: strokes,
        file,
        line,
        rows,
        says,
        cursor,
    } in RANGED
    {
        let dir = workdir(list);
        let mut model = model_of(dir.path());
        keys(&mut model, strokes);
        let name = strokes;
        assert_eq!(todo_of(dir.path()), file, "{name}");
        assert_eq!(typed(&model).as_deref(), line, "{name}");
        assert_eq!(model.selected_rows(), rows, "{name}");
        // A row or a message the table leaves out is not checked; a line
        // kept with a message says it in the alert tone.
        let (said, at) = (model.message.text(), model.cursor);
        let tone = model.message.tone;
        let alert = line.and(says).map(|_| messages::Tone::Alert);
        assert_eq!(alert.unwrap_or(tone), tone, "{name}: tone");
        assert_eq!(says.or(said), said, "{name}");
        assert_eq!(cursor.unwrap_or(at), at, "{name}: cursor");
        // A line kept open takes `u` as text.
        if file != list && line.is_none() {
            press(&mut model, "u");
            assert_eq!(todo_of(dir.path()), list, "{name}: one undo step");
        }
    }
}

/// The range of an open command line is the very lines it was typed over:
/// the live selection or the one `'<,'>` names, any of its lines.
#[test]
fn a_range_after_an_outside_edit_says_the_list_changed() {
    let rows = [
        ("jvj:", "", "A\nC\nD\nE\n"),
        ("jvjj:", "", "A\nB\nC more\nD\nE\n"),
        ("jvjj:", "", "A\nB\nC\nD more\nE\n"),
        // An older range does not stand for a live selection.
        ("vj<Esc>jjvj:", "", "A\nB\nC\nD\nE more\n"),
        ("jvjj<Esc>:", "'<,'>", "A\nB more\nC\nD\nE\n"),
        ("jvjj<Esc>:", "'<,'>", "A\nB\nC more\nD\nE\n"),
        ("jvjj<Esc>:", "'<,'>", "A\nB\nC\nD more\nE\n"),
        // A line put between the last selection's tasks before `:`, or
        // one of them taken.
        ("jvj<Esc>", ":'<,'>", "A\nB\nX\nC\nD\nE\n"),
        ("jvjj<Esc>", ":'<,'>", "A\nB\nD\nE\n"),
    ];
    for (open, range, text) in rows {
        let dir = workdir(LIST);
        let mut model = model_of(dir.path());
        keys(&mut model, open);
        fs::write(dir.path().join("todo.txt"), text)
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut model);
        press(&mut model, &format!("{range}append z"));
        keys(&mut model, "<CR>");
        assert_eq!(todo_of(dir.path()), text, "{open} {text:?}");
        assert_eq!(model.message.text(), Some(LIST_CHANGED), "{text:?}");
        assert_eq!(model.message.tone, messages::Tone::Alert, "{text:?}");
        let kept = range == ":'<,'>";
        assert_eq!(model.line.is_some(), kept, "{text:?}: the line kept");
        assert_eq!(model.visual, None);
    }
}

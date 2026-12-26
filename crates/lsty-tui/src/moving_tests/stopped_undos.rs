//! Undos that stopped and were given up or finished, and what is the last
//! yank then.

use super::{
    DONE_LIST,
    Do::{Copied, Hold, Keys, Read, Write, WriteDone},
    Held, StoppedCut, TEXT,
};

const ON_LOOP: &str = "Alpha id:a dep:b\nBeta id:b dep:a\nC\n";
const LOOP_YANKED: &str = "can't undo: 1 → 2 → 1 would be a dependency \
    cycle; yanked 1 task";
const UNDO_HELD: &str = "todo.txt was written, done.txt was not; held \
    — the next write finishes it";

pub(super) const ROWS: &[StoppedCut] = &[
    // An undo that stopped, given up: the archived line only its step holds
    // is yanked when a redo of it is refused, and when a new write ends it.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("<Esc>ggyy", "yanked 1 task", (0, 1)),
            Keys(
                "<C-r>",
                "can't redo: the list changed — look again; yanked 1 task; \
                 did not finish the write that stopped: done.txt changed since",
                (0, 0),
            ),
            Keys("p", "pasted 1 task", (1, 0)),
        ],
        [
            "Old\n(B) 2026-09-29 id:t001\nAlpha id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "<Esc>ggyyt",
                "did not finish the write that stopped: done.txt changed \
                 since; 1 started; yanked 1 task",
                (1, 0),
            ),
        ],
        [
            "Old started:2026-09-29T0900Z\nAlpha id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // A delete that ends it is the last yank, with that line after it; one
    // of its tasks that undo gave back, and its dependent stays in the list.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "<Esc>gg2dd",
                "did not finish the write that stopped: done.txt changed \
                 since; 1 deleted; 2 deleted; unblocked 1; yanked 3 tasks",
                (1, 0),
            ),
            Copied("Old\nAlpha id:a\nx 2026-09-01 pri:B"),
            Keys("p", "pasted 3 tasks (2 tasks moved); relinked 1", (2, 0)),
        ],
        [
            "\n\nBeta dep:a\nOld\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // One that stops too says why, then what it yanked.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            WriteDone("x 2026-09-01 pri:C\n"),
            Read,
            Keys(
                "<Esc>ggVGd",
                "todo.txt was written, done.txt was not; held; yanked 5 tasks \
                 — the next write finishes it; did not finish the write that \
                 stopped: done.txt changed since",
                (1, 0),
            ),
            Copied(
                "Old\nAlpha id:a\nBeta dep:a\nx 2026-09-01 pri:C\nx \
                 2026-09-01 pri:B",
            ),
            Hold(None),
            Keys(
                "p",
                "finished the write that stopped: done.txt; pasted 5 tasks \
                 (3 tasks moved)",
                (2, 0),
            ),
        ],
        [
            "\n\n\nOld\nAlpha id:a\nBeta dep:a\n(C) 2026-09-29 id:t001\n\
             (B) 2026-09-29 id:t002\n",
            "\n",
        ],
    ),
    // What the write that ends it changed itself was in the files: only the
    // archived line is yanked, and `p` doubles no task.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("<Esc>ggyy", "yanked 1 task", (0, 1)),
            Keys(
                "jt",
                "did not finish the write that stopped: done.txt changed \
                 since; 2 started; yanked 1 task",
                (1, 0),
            ),
            Copied("x 2026-09-01 pri:B"),
            Keys("p", "pasted 1 task", (2, 0)),
        ],
        [
            "Old\nAlpha started:2026-09-29T0900Z id:a\n(B) 2026-09-29 \
             id:t001\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("<Esc>ggyy", "yanked 1 task", (0, 1)),
            Keys(
                ":del 2<CR>",
                "did not finish the write that stopped: done.txt changed \
                 since; 2 deleted; unblocked 2; yanked 1 task",
                (1, 0),
            ),
            Copied("x 2026-09-01 pri:B"),
            Keys("p", "pasted 1 task", (2, 0)),
        ],
        [
            "Old\n(B) 2026-09-29 id:t001\n\nBeta\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // Below the undo of another step too.
    (
        TEXT,
        &[
            Keys("t", "1 started", (1, 0)),
            Keys("jVjjd", "3 tasks changed", (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "u",
                "did not finish the write that stopped: done.txt changed \
                 since; undid: 1 started",
                (0, 2),
            ),
            Keys("ggyy", "yanked 1 task", (0, 2)),
            Keys("t", "1 started; yanked 1 task", (1, 0)),
            Keys("p", "pasted 1 task", (2, 0)),
        ],
        [
            "Old started:2026-09-29T0900Z\n(B) 2026-09-29 id:t001\nAlpha \
             id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // The undo after it is refused for a loop: what the stopped one was to
    // write is in the files once it is finished, else in the yank, once.
    (
        ON_LOOP,
        &[
            Keys(":replace 1 New<CR>", "1 New id:a", (1, 0)),
            Keys("jjVjd", "2 tasks changed", (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (1, 1)),
            Hold(None),
            Keys("u", LOOP_YANKED, (0, 1)),
            Keys("p", "pasted 1 task", (1, 0)),
        ],
        [
            "New id:a\nBeta id:b dep:a\nC\n2026-09-29 Alpha dep:b id:t001\n",
            DONE_LIST,
        ],
    ),
    (
        ON_LOOP,
        &[
            Keys(":replace 1 New<CR>", "1 New id:a", (1, 0)),
            Keys("jjVjd", "2 tasks changed", (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "u",
                "can't undo: 1 → 2 → 1 would be a dependency cycle; yanked 1 \
                 task; did not finish the write that stopped: done.txt \
                 changed since",
                (0, 1),
            ),
            Keys("ggt", "1 started; yanked 2 tasks", (1, 0)),
            Keys("p", "pasted 2 tasks", (2, 0)),
        ],
        [
            "New started:2026-09-29T0900Z id:a\n2026-09-29 Alpha dep:b \
             id:t001\n(B) 2026-09-29 id:t002\nBeta id:b dep:a\nC\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // A task whose line neither file holds, as it was or as it was to be,
    // is yanked once, though an older step deleted one just like it.
    (
        "Old\nx 2026-09-01 Gone\nx 2026-09-01 Gone\n",
        &[
            Keys(":del 3<CR>", "3 deleted", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys(
                ":archive<CR>",
                "done.txt was written, todo.txt was not; held — the next \
                 write finishes it",
                (2, 0),
            ),
            Hold(None),
            Write("Old\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; yanked 1 task; \
                 did not finish the write that stopped: done.txt, todo.txt \
                 changed since",
                (1, 0),
            ),
        ],
        ["Old\n", "x 2026-09-01 Other\n"],
    ),
];

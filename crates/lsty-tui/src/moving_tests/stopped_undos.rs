//! Undos that stopped and were given up or finished, and what is the last
//! yank then.

use super::{
    DONE_LIST,
    Do::{Hold, Keys, Write, WriteDone},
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
    // is yanked once.
    (
        "Old\nx 2026-09-01 Gone\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys(
                ":archive<CR>",
                "done.txt was written, todo.txt was not; held — the next \
                 write finishes it",
                (1, 0),
            ),
            Hold(None),
            Write("Old\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; yanked 1 task; \
                 did not finish the write that stopped: done.txt, todo.txt \
                 changed since",
                (0, 0),
            ),
        ],
        ["Old\n", "x 2026-09-01 Other\n"],
    ),
];

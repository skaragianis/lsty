//! Writes that stopped and were given up or finished, and what is the last
//! yank then, with its links.

use super::{
    DONE_LIST,
    Do::{Copied, Hold, Keys, Read, Write, WriteDone},
    Edited, Held, LINKS, LOST, StoppedCut, Stops, TEXT, TODO_HELD,
};

const ON_LOOP: &str = "Alpha id:a dep:b\nBeta id:b dep:a\nC\n";
const LOOP_LOST: &str = "can't undo: 1 → 2 → 1 would be a dependency \
    cycle; p pastes the lost text, if any";
const UNDO_HELD: &str = "todo.txt was written, done.txt was not; held \
    — the next write finishes it";

pub(super) const ROWS: &[StoppedCut] = &[
    // An undo that stopped, given up: `p` pastes the archived line only its
    // step holds when a redo of it is refused, and when a new write ends it.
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
                "can't redo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 done.txt changed since",
                (0, 0),
            ),
            Copied("Old"),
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
                 since; 1 started; p pastes the lost text, if any",
                (1, 0),
            ),
            Keys("p", "pasted 1 task", (2, 0)),
        ],
        [
            "Old started:2026-09-29T0900Z\n(B) 2026-09-29 id:t001\nAlpha \
             id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // A `p` that ends it pastes the yank as it was; the next has the line.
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
                "p",
                "did not finish the write that stopped: done.txt changed \
                 since; pasted 1 task; p pastes the lost text, if any",
                (1, 0),
            ),
            Copied("Old"),
            Keys("p", "pasted 1 task", (2, 0)),
            Copied("x 2026-09-01 pri:B"),
        ],
        [
            "Old\n2026-09-29 Old id:t001\n(B) 2026-09-29 id:t002\nAlpha \
             id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // A line that stood in the done file when its step was refused is not
    // lost, whatever takes it out of there later.
    (
        "Old\nx 2026-09-01 D\n",
        &[
            Keys(":append 2 q<CR>", "2 x 2026-09-01 D q", (1, 0)),
            Keys("ggyy", "yanked 1 task", (1, 0)),
            Write("New\n"),
            WriteDone("x 2026-09-01 D\n"),
            Keys("u", LOST, (0, 0)),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("p", "moved 1 task", (1, 0)),
            Copied("Old"),
        ],
        ["New\nOld\n", "x 2026-09-01 Other\n"],
    ),
    // Not one that an outside edit put back: then it pastes the last yank.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\nx 2026-09-01 pri:B\n"),
            Keys("<Esc>ggyy", "yanked 1 task", (0, 1)),
            Keys(
                "t",
                "did not finish the write that stopped: done.txt changed \
                 since; 1 started; p pastes the lost text, if any",
                (1, 0),
            ),
            Keys("p", "moved 1 task", (2, 0)),
            Copied("Old"),
        ],
        [
            "Old started:2026-09-29T0900Z\nOld\nAlpha id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\nx 2026-09-01 pri:B\n",
        ],
    ),
    // A delete that ends it is the last yank, and `p` pastes that line after
    // it; one of its tasks that undo gave back, and its dependent stays in
    // the list.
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
                 since; 1 deleted; 2 deleted; unblocked 1; p pastes the \
                 lost text, if any",
                (1, 0),
            ),
            Copied("Old\nAlpha id:a"),
            Keys("p", "pasted 3 tasks (2 tasks moved); relinked 1", (2, 0)),
            Copied("Old\nAlpha id:a\nx 2026-09-01 pri:B"),
        ],
        [
            "\n\nBeta dep:a\nOld\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // One that stops too says why first.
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
                "todo.txt was written, done.txt was not; held — the next \
                 write finishes it; p pastes the lost text, if any; did not \
                 finish the write that stopped: done.txt changed since",
                (1, 0),
            ),
            Copied("Old\nAlpha id:a\nBeta dep:a\nx 2026-09-01 pri:C"),
            Hold(None),
            Keys(
                "p",
                "finished the write that stopped: done.txt; pasted 5 tasks \
                 (3 tasks moved)",
                (2, 0),
            ),
            Copied(
                "Old\nAlpha id:a\nBeta dep:a\nx 2026-09-01 pri:C\nx \
                 2026-09-01 pri:B",
            ),
        ],
        [
            "\n\n\nOld\nAlpha id:a\nBeta dep:a\n(C) 2026-09-29 id:t001\n\
             (B) 2026-09-29 id:t002\n",
            "\n",
        ],
    ),
    // What the write that ends it changed itself was in the files: only the
    // archived line is lost, and `p` doubles no task.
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
                 since; 2 started; p pastes the lost text, if any",
                (1, 0),
            ),
            Keys("p", "pasted 1 task", (2, 0)),
            Copied("x 2026-09-01 pri:B"),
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
                 since; 2 deleted; unblocked 2; p pastes the lost text, if \
                 any",
                (1, 0),
            ),
            Keys("p", "pasted 1 task", (2, 0)),
            Copied("x 2026-09-01 pri:B"),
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
            Keys("t", "1 started; p pastes the lost text, if any", (1, 0)),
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
            Keys("u", LOOP_LOST, (0, 1)),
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
                "can't undo: 1 → 2 → 1 would be a dependency cycle; p pastes \
                 the lost text, if any; did not finish the write that \
                 stopped: done.txt changed since",
                (0, 1),
            ),
            Keys("ggt", "1 started; p pastes the lost text, if any", (1, 0)),
            Keys("p", "pasted 2 tasks", (2, 0)),
        ],
        [
            "New started:2026-09-29T0900Z id:a\n2026-09-29 Alpha dep:b \
             id:t001\n(B) 2026-09-29 id:t002\nBeta id:b dep:a\nC\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // One that is refused itself once it is finished: all it took is lost.
    (
        ON_LOOP,
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jVjjd", UNDO_HELD, (1, 0)),
            Hold(None),
            Keys("<Esc>ggyy", "yanked 1 task", (1, 0)),
            Keys(
                "u",
                "can't undo: 1 → line 2 → 1 would be a dependency cycle; p \
                 pastes the lost text, if any",
                (0, 0),
            ),
            Copied("Alpha id:a"),
            Keys("p", "pasted 3 tasks (2 tasks moved)", (1, 0)),
            Copied("Beta id:b dep:a\nC\nx 2026-09-01 pri:B"),
        ],
        [
            "Alpha id:a\nBeta id:b dep:a\nC\n(B) 2026-09-29 id:t001\n\n\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    // Of one text, the line yanked from the done file goes in as a copy, and
    // the one of the todo file that the refused undo adds is moved.
    (
        "A id:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nC dep:a\n",
        &[
            Keys("ggVjjd", "3 tasks changed; unblocked 1", (1, 0)),
            Keys("<Esc>Gkyy", "yanked 1 task", (1, 0)),
            Write("C z\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("u", LOST, (0, 0)),
            Keys("ggp", "pasted 3 tasks (2 tasks moved)", (1, 0)),
        ],
        [
            "C z\n(B) 2026-09-29 id:t001\nA id:a\nx 2026-09-01 pri:B\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // The task a refused undo gives back at the stop is in the files: only
    // the archived line is lost, however its line then changes.
    (
        TEXT,
        &[
            Keys("jt", "2 started", (1, 0)),
            Keys("ggjVjjd", "3 tasks changed", (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "u",
                "did not finish the write that stopped: done.txt changed \
                 since; undid: 2 started",
                (0, 2),
            ),
            Keys("ggyy", "yanked 1 task", (0, 2)),
            Keys("t", "1 started; p pastes the lost text, if any", (1, 0)),
            Keys("p", "pasted 1 task", (2, 0)),
            Copied("x 2026-09-01 pri:B"),
        ],
        [
            "Old started:2026-09-29T0900Z\n(B) 2026-09-29 id:t001\nAlpha \
             id:a\nBeta dep:a\n",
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
            Write("Old\n(A) Alpha id:a\nBeta dep:a\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("ggyy", "yanked 1 task", (0, 1)),
            Keys(
                "t",
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since; 1 started; p pastes the lost text, if any",
                (1, 0),
            ),
            Keys("p", "pasted 1 task", (2, 0)),
            Copied("x 2026-09-01 pri:B"),
        ],
        [
            "Old started:2026-09-29T0900Z\n(B) 2026-09-29 id:t001\n(A) Alpha \
             id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // Of two archived tasks with the same words, the one the stop lost.
    (
        "Old\nx 2026-09-01 pri:C\n",
        &[
            Keys("jVjd", "2 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("ggyy", "yanked 1 task", (0, 1)),
            Keys(
                "t",
                "did not finish the write that stopped: done.txt changed \
                 since; 1 started; p pastes the lost text, if any",
                (1, 0),
            ),
            Keys("p", "pasted 1 task", (2, 0)),
            Copied("x 2026-09-01 pri:B"),
        ],
        [
            "Old started:2026-09-29T0900Z\n(B) 2026-09-29 id:t001\nx \
             2026-09-01 pri:C\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // The undo of a reopen that stopped before the todo file lost nothing.
    (
        "Old\n",
        &[
            Keys("jjx", "3 reopened as 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("u", TODO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "ggjt",
                "did not finish the write that stopped: done.txt changed \
                 since; 2 started",
                (1, 0),
            ),
        ],
        [
            "Old\nArchived started:2026-09-29T0900Z\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // A line that stood in the file the stop left as it was, and that
    // another program then took, is not lost by the stop.
    (
        "Old dep:a\nAlpha id:a\nBeta\n",
        &[
            Hold(Some(&Held("done.txt"))),
            Keys("jVjjd", UNDO_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("<Esc>ggyy", "yanked 1 task", (1, 0)),
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 done.txt changed since",
                (0, 0),
            ),
            Keys("p", "moved 2 tasks", (1, 0)),
            Copied("Alpha id:a\nBeta"),
        ],
        ["Old\nAlpha id:a\nBeta\n\n\n", "x 2026-09-01 Other\n"],
    ),
    // Nor is one that is in neither file now, as it was or as it was to be.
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
                "can't undo: the list changed — look again; did not finish \
                 the write that stopped: done.txt, todo.txt changed since",
                (1, 0),
            ),
        ],
        ["Old\n", "x 2026-09-01 Other\n"],
    ),
];

/// Writes that stopped before the todo file while the last yank holds a cut
/// with its links.
pub(super) const LINKED: &[Stops] = &[
    // A cut kept with its links, and a dependent whose archive stops before
    // the todo file: only a write that finishes it takes the dependent.
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("ggjx", TODO_HELD, (2, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "p",
                "did not finish the write that stopped: done.txt changed \
                 since; moved 1 task; relinked 2",
                (3, 0),
            ),
        ],
        ["Old\nBeta dep:a\nAlpha id:a\n\n", "x 2026-09-01 Other\n"],
    ),
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("ggjx", TODO_HELD, (2, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; did not finish \
                 the write that stopped: done.txt changed since",
                (1, 0),
            ),
            Write("New\nOld\nBeta\n\n"),
            Keys("p", "moved 1 task; relinked 3", (2, 0)),
        ],
        [
            "New\nOld\nBeta dep:a\nAlpha id:a\n\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("ggjx", TODO_HELD, (2, 0)),
            Hold(None),
            Keys(
                "p",
                "finished the write that stopped: todo.txt; moved 1 task; a \
                 dependent of a is gone",
                (3, 0),
            ),
            Keys("u", "undid: moved 1 task", (2, 1)),
            Keys("u", "undid: 2 done: Beta", (1, 2)),
            Keys("p", "moved 1 task; relinked 2", (2, 0)),
        ],
        ["Old\nBeta dep:a\nAlpha id:a\n\n", ""],
    ),
    // The todo file edited before the list read what the write left of it.
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Edited)),
            Keys(
                "ggjx",
                "done.txt was written, todo.txt was not; unsynced — the next \
                 write finishes it",
                (2, 0),
            ),
            Hold(None),
            Keys(
                "p",
                "did not finish the write that stopped: todo.txt changed \
                 since; moved 1 task; relinked 4",
                (3, 0),
            ),
        ],
        [
            "New\nOld\nBeta dep:a\n\nAlpha id:a\n",
            "x 2026-09-29 Beta\n",
        ],
    ),
    // One that takes the line above the dependent, and one that gives the
    // dependent its link, finished by an undo that is refused for a loop.
    (
        "Old\nx 2026-09-01 D\nBeta dep:a\nAlpha id:a\n",
        &[
            Keys("jjjdd", "4 deleted; unblocked 3", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys(":archive<CR>", TODO_HELD, (2, 0)),
            Hold(None),
            Keys(
                "<Esc>ggt",
                "finished the write that stopped: todo.txt; 1 started",
                (3, 0),
            ),
            Keys("p", "moved 1 task; relinked 3", (4, 0)),
        ],
        [
            "Old started:2026-09-29T0900Z\nAlpha id:a\nBeta dep:a\n",
            "x 2026-09-01 D\n",
        ],
    ),
    (
        "Old\nBeta id:b dep:a dep:c\nGamma id:c dep:b\nTwin id:c\nAlpha id:a\n",
        &[
            WriteDone("Delta dep:c\n"),
            Read,
            Keys("Gdd", "5 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys(":id 3 a<CR>", TODO_HELD, (2, 0)),
            Hold(None),
            Keys(
                "<Esc>ggu",
                "can't undo: 3 → 2 → 3 would be a dependency cycle",
                (1, 0),
            ),
            Keys(":undep 2 on 3<CR>", "2 no longer waits for 3", (2, 0)),
            Keys("ggp", "pasted 1 task", (3, 0)),
        ],
        [
            "Old\n2026-09-29 Alpha id:t001\nBeta id:b\nGamma id:a dep:b\n\
             Twin id:c\n\n",
            "Delta dep:a\n",
        ],
    ),
    // Given up, it gave none.
    (
        "Old\nBeta dep:a dep:c\nGamma id:c\nTwin id:c\nAlpha id:a\n",
        &[
            WriteDone("Delta dep:c\n"),
            Read,
            Keys("Gdd", "5 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys(":id 3 a<CR>", TODO_HELD, (2, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "<Esc>ggp",
                "did not finish the write that stopped: done.txt changed \
                 since; moved 1 task; relinked 3",
                (3, 0),
            ),
            Keys("u", "undid: moved 1 task; relinked 2", (2, 1)),
            Keys("u", "can't undo: the list changed — look again", (1, 1)),
            Copied("Alpha id:a"),
        ],
        [
            "Old\nBeta dep:c\nGamma id:c\nTwin id:c\n\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // The files as a write that stopped would have left them, by chance: an
    // older one, one the list was edited after, and one a later write ended.
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("ggx", TODO_HELD, (2, 0)),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "jx",
                "done.txt was written, todo.txt was not; held — the next \
                 write finishes it; did not finish the write that stopped: \
                 done.txt changed since",
                (3, 0),
            ),
            Hold(None),
            Write("\nBeta\n\n"),
            WriteDone("x 2026-09-29 Old\n"),
            Read,
            Keys(
                "p",
                "did not finish the write that stopped: done.txt, todo.txt \
                 changed since; moved 1 task; relinked 1",
                (4, 0),
            ),
        ],
        ["\nBeta dep:a\nAlpha id:a\n\n", "x 2026-09-29 Old\n"],
    ),
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("ggx", TODO_HELD, (2, 0)),
            Hold(None),
            Write("New\nOld\nBeta\n\n"),
            Read,
            Write("\nBeta\n\n"),
            Read,
            Keys(
                "p",
                "did not finish the write that stopped: todo.txt changed \
                 since; moved 1 task; relinked 1",
                (3, 0),
            ),
        ],
        ["\nBeta dep:a\nAlpha id:a\n\n", "x 2026-09-29 Old\n"],
    ),
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("ggjx", TODO_HELD, (2, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "ggt",
                "did not finish the write that stopped: done.txt changed \
                 since; 1 started",
                (3, 0),
            ),
            Keys("u", "undid: 1 started", (2, 1)),
            Write("Old\n\n\n"),
            WriteDone("x 2026-09-29 Beta\n"),
            Read,
            Keys(
                "p",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
                (3, 0),
            ),
        ],
        ["Old\nAlpha id:a\n\n\n", "x 2026-09-29 Beta\n"],
    ),
    // The next occurrence that the stopped write made, or its undo took out,
    // is no text the stop lost: the last yank stays.
    (
        "Old\nWater rec:1w due:2026-09-29\nC\n",
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("jx", TODO_HELD, (1, 0)),
            Hold(None),
            Write("Old\nWater rec:1w due:2026-09-29\nC\nNew\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; did not finish \
                 the write that stopped: todo.txt changed since",
                (0, 0),
            ),
            Copied("Old"),
            Keys("ggp", "pasted 1 task", (1, 0)),
        ],
        [
            "Old\n2026-09-29 Old id:t002\nWater rec:1w due:2026-09-29\nC\n\
             New\n",
            "x 2026-09-29 Water rec:1w due:2026-09-29\n",
        ],
    ),
    (
        "Old\nWater rec:1w due:2026-09-29\nC\n",
        &[
            Keys(
                "jx",
                "2 done: Water; archived to done.txt; 3 next: Water (due \
                 2026-10-06); hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("ggyy", "yanked 1 task", (0, 1)),
            Keys(
                "jjt",
                "did not finish the write that stopped: done.txt changed \
                 since; 3 started",
                (1, 0),
            ),
            Copied("Old"),
        ],
        [
            "Old\nWater rec:1w due:2026-09-29\nC started:2026-09-29T0900Z\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // The redo of an archive stops before the todo file, as the archive does:
    // each task is in a file.
    (
        "Old\nWater rec:1w due:2026-09-29\nC\n",
        &[
            Keys("yy", "yanked 1 task", (0, 0)),
            Keys(
                ":do 2 3<CR>",
                "2 done: Water; archived to done.txt; 4 next: Water (due \
                 2026-10-06); 3 done: C; archived to done.txt; hides at the \
                 next key or in 2 seconds",
                (1, 0),
            ),
            Keys("u", "undid: 2 done: Water; 3 done: C", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            Write("Old\nNew\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; did not finish \
                 the write that stopped: todo.txt changed since",
                (0, 0),
            ),
            Copied("Old"),
        ],
        [
            "Old\nNew\n",
            "x 2026-09-29 Water rec:1w due:2026-09-29\nx 2026-09-29 C\n",
        ],
    ),
    // The undo of a reopen, finished by the next write: the dependent, a twin
    // of the line it takes out, is followed by its number.
    (
        LINKS,
        &[
            WriteDone("x 2026-09-01 Beta\n"),
            Read,
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Keys(":reopen done:1<CR>", "done:1 reopened as 3", (2, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("u", TODO_HELD, (1, 1)),
            Hold(None),
            Keys(
                "ggt",
                "finished the write that stopped: todo.txt; 1 started",
                (2, 0),
            ),
            Keys("p", "moved 1 task; relinked 3", (3, 0)),
        ],
        [
            "Old started:2026-09-29T0900Z\nAlpha id:a\nBeta dep:a\n\n",
            "x 2026-09-01 Beta\n",
        ],
    ),
];

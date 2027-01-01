//! Writes that stopped and were given up or finished, and what is the last
//! yank then, with its links.

use super::{
    BackAgain, CANNOT, DONE, DONE_HELD, DONE_LIST,
    Do::{
        Copied, Copies, EndIfRead, Hold, Keys, Lock, Opened, Read, Rows,
        Write, WriteDone,
    },
    Edited, Held, LINKS, LOST, REDONE, ShutTodo, StoppedCut, Stops, TEXT,
    TODO_HELD, Taken, Unread,
};

const ON_LOOP: &str = "Alpha id:a dep:b\nBeta id:b dep:a\nC\n";
const LOOP_LOST: &str = "can't undo: 1 → 2 → 1 would be a dependency \
    cycle; p pastes the lost text, if any";
pub(super) const UNDO_HELD: &str = "todo.txt was written, done.txt was not; held \
    — the next write finishes it";
const UNDO_HELD_TOO: &str = "todo.txt was written, done.txt was not; held \
    — the next write finishes it; did not finish the write that stopped: \
    done.txt changed since";
const REDO_HELD_TOO: &str = "done.txt was written, todo.txt was not; held \
    — the next write finishes it; did not finish the write that stopped: \
    todo.txt changed since";
const TWO_DONE: &str = "x 2026-09-29 A\nx 2026-09-29 B\nx 2026-09-01 Z\n";
const THREE_DONE: &str = "x 2026-09-29 A\nx 2026-09-29 B\nx 2026-09-29 C\n\
    x 2026-09-01 Z\n";
const THREE_MORE: &str = "x 2026-09-29 A\nx 2026-09-29 B\nx 2026-09-29 C\n\
    x 2026-09-01 Z\nx 2026-09-01 More\n";
const B_GIVEN_UP: &str = "did not finish the write that stopped: todo.txt \
    changed since; undid: 1 done: B";
const B_REDONE: &str = "redid: 2 done: B; archived to done.txt; hides at the \
    next key or in 2 seconds";
const A_NOT_B: &str = "did not finish the write that stopped: done.txt \
    changed since; undid: 1 done: A";
const C_DONE: &str = "3 done: C; archived to done.txt; hides at the next key \
    or in 2 seconds";
const ARCHIVED: &str = "archived 1 task to done.txt";
const TODO_GIVEN_UP: &str = "did not finish the write that stopped: todo.txt \
    changed since; undid: 1 done: A";
const DONE_GIVEN_UP: &str = "did not finish the write that stopped: done.txt \
    changed since; redid: 1 done: A; archived to done.txt; hides at the next \
    key or in 2 seconds";
const B_STARTED: &str = "did not finish the write that stopped: todo.txt \
    changed since; 2 started";
const B_DONE: &str = "2 done: B; archived to done.txt; hides at the next \
    key or in 2 seconds";
const BETA_DONE: &str = "2 done: Beta; archived to done.txt; hides at the \
    next key or in 2 seconds";
const BETA_BACK: &str = "did not finish the write that stopped: todo.txt \
    changed since; undid: 2 done: Beta";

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
                (2, 0),
            ),
            Keys("p", "pasted 1 task", (3, 0)),
        ],
        [
            "Old started:2026-09-29T0900Z\n(B) 2026-09-29 id:t001\nAlpha \
             id:a\nBeta dep:a\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // also where one that reads the same stood beside it all along
    (
        TEXT,
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 pri:B\n"),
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
            "x 2026-09-01 pri:B\n",
        ],
    ),
    // Of lines cut that read alike, as one of the done file does, a paste
    // after a later cut that stopped moves as many as the todo file misses.
    (
        "A id:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\n\
         x 2026-09-01 pri:B\nD dep:a\nE dep:b\nB id:b\n",
        &[
            Keys("Vjjjd", "4 tasks changed; unblocked 1", (1, 0)),
            Write("D q\nE dep:b\nB id:b\nx 2026-09-01 pri:B\n"),
            Read,
            Keys("<Esc>u", LOST, (0, 0)),
            Write(
                "x 2026-09-01 pri:B\nD q\nE dep:b\nB id:b\n\
                 x 2026-09-01 pri:B\n",
            ),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys("GkVkk:del<CR>", UNDO_HELD, (1, 0)),
            Hold(None),
            Write("x 2026-09-01 pri:B\nD q\nE now on\n"),
            Read,
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 todo.txt changed since",
                (0, 0),
            ),
            Write("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\nD q\nE now on\n"),
            Read,
            Copies("Other"),
            Keys(
                "Gp",
                "pasted 4 tasks (3 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of b changed since; \
                 dep:b not restored",
                (1, 0),
            ),
        ],
        [
            "x 2026-09-01 pri:B\nx 2026-09-01 pri:B\nD q\nE now on\n\
             A id:a\nx 2026-09-01 pri:B\n(B) 2026-09-29 id:t001\nB id:b\n",
            DONE_LIST,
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
                (2, 0),
            ),
            Copied("Old"),
            Keys("p", "pasted 1 task", (3, 0)),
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
    // The blank left of a last line without a newline is no line of the
    // file: the step is asked about without it, by `p` and by `u`.
    (
        "A\nB",
        &[
            Keys("Vjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("A\nB\nN\n"),
            Keys(
                "ggt",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 started; p pastes the lost text, if any",
                (2, 0),
            ),
            Keys("p", "pasted 3 tasks (1 task moved)", (3, 0)),
        ],
        [
            "A started:2026-09-29T0900Z\nA\n2026-09-29 B id:t001\n(B) \
             2026-09-29 id:t002\nB\nN\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    (
        "A\nB",
        &[
            Keys("Vjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("A\nB\nN\n"),
            Keys(
                "ggt",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 started; p pastes the lost text, if any",
                (2, 0),
            ),
            Keys("u", "undid: 1 started", (1, 1)),
            Write("\n\nN\n"),
            Keys("u", "undid: 3 tasks changed", (0, 2)),
        ],
        ["A\nB\n\nN\n", DONE_LIST],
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
                (2, 0),
            ),
            Keys("p", "moved 1 task", (3, 0)),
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
                (2, 0),
            ),
            Copied("Old\nAlpha id:a"),
            Keys("p", "pasted 3 tasks (2 tasks moved); relinked 1", (3, 0)),
            Copied("Old\nAlpha id:a\nx 2026-09-01 pri:B"),
        ],
        [
            "\n\nBeta dep:a\nOld\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // And without that line, once a second undo of the step has put it back:
    // the refused one between them did not take it for lost.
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
                (2, 0),
            ),
            Write("\n\nBeta q\n"),
            Read,
            Keys("u", LOST, (1, 0)),
            Keys("u", "undid: 3 tasks changed", (0, 1)),
            Keys(
                "p",
                "pasted 2 tasks (1 task moved); a dependent of a changed \
                 since; dep:a not restored",
                (1, 0),
            ),
        ],
        [
            "Alpha id:a\nOld\n2026-09-29 Alpha id:t001\nBeta dep:a\n\
             Beta q\n",
            "x 2026-09-01 pri:B\nx 2026-09-01 Other\n",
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
                (2, 0),
            ),
            Copied("Old\nAlpha id:a\nBeta dep:a\nx 2026-09-01 pri:C"),
            Hold(None),
            Keys(
                "p",
                "finished the write that stopped: done.txt; pasted 5 tasks \
                 (3 tasks moved)",
                (3, 0),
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
                (2, 0),
            ),
            Keys("p", "pasted 1 task", (3, 0)),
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
                (2, 0),
            ),
            Keys("p", "pasted 1 task", (3, 0)),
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
            Keys("t", "1 started; p pastes the lost text, if any", (2, 0)),
            Keys("p", "pasted 1 task", (3, 0)),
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
            Keys("ggt", "1 started; p pastes the lost text, if any", (2, 0)),
            Keys("p", "pasted 2 tasks", (3, 0)),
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
            Keys(
                "p",
                "pasted 3 tasks (2 tasks moved); 1 → 2 → 1 would be a \
                 dependency cycle; dep:b not restored",
                (1, 0),
            ),
            Copied("Beta id:b dep:a\nC\nx 2026-09-01 pri:B"),
        ],
        [
            "Alpha id:a\nBeta id:b dep:a\nC\n(B) 2026-09-29 id:t001\n\n\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    // Of one text, the line of the todo file that the refused undo adds is
    // none of the yanked one of the done file: it is moved.
    (
        "A id:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nC dep:a\n",
        &[
            Keys("ggVjjd", "3 tasks changed; unblocked 1", (1, 0)),
            Keys("<Esc>Gkyy", "yanked 1 task", (1, 0)),
            Write("C z\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "ggp",
                "moved 3 tasks; a dependent of a changed since; dep:a not \
                 restored",
                (1, 0),
            ),
        ],
        [
            "C z\nA id:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // Nor is it counted with those of the todo file when one more is written
    // there: each is moved once.
    (
        "B dep:a\nA id:a\nx 2026-09-01 pri:B\n",
        &[
            Keys("jVjjd", "3 tasks changed; unblocked 1", (1, 0)),
            Write("B q\n\n\nx 2026-09-01 pri:B +p\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("<Esc>u", LOST, (0, 0)),
            Keys(":untag 2 +p<CR>", "2 untagged +p", (1, 0)),
            Keys(
                "Gp",
                "pasted 3 tasks (2 tasks moved); a dependent of a changed \
                 since; dep:a not restored",
                (2, 0),
            ),
            Keys("Gp", "pasted 3 tasks", (3, 0)),
        ],
        [
            "B q\n\n\nx 2026-09-01 pri:B\nA id:a\nx 2026-09-01 pri:B\n(B) \
             2026-09-29 id:t001\n2026-09-29 A id:t002\n(B) 2026-09-29 \
             id:t003\n(B) 2026-09-29 id:t004\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // An archived one that the yank has is pasted with the rest of it where
    // others that read the same stand, and once where none do.
    (
        "Alpha id:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nOld\nBeta \
         dep:a\n",
        &[
            WriteDone(
                "x 2026-09-01 pri:B\nx 2026-09-01 pri:B\nx 2026-09-01 \
                 pri:B\n",
            ),
            Read,
            Keys("ggVjjjjjjd", "7 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "<C-r>",
                "can't redo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 done.txt changed since",
                (0, 0),
            ),
            Keys("Gp", "pasted 7 tasks", (1, 0)),
        ],
        [
            "Alpha id:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nOld\nBeta \
             dep:a\n2026-09-29 Alpha id:t001\n(B) 2026-09-29 id:t002\n(B) \
             2026-09-29 id:t003\n2026-09-29 Old id:t004\n2026-09-29 Beta \
             dep:a id:t005\n(B) 2026-09-29 id:t006\n(B) 2026-09-29 \
             id:t007\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    (
        TEXT,
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "<C-r>",
                "can't redo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 done.txt changed since",
                (0, 0),
            ),
            Keys("Gp", "pasted 3 tasks", (1, 0)),
        ],
        [
            "Old\nAlpha id:a\nBeta dep:a\n2026-09-29 Alpha id:t001\n\
             2026-09-29 Beta dep:a id:t002\n(B) 2026-09-29 id:t003\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // One that another program took out is not pasted with the one cut.
    (
        "Old dep:z\nZed id:z\n",
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys("ggjVjd", "2 tasks changed; unblocked 1", (1, 0)),
            Write("Old q\n\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("<Esc>u", LOST, (0, 0)),
            Keys(
                "Gp",
                "pasted 2 tasks (1 task moved); a dependent of z changed \
                 since; dep:z not restored",
                (1, 0),
            ),
        ],
        [
            "Old q\n\nZed id:z\n(B) 2026-09-29 id:t001\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    // One is lost where the done file, which the cut did not write, has had
    // one that reads the same all along.
    (
        "x 2026-09-01 pri:B\nZed id:z\nOld dep:z\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 1,2<CR>", "1 deleted; 2 deleted; unblocked 1", (1, 0)),
            Write("Old q\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "moved 2 tasks; a dependent of z changed since; dep:z not \
                 restored",
                (1, 0),
            ),
        ],
        [
            "Old q\nx 2026-09-01 pri:B\nZed id:z\n",
            "x 2026-09-01 pri:B\n",
        ],
    ),
    // One is lost of each file, each by a cut of its own: the one is not the
    // other.
    (
        "x 2026-09-01 pri:B\nOld dep:z\nBeta dep:a\nZed id:z\nAlpha id:a\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 1,4<CR>", "1 deleted; 4 deleted; unblocked 1", (1, 0)),
            Keys("GVkd", "2 tasks changed; unblocked 2", (2, 0)),
            Write("Old q\nBeta q\n"),
            Keys("uu", LOST, (0, 0)),
            Keys(
                "Gp",
                "pasted 4 tasks (3 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of z changed since; \
                 dep:z not restored",
                (1, 0),
            ),
        ],
        [
            "Old q\nBeta q\nAlpha id:a\n(B) 2026-09-29 id:t001\n\
             x 2026-09-01 pri:B\nZed id:z\n",
            "\n",
        ],
    ),
    // One yanked stays lost with the one of the cut it was yanked before,
    // once a later cut is refused.
    (
        "x 2026-09-01 pri:B\nZed id:z\nOld dep:z\nAlpha id:a\nBeta dep:a\n",
        &[
            WriteDone(
                "x 2026-09-01 Other\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\n",
            ),
            Read,
            Keys("8Gyy", "yanked 1 task", (0, 0)),
            Keys(
                ":del 1,2,8<CR>",
                "1 deleted; 2 deleted; unblocked 1; 8 deleted",
                (1, 0),
            ),
            Write("\n\nOld q\nAlpha id:a\nBeta dep:a\n"),
            WriteDone("x 2026-09-01 Other\n\nx 2026-09-01 pri:B\n"),
            Keys("u", LOST, (0, 0)),
            Keys(":del 2<CR>", "2 deleted; unblocked 2", (1, 0)),
            Write("\n\nOld q\n\nBeta q\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "pasted 4 tasks (3 tasks moved); a dependent of z changed \
                 since; dep:z not restored; a dependent of a changed since; \
                 dep:a not restored",
                (1, 0),
            ),
        ],
        [
            "\n\nOld q\n\nBeta q\n(B) 2026-09-29 id:t001\n\
             x 2026-09-01 pri:B\nZed id:z\nAlpha id:a\n",
            "x 2026-09-01 Other\n\nx 2026-09-01 pri:B\n",
        ],
    ),
    // One of the done file is pasted as a copy, also once a write of ours
    // took another out and its undo put it back.
    (
        "Zed id:z\nOld dep:z\n",
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 1,3<CR>", "1 deleted; unblocked 1; 3 deleted", (1, 0)),
            Write("\nOld q\n"),
            Keys("u", LOST, (0, 0)),
            Keys(":del 2<CR>", "2 deleted", (1, 0)),
            Keys("u", "undid: 2 deleted", (0, 1)),
            Keys(
                "Gp",
                "pasted 2 tasks (1 task moved); a dependent of z changed \
                 since; dep:z not restored",
                (1, 0),
            ),
        ],
        [
            "\nOld q\nZed id:z\n(B) 2026-09-29 id:t001\n",
            "\nx 2026-09-01 pri:B\n",
        ],
    ),
    // Nor is one of the todo file lost twice where one of the done file is.
    (
        "Beta dep:a\nZed id:z\nOld dep:z\nx 2026-09-01 pri:B\nAlpha id:a\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys("GVkky", "yanked 3 tasks", (0, 0)),
            Keys(":del 5,6<CR>", "5 deleted; unblocked 1; 6 deleted", (1, 0)),
            Write("Beta q\nZed id:z\nOld dep:z\nx 2026-09-01 pri:B\n"),
            Keys("u", LOST, (0, 0)),
            Keys(":del 2,4<CR>", "2 deleted; unblocked 2; 4 deleted", (1, 0)),
            Write("Beta q\n\nOld q\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "pasted 4 tasks (3 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of z changed since; \
                 dep:z not restored",
                (1, 0),
            ),
        ],
        [
            "Beta q\n\nOld q\nx 2026-09-01 pri:B\nAlpha id:a\n\
             (B) 2026-09-29 id:t001\nZed id:z\n",
            "\n",
        ],
    ),
    // One is not lost with another that a stopped undo took out, once the
    // files show that undo whole.
    (
        "T\nT\nAlpha id:a\nBeta dep:a\nZed id:z\nOld dep:z\n",
        &[
            WriteDone("x 2026-09-01 T\n"),
            Read,
            Keys(":del 1,3<CR>", "1 deleted; 3 deleted; unblocked 2", (1, 0)),
            Write("\nT\n\nBeta q\nZed id:z\nOld dep:z\n"),
            Keys("u", LOST, (0, 0)),
            Keys("Gx", "5 reopened as 5", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("u", TODO_HELD, (0, 1)),
            Hold(None),
            Write("\nT\n\nBeta q\nZed id:z\nOld dep:z\n"),
            Read,
            Keys(
                ":del 1,3<CR>",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 deleted; 3 deleted; unblocked 2",
                (1, 0),
            ),
            Write("\nT\n\nBeta q\n\nOld q\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "moved 2 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of z changed since; dep:z not restored",
                (1, 0),
            ),
        ],
        [
            "\nT\n\nBeta q\n\nOld q\nAlpha id:a\nZed id:z\n",
            "x 2026-09-01 T\n",
        ],
    ),
    // One stays lost where an archive that stopped put another in the done
    // file only, once a later cut is refused.
    (
        "Alpha id:a\nBeta dep:a\nx 2026-09-01 pri:B\nZed id:z\nOld dep:z\nT\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 3<CR>", "3 deleted", (1, 0)),
            Keys(":del 1,6<CR>", "1 deleted; unblocked 1; 6 deleted", (2, 0)),
            Write("\nBeta q\n\nZed id:z\nOld dep:z\nT\n"),
            Keys("u", LOST, (1, 0)),
            Keys("u", "undid: 2 deleted", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys(":archive<CR>", TODO_HELD, (1, 0)),
            Hold(None),
            Write("\nBeta q\nx 2026-09-01 pri:B\nZed id:z\nOld dep:z\nT q\n"),
            Keys(
                ":del 2,6<CR>",
                "did not finish the write that stopped: todo.txt changed \
                 since; 2 deleted; 6 deleted",
                (2, 0),
            ),
            Keys(":del 2<CR>", "2 deleted; unblocked 2", (3, 0)),
            Write("\nBeta q\n\n\nOld q\nT q\n"),
            Keys("u", LOST, (2, 0)),
            Keys(
                "Gp",
                "pasted 3 tasks (2 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of z changed since; \
                 dep:z not restored",
                (3, 0),
            ),
        ],
        [
            "\nBeta q\n\n\nOld q\nT q\nAlpha id:a\n(B) 2026-09-29 id:t001\n\
             Zed id:z\n",
            "\n\n",
        ],
    ),
    // It stays lost also where a redo that took another out of the todo file
    // only stopped, once that file is as it was.
    (
        "Alpha id:a\nBeta dep:a\nx 2026-09-01 pri:B\nZed id:z\nOld dep:z\n",
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 1,6<CR>", "1 deleted; unblocked 1; 6 deleted", (1, 0)),
            Write("\nBeta q\nx 2026-09-01 pri:B\nZed id:z\nOld dep:z\n"),
            Keys("u", LOST, (0, 0)),
            Keys(":del 2,5<CR>", "2 deleted; 5 deleted", (1, 0)),
            Keys("u", "undid: 2 deleted; 5 deleted", (0, 1)),
            Hold(Some(&Held("done.txt"))),
            Keys("<C-r>", DONE_HELD, (1, 0)),
            Hold(None),
            Write("\nBeta q\nx 2026-09-01 pri:B\nZed id:z\nOld dep:z\n"),
            Read,
            Keys(
                ":del 3<CR>",
                "did not finish the write that stopped: todo.txt changed \
                 since; 3 deleted; unblocked 3",
                (1, 0),
            ),
            Write("\nBeta q\nx 2026-09-01 pri:B\n\nOld q\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "pasted 3 tasks (2 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of z changed since; \
                 dep:z not restored",
                (1, 0),
            ),
        ],
        [
            "\nBeta q\nx 2026-09-01 pri:B\n\nOld q\nAlpha id:a\n\
             (B) 2026-09-29 id:t001\nZed id:z\n",
            "\nx 2026-09-01 pri:B\n",
        ],
    ),
    // It stays lost also where a redo that stopped put another in the done
    // file, which the next key takes out of the todo file.
    (
        "Alpha id:a\nBeta dep:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\n\
         Zed id:z\nOld dep:z\n",
        &[
            Keys(":del 1,4<CR>", "1 deleted; unblocked 1; 4 deleted", (1, 0)),
            Keys(
                ":archive<CR>",
                "archived 1 task to done.txt; removed 2 blank lines",
                (2, 0),
            ),
            Keys(
                "u",
                "undid: archived 1 task to done.txt; removed 2 blank lines",
                (1, 1),
            ),
            Write("Beta q\nx 2026-09-01 pri:B\nZed id:z\nOld dep:z\n"),
            Keys("u", LOST, (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                ":del 3<CR>",
                "finished the write that stopped: todo.txt; 3 deleted; \
                 unblocked 2",
                (2, 0),
            ),
            Write("Beta q\n\nOld q\n"),
            Keys("u", LOST, (1, 0)),
            Keys(
                "Gp",
                "moved 3 tasks; a dependent of a changed since; \
                 dep:a not restored; a dependent of z changed since; \
                 dep:z not restored",
                (2, 0),
            ),
        ],
        [
            "Beta q\n\nOld q\nAlpha id:a\nx 2026-09-01 pri:B\nZed id:z\n",
            "x 2026-09-01 pri:B\nx 2026-09-01 Archived\nx 2026-09-01 pri:B\n",
        ],
    ),
    // One is lost too where an undo given up left another in neither file, one
    // that reads so being back.
    (
        "Alpha id:a\nBeta dep:a\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nZed\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 1,3<CR>", "1 deleted; unblocked 1; 3 deleted", (1, 0)),
            Write("\nBeta q\n\nx 2026-09-01 pri:B\nZed\n"),
            Keys("u", LOST, (0, 0)),
            Keys(":del 2,4<CR>", "2 deleted; 4 deleted", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", DONE_HELD, (0, 1)),
            Hold(None),
            Write("\nBeta q\n\nx 2026-09-01 pri:B\n\n"),
            Keys(
                ":replace 1 New<CR>",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 New; p pastes the lost text, if any",
                (2, 0),
            ),
            Write("\n\n\nx 2026-09-01 pri:B\n\n"),
            Keys("u", LOST, (1, 0)),
            Keys(
                "Gp",
                "pasted 4 tasks (3 tasks moved); a dependent of a changed \
                 since; dep:a not restored",
                (2, 0),
            ),
        ],
        [
            "\n\n\nx 2026-09-01 pri:B\nAlpha id:a\nx 2026-09-01 pri:B\n\
             (B) 2026-09-29 id:t001\nBeta q\n\n",
            "\n",
        ],
    ),
    // One lost before a cut that stopped is not the one of that cut, once it
    // is refused.
    (
        "T\nCc id:c\nDc dep:c\nOther\nT\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 1,2<CR>", "1 deleted; 2 deleted; unblocked 1", (1, 0)),
            Write("\n\nDc q\nOther\nT\n"),
            Keys("u", LOST, (0, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys(":del 3,4<CR>", DONE_HELD, (1, 0)),
            Hold(None),
            Write("\n\nDc q\nOther q\n\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 todo.txt changed since",
                (0, 0),
            ),
            Keys(
                "Gp",
                "moved 3 tasks; a dependent of c changed since; dep:c not \
                 restored",
                (1, 0),
            ),
        ],
        [
            "\n\nDc q\nOther q\n\nT\nCc id:c\nT\n",
            "x 2026-09-01 pri:B\n",
        ],
    ),
    // Two lost of different files stay two once a cut that lost none is
    // refused.
    (
        "Aa id:a\nDa dep:a\nBb id:b\nx 2026-09-01 pri:B\nDb dep:b\nCc id:c\n\
         Dc dep:c\n",
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys(":del 3,4<CR>", "3 deleted; unblocked 3; 4 deleted", (1, 0)),
            Write("Aa id:a\nDa dep:a\n\n\nDb q\nCc id:c\nDc dep:c\n"),
            Keys("u", LOST, (0, 0)),
            Keys(":del 4<CR>", "4 deleted; unblocked 4", (1, 0)),
            Write("Aa id:a\nDa dep:a\n\n\nDb q\n\nDc q\n"),
            Keys(":del 1,5<CR>", "1 deleted; unblocked 1; 5 deleted", (2, 0)),
            Write("\nDa q\n\n\nDb q\n\nDc q\n"),
            Keys("u", LOST, (1, 0)),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "pasted 5 tasks (4 tasks moved); a dependent of b changed \
                 since; dep:b not restored; a dependent of a changed since; \
                 dep:a not restored; a dependent of c changed since; dep:c \
                 not restored",
                (1, 0),
            ),
        ],
        [
            "\nDa q\n\n\nDb q\n\nDc q\nBb id:b\nx 2026-09-01 pri:B\nAa id:a\n\
             (B) 2026-09-29 id:t001\nCc id:c\n",
            "\nx 2026-09-01 pri:B\n",
        ],
    ),
    // One is lost also where one that reads the same stands, in either file,
    // once a later cut is refused too.
    (
        "x 2026-09-01 pri:B\nOld dep:z\nBeta dep:a\nZed id:z\nAlpha id:a\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys("ggjjjdd", "4 deleted; unblocked 2", (1, 0)),
            Keys("GVkd", "2 tasks changed; unblocked 3", (2, 0)),
            Keys("<Esc>ggjyy", "yanked 1 task", (2, 0)),
            Write("x 2026-09-01 pri:B\nOld q\nBeta q\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("u", LOST, (1, 0)),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "pasted 3 tasks (2 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of z changed since; \
                 dep:z not restored",
                (1, 0),
            ),
        ],
        [
            "x 2026-09-01 pri:B\nOld q\nBeta q\nAlpha id:a\n(B) 2026-09-29 \
             id:t001\nZed id:z\n",
            "x 2026-09-01 Other\n",
        ],
    ),
    (
        "C dep:a\nE dep:b\nB id:b\nA id:a\n",
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys("GkkVjd", "2 tasks changed; unblocked 1", (1, 0)),
            Write("C q\nE dep:b\nB id:b\n\n"),
            Keys("<Esc>u", LOST, (0, 0)),
            Keys(":del 3<CR>", "3 deleted; unblocked 2", (1, 0)),
            Write("C q\nE q\n\n\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "ggp",
                "pasted 3 tasks (2 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of b changed since; \
                 dep:b not restored",
                (1, 0),
            ),
        ],
        [
            "C q\nA id:a\n(B) 2026-09-29 id:t001\nB id:b\nE q\n\n\n",
            "\nx 2026-09-01 pri:B\n",
        ],
    ),
    // Nor is a yanked line of the todo file one the undo adds to the done
    // file, which goes in as it does alone: as a copy.
    (
        "C dep:a\nx 2026-09-01 pri:B\nA id:a\n",
        &[
            Keys("jjVjd", "2 tasks changed; unblocked 1", (1, 0)),
            Keys("<Esc>ggjyy", "yanked 1 task", (1, 0)),
            Write("C z\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "ggp",
                "pasted 2 tasks (1 task moved); a dependent of a changed \
                 since; dep:a not restored",
                (1, 0),
            ),
        ],
        [
            "C z\nA id:a\n(B) 2026-09-29 id:t001\n",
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
            Keys("t", "1 started; p pastes the lost text, if any", (2, 0)),
            Keys("p", "pasted 1 task", (3, 0)),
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
                (2, 0),
            ),
            Keys("p", "pasted 1 task", (3, 0)),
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
                (2, 0),
            ),
            Keys("p", "pasted 1 task", (3, 0)),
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
                (2, 0),
            ),
            Keys("u", "undid: 2 started", (1, 1)),
            Keys("u", "undid: 2 reopened as 2", (0, 2)),
        ],
        ["Old\n", "x 2026-09-01 Archived\nx 2026-09-01 Other\n"],
    ),
    // One given up, the file it wrote as it was before: the step is back.
    (
        "x 2026-09-29 A\nB\n",
        &[
            Keys(":archive<CR>", ARCHIVED, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("B\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: archived 1 task to done.txt",
                (0, 1),
            ),
        ],
        ["x 2026-09-29 A\nB\n", DONE_LIST],
    ),
    (
        "x 2026-09-29 A\nB\n",
        &[
            Keys(":archive<CR>", ARCHIVED, (1, 0)),
            Keys("u", "undid: archived 1 task to done.txt", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Read,
            Keys(
                "<C-r>",
                "did not finish the write that stopped: done.txt changed \
                 since; redid: archived 1 task to done.txt",
                (1, 0),
            ),
        ],
        [
            "B\n",
            "x 2026-09-01 pri:B\nx 2026-09-01 Archived\nx 2026-09-29 A\n",
        ],
    ),
    // So is a cut that stopped, and it is the last yank still.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Keys("<Esc>u", "undid: 3 tasks changed", (0, 1)),
            Hold(Some(&Held("done.txt"))),
            Keys("<C-r>", UNDO_HELD, (1, 0)),
            Hold(None),
            Write("Old\nAlpha id:a\nBeta dep:a\n\nNew\n"),
            Read,
            Keys(
                "<C-r>",
                "did not finish the write that stopped: todo.txt changed \
                 since; redid: 3 tasks changed",
                (1, 0),
            ),
            Keys("ggp", "pasted 3 tasks (2 tasks moved)", (2, 0)),
        ],
        [
            "Old\nAlpha id:a\nBeta dep:a\n(B) 2026-09-29 id:t001\n\n\n\nNew\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    // A line like the one it did not write is no write of its own.
    (
        TEXT,
        &[
            Keys("jVjjd", "3 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("Old\n\n\n"),
            WriteDone("\nx 2026-09-01 Archived\nx 2026-09-01 pri:B\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since; undid: 3 tasks changed",
                (0, 1),
            ),
        ],
        [
            TEXT,
            "x 2026-09-01 pri:B\nx 2026-09-01 Archived\nx 2026-09-01 pri:B\n",
        ],
    ),
    // Its cut is owed the link it took: a paste says why it is not back.
    (
        "Old dep:a\nAlpha id:a\nBeta\n",
        &[
            Keys("jVjjd", "3 tasks changed; unblocked 1", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("Old\n\n\n"),
            Read,
            Keys(
                "ggp",
                "did not finish the write that stopped: todo.txt changed \
                 since; pasted 3 tasks (2 tasks moved); a dependent of a \
                 changed since; dep:a not restored",
                (2, 0),
            ),
        ],
        [
            "Old\nAlpha id:a\nBeta\n(B) 2026-09-29 id:t001\n\n\n",
            "\nx 2026-09-01 Archived\n",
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
            Keys("p", "moved 2 tasks; relinked 1", (1, 0)),
            Copied("Alpha id:a\nBeta"),
        ],
        ["Old dep:a\nAlpha id:a\nBeta\n\n\n", "x 2026-09-01 Other\n"],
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
    // The links of an older cut follow the write that stopped, whatever was
    // yanked since: their line is found where that write left it.
    (
        "A id:a\nH dep:a\nI dep:a\nJ dep:a\nx 2026-09-01 Z\nD\n",
        &[
            Keys(
                "Gyy:del 1<CR>GoX id:a<CR><Esc>:tag 1,2 dep:a<CR>",
                "1 tagged dep:a; 2 tagged dep:a",
                (3, 0),
            ),
            Write(
                "\nH dep:a\nI dep:a q\nJ\nx 2026-09-01 Z\nD\n\
                 2026-09-29 X id:a\n",
            ),
            Hold(Some(&Held("todo.txt"))),
            Keys(
                ":archive<CR>",
                "done.txt was written, todo.txt was not; held — the next \
                 write finishes it",
                (4, 0),
            ),
            Hold(None),
            Keys(
                "u",
                "finished the write that stopped: todo.txt; undid: archived \
                 1 task to done.txt; removed 1 blank line",
                (3, 1),
            ),
            Keys("u", LOST, (2, 1)),
            Keys("u", "undid: 6 added as id:a: X", (1, 2)),
            Keys("u", LOST, (0, 2)),
            Keys("Gp", "moved 1 task; relinked 3", (1, 0)),
        ],
        [
            "H dep:a\nI dep:a q\nJ dep:a\nx 2026-09-01 Z\nD\nA id:a\n",
            DONE_LIST,
        ],
    ),
    // A new write that ends the undo keeps the cut: refused while its line of
    // the todo file is back, and undone once that is out again.
    (
        "Old\nNew\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys("2GVjd", "2 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("Old\nNew\nX\n"),
            Keys(
                "ggt",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 started; p pastes the lost text, if any",
                (2, 0),
            ),
            Keys("u", "undid: 1 started", (1, 1)),
            Keys("u", LOST, (0, 1)),
            Keys("p", "pasted 2 tasks", (1, 0)),
        ],
        [
            "Old\n2026-09-29 New id:t001\n(B) 2026-09-29 id:t002\nNew\nX\n",
            "\n",
        ],
    ),
    (
        "Old\nNew\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys("2GVjd", "2 tasks changed", (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("Old\nNew\nX\n"),
            Keys(
                "ggt",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 started; p pastes the lost text, if any",
                (2, 0),
            ),
            Keys("u", "undid: 1 started", (1, 1)),
            Write("Old\n\nX\n"),
            Keys("u", "undid: 2 tasks changed", (0, 2)),
        ],
        ["Old\nNew\nX\n", "x 2026-09-01 pri:B\n"],
    ),
    // An undo that stopped and was given up, then shown whole: the links it
    // gave back end with it, for the text a refused undo lost too.
    (
        "A id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n",
        &[
            Keys(":del 1<CR>", "1 deleted; unblocked 1, 2, 3", (1, 0)),
            Write("\nH\nI dep:a\nJ\nD\n"),
            Read,
            Write("\nH\nI\nJ\nD\n"),
            Read,
            Keys("ggjjVjjd", "3 tasks changed", (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (1, 1)),
            Write("\nH q\nI\nJ\nD\n"),
            Read,
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 todo.txt changed since",
                (0, 1),
            ),
            Write("\nH\nI\nJ\nD\n"),
            WriteDone(DONE_LIST),
            Read,
            Keys(
                "Gkp",
                "moved 1 task; relinked 3; 2 dependents of a changed since; \
                 dep:a not restored",
                (1, 0),
            ),
        ],
        ["\nH\nI\nJ dep:a\nD\nA id:a\n", DONE_LIST],
    ),
    // So they do where a refused redo ends it, and only the paste asks.
    (
        "A id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n",
        &[
            Keys(":del 1<CR>", "1 deleted; unblocked 1, 2, 3", (1, 0)),
            Write("\nH\nI dep:a\nJ\nD\n"),
            Read,
            Write("\nH\nI\nJ\nD\n"),
            Read,
            Keys("ggjjVjjd", "3 tasks changed", (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (1, 1)),
            Write("\nH q\nI\nJ\nD\n"),
            Read,
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 todo.txt changed since",
                (0, 1),
            ),
            Keys(
                "<C-r>",
                "can't redo: the list changed — look again; p pastes the \
                 lost text, if any",
                (0, 0),
            ),
            Keys(
                "Gkp",
                "pasted 2 tasks (1 task moved); relinked 3; 2 dependents of a changed since; dep:a not restored",
                (1, 0),
            ),
        ],
        [
            "\nH q\nI\nJ dep:a\nD\nA id:a\n(B) 2026-09-29 id:t001\n",
            "\nx 2026-09-01 Archived\n",
        ],
    ),
    // A cut whose own list could not be read back: what another program did
    // to a line of its links since is seen all the same.
    (
        "A id:a\nH dep:a\nI dep:a\nB id:b\nD\n",
        &[
            Hold(Some(&Unread)),
            Keys(":del 1<CR>", "unsynced", (1, 0)),
            EndIfRead,
            Hold(None),
            Opened,
            Write("\nH\nI q\nB id:b\nD\n"),
            Read,
            Write("\nH\nI\nB id:b\nD\n"),
            Read,
            Write("\nH q\nI\nB id:b\nD\n"),
            Keys("u", LOST, (0, 0)),
            Keys(
                "Gp",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
                (1, 0),
            ),
        ],
        ["\nH q\nI\nB id:b\nD\nA id:a\n", DONE_LIST],
    ),
    // Files that cannot be read after a write that stopped: a reading of
    // the watch shows the list before the paste.
    (
        LINKS,
        &[
            Hold(Some(&Taken)),
            Keys("jjVjd", DONE_HELD, (1, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Write("New\nOld\nBeta\n\n"),
            Read,
            Keys(
                "<Esc>p",
                "did not finish the write that stopped: todo.txt, \
                 done.txt changed since; pasted 2 tasks (1 task moved); \
                 relinked 3",
                (2, 0),
            ),
        ],
        [
            "New\nOld\nBeta dep:a\n\nAlpha id:a\n(B) 2026-09-29 id:t001\n",
            DONE_LIST,
        ],
    ),
    // The links of a cut before a write that could not be read follow that
    // write, unless it stopped before the todo file.
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Hold(Some(&Taken)),
            Keys("ggONew<Esc>", "held", (2, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Keys("Gp", "moved 1 task; relinked 3", (3, 0)),
        ],
        [
            "2026-09-29 New id:t001\nOld\nBeta dep:a\n\nAlpha id:a\n",
            DONE_LIST,
        ],
    ),
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Keys("ggjx", "2 done: Beta", (2, 0)),
            Hold(Some(&ShutTodo)),
            Keys(":archive<CR>", TODO_HELD, (3, 0)),
            Hold(None),
            Opened,
            WriteDone(DONE_LIST),
            Keys("uu", "undid: 2 done: Beta", (1, 1)),
            Keys("p", "moved 1 task; relinked 2", (2, 0)),
        ],
        ["Old\nBeta dep:a\nAlpha id:a\n\n", DONE_LIST],
    ),
    // The links a paste that could not be read gave are loose at its undo as
    // they were: one of a dependent the undo refused for a loop did not cut
    // is not, and the paste is refused.
    (
        "A id:a dep:b\nB id:b\nC id:c dep:a\nD id:d\nE id:e\n",
        &[
            Keys("ggddGpu", "undid: moved 1 task; relinked 2", (1, 1)),
            Write("\nB id:b dep:c\nC id:c\nD id:d\nE id:e\n"),
            Keys(
                "<C-r>",
                "can't redo: 2 → A → 1 → 2 would be a dependency cycle; p \
                 pastes the lost text, if any",
                (1, 0),
            ),
            Write("\nB id:b\nC id:c\nD id:d\nE id:e\n"),
            Keys(
                "GoZ id:a<CR><Esc><Esc>:tag 3 dep:a<CR>:del 5<CR>",
                "5 deleted; unblocked 3",
                (4, 0),
            ),
            Hold(Some(&Taken)),
            Keys("ggP", "held", (5, 0)),
            Hold(None),
            WriteDone(DONE_LIST),
            Read,
            Keys("ggyyu", "undid: moved 1 task; relinked 2, 3", (4, 1)),
            Write("\nB id:b dep:d\nC id:c\nD id:d\nE id:e\n\n"),
            Keys(
                "Gp",
                "3 → A → 1 → 3 would be a dependency cycle — use :undep 1 on \
                 3 first",
                (4, 1),
            ),
        ],
        ["\nB id:b dep:d\nC id:c\nD id:d\nE id:e\n\n", DONE_LIST],
    ),
    // A line lost with one that reads the same, which another program gave
    // back as the undo given up was to, is lost still where a third is: of
    // the lines the last yank owed when a reading found that one,
    (
        "B id:b\nO dep:b\nA id:a\nY dep:a\nD\n",
        &[
            WriteDone("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
            Read,
            Keys(
                ":del 1<CR>:del 2,5<CR>:del 3,4<CR>",
                "3 deleted; 4 deleted",
                (3, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            Hold(None),
            Write("\nO\n\nY q\nD\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 todo.txt changed since",
                (1, 1),
            ),
            Write("\nO\n\nY\nD\n"),
            WriteDone("\nx 2026-09-01 pri:B\n"),
            Read,
            Write("\nO q\n\nY\nD\n"),
            Keys("u", LOST, (0, 1)),
            Keys(
                "Gp",
                "pasted 3 tasks (2 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of b changed since; \
                 dep:b not restored",
                (1, 0),
            ),
        ],
        [
            "\nO q\n\nY\nD\nA id:a\n(B) 2026-09-29 id:t001\nB id:b\n",
            "\nx 2026-09-01 pri:B\n",
        ],
    ),
    // and of those it has where the clipboard holds another text.
    (
        "A id:a\nO dep:a\nD\nB id:b\nY dep:b\nx 2026-09-01 pri:B\n",
        &[
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Keys(
                ":del 1<CR>:del 2,6<CR>ggjVjjy:del 2,4<CR>",
                "2 deleted; unblocked 2; 4 deleted",
                (3, 0),
            ),
            Write("\nO\n\n\nY q\n\n"),
            Keys("u", LOST, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 pri:B\n"),
            Read,
            Write("\nO q\nD\n\nY q\n\n"),
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the \
                 lost text, if any; did not finish the write that stopped: \
                 todo.txt, done.txt changed since",
                (0, 1),
            ),
            Copies("Old"),
            Keys(
                "Gp",
                "moved 3 tasks; a dependent of b changed since; dep:b not \
                 restored; a dependent of a changed since; dep:a not restored",
                (1, 0),
            ),
        ],
        [
            "\nO q\nD\n\nY q\n\nB id:b\nx 2026-09-01 pri:B\nA id:a\n",
            "x 2026-09-01 pri:B\n",
        ],
    ),
];

/// Writes that stopped before the todo file while the last yank holds a cut
/// with its links.
pub(super) const LINKED: &[Stops] = &[
    // An undo that stopped, given up and tried again, gives the files back
    // as one that did not stop, whatever another program wrote before it.
    (
        "A\nB\n",
        &[
            WriteDone("x 2026-09-01 Z\n"),
            Read,
            Keys(
                "Vjx",
                "2 tasks changed; hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Write("\n"),
            Hold(Some(&Held("done.txt"))),
            Keys("<Esc>u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\n\n"),
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 2 tasks changed",
                (0, 1),
            ),
        ],
        ["A\nB\n", "x 2026-09-01 Z\n"],
    ),
    // What a refused step stood on is followed before an undo given up puts
    // its own back.
    (
        "Old\nA id:a\nZ dep:a\nY dep:a\nE\nD\n",
        &[
            Keys("2Gdd", "2 deleted; unblocked 2, 3", (1, 0)),
            Write("Old\nA id:a\nZ\nY dep:a\nE\nD\n"),
            Read,
            Keys(":append 3,4,5 w<CR>", "3 Z w; 4 Y dep:a w; 5 E w", (2, 0)),
            Keys(
                ":done 6<CR>",
                "6 done: D; archived to done.txt; hides at the next key or in \
                 2 seconds",
                (3, 0),
            ),
            Keys("ggyy", "yanked 1 task", (3, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            Hold(None),
            Write("Old\n\nZ w\nY dep:a w\nE more\nD\n"),
            Read,
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the lost \
                 text, if any; did not finish the write that stopped: \
                 todo.txt changed since",
                (1, 1),
            ),
            Write("Old\n\nZ w\nY dep:a w\nE more\n\n"),
            Read,
            Keys("u", "undid: 5 done: D", (1, 1)),
            Keys(
                "u",
                "can't undo: the list changed — look again; p pastes the lost \
                 text, if any",
                (0, 1),
            ),
            Keys(
                "Gp",
                "moved 4 tasks; a dependent of a changed since; 2 changed \
                 since; dep:a not restored",
                (1, 0),
            ),
        ],
        [
            "Old\n\nZ w\nY dep:a w\nE more\nD\nZ\nY dep:a\nE\nA id:a\n",
            "",
        ],
    ),
    // One that passed over a task done already says only why it stopped.
    (
        "A\nB\n",
        &[
            WriteDone("x 2026-09-01 Z\n"),
            Read,
            Hold(Some(&Held("todo.txt"))),
            Keys(":set hidden_tasks=<CR>j2x", TODO_HELD, (1, 0)),
            Hold(None),
            Keys("yy", "yanked 1 task", (1, 0)),
            Copied("x 2026-09-01 Z"),
            Keys(
                "u",
                "finished the write that stopped: todo.txt; undid: 2 done: B",
                (0, 1),
            ),
        ],
        ["A\nB\n", "x 2026-09-01 Z\n"],
    ),
    // The cursor and the view are where the lines of both files put them,
    // those the write was to take out again among them.
    (
        "A\nB\n",
        &[
            WriteDone("x 2026-09-01 P\nx 2026-09-01 Q\n"),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys(":set hidden_tasks=<CR>Gx", UNDO_HELD, (1, 0)),
            Hold(None),
            Keys("yy", "yanked 1 task", (1, 0)),
            Copied("x 2026-09-01 P"),
        ],
        ["A\nB\nQ\n", "x 2026-09-01 P\nx 2026-09-01 Q\n"],
    ),
    (
        "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\n\
         n\no\np\nq\nr\ns\nt\nu\nv\nw\nx\ny\nz\n",
        &[
            WriteDone("x 2026-09-01 P\nx 2026-09-01 Q\n"),
            Read,
            Keys(":set hidden_tasks=<CR>Gx", "28 reopened as 27", (1, 0)),
            Keys("u", "undid: 28 reopened as 27", (0, 1)),
            Hold(Some(&Held("done.txt"))),
            Keys("<C-r>", UNDO_HELD, (1, 0)),
            Hold(None),
            Keys("yy", "yanked 1 task", (1, 0)),
            Copied("Q"),
            Keys("Hyy", "yanked 1 task", (1, 0)),
            Copied("i"),
        ],
        [
            "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\n\
         n\no\np\nq\nr\ns\nt\nu\nv\nw\nx\ny\nz\nQ\n",
            "x 2026-09-01 P\nx 2026-09-01 Q\n",
        ],
    ),
    (
        "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\n\
         n\no\np\nq\nr\ns\nt\nu\nv\nw\nx\ny\nz\n",
        &[
            Keys(":set hidden_tasks=<CR>GVkkx", "3 tasks changed", (1, 0)),
            Keys("u", "undid: 3 tasks changed", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            Keys("yy", "yanked 1 task", (1, 0)),
            Copied("x"),
            Keys("Hyy", "yanked 1 task", (1, 0)),
            Copied("i"),
        ],
        [
            "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\n\
         n\no\np\nq\nr\ns\nt\nu\nv\nw\nx\ny\nz\n",
            "x 2026-09-29 x\nx 2026-09-29 y\nx 2026-09-29 z\n",
        ],
    ),
    // A dependent that a redo wrote before it stopped is not gone.
    (
        "Old\nAlpha id:a\nBeta dep:a\n",
        &[
            Keys("2Gdd", "2 deleted; unblocked 2", (1, 0)),
            Keys(":done 2<CR>", BETA_DONE, (2, 0)),
            Keys(":set hidden_tasks=<CR>Gx", "2 reopened as 2", (3, 0)),
            Keys("u", "undid: 2 reopened as 2", (2, 1)),
            Hold(Some(&Held("done.txt"))),
            Keys("<C-r>", UNDO_HELD, (3, 0)),
            Hold(None),
            Write("Old\n"),
            Read,
            Keys(
                "<C-r>",
                "did not finish the write that stopped: todo.txt changed \
                 since; redid: 2 reopened as 2",
                (3, 0),
            ),
            Keys(
                "p",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
                (4, 0),
            ),
        ],
        ["Old\nBeta\nAlpha id:a\n", "\n"],
    ),
    // `gv` takes the tasks an undo that stopped put back.
    (
        "A\nB\nC\nD\n",
        &[
            Keys(
                "jVjx",
                "2 tasks changed; hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Keys("gvy", "yanked 2 tasks", (0, 1)),
            Copied("B\nC"),
        ],
        ["A\nB\nC\nD\n", "x 2026-09-29 B\nx 2026-09-29 C\n"],
    ),
    // Not those a key that stopped was to take out: nothing is selected, so
    // `V` starts a selection and ends none.
    (
        "E\n",
        &[
            Hold(Some(&Held("todo.txt"))),
            Keys("ggVjxgv", "the list changed — look again", (1, 0)),
            Keys("Vy", "yanked 1 task", (1, 0)),
        ],
        ["E\n", "x 2026-09-29 E\n"],
    ),
    // An undo given up is turned back by the reading after the next `u`,
    // which finds the files as the list shows them.
    (
        "x 2026-09-02 E\n",
        &[
            Keys("x", "1 reopened", (1, 0)),
            Keys(
                "x",
                "1 done: E; archived to done.txt; hides at the next key or \
                 in 2 seconds",
                (2, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("E\nNew\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 1 reopened",
                (0, 2),
            ),
            Read,
            Keys("u", "undid: 1 done: E", (0, 2)),
        ],
        ["E\nx 2026-09-02 E\nNew\n", ""],
    ),
    // The done line it was to take out is held in sight no more.
    (
        "",
        &[
            WriteDone("x 2026-09-01 C\n"),
            Read,
            Keys(":reopen done:1<CR>", "done:1 reopened as 1", (1, 0)),
            Keys(
                "u",
                "undid: 1 reopened as 1; hides at the next key or in 2 seconds",
                (0, 1),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("<C-r>", UNDO_HELD, (1, 0)),
            Rows(&["C"]),
        ],
        ["C\n", "x 2026-09-01 C\n"],
    ),
    (
        "A\nB\n",
        &[
            Keys(
                "x",
                "1 done: A; archived to done.txt; hides at the next key or \
                 in 2 seconds",
                (1, 0),
            ),
            WriteDone("x 2026-09-29 A\nx 2026-09-01 Z\n"),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Rows(&["A", "B"]),
        ],
        ["A\nB\n", "x 2026-09-29 A\nx 2026-09-01 Z\n"],
    ),
    // A last line it was to take out is out, with a line break or without.
    (
        "",
        &[
            WriteDone("x 2026-09-01 A\n"),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys(":set hidden_tasks=<CR>Gx", UNDO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "dd",
                "finished the write that stopped: done.txt; 1 deleted",
                (2, 0),
            ),
        ],
        ["\n", "\n"],
    ),
    (
        "",
        &[
            WriteDone("x 2026-09-01 A"),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys(":set hidden_tasks=<CR>Gx", UNDO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "dd",
                "finished the write that stopped: done.txt; 1 deleted",
                (2, 0),
            ),
        ],
        ["\n", ""],
    ),
    (
        "B\nC\n",
        &[
            Keys(
                "GVkx",
                "2 tasks changed; hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Keys(
                "gvd",
                "finished the write that stopped: done.txt; 2 tasks changed",
                (1, 0),
            ),
        ],
        ["\n\n", ""],
    ),
    (
        "B\nC",
        &[
            Keys(
                "GVkx",
                "2 tasks changed; hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Keys(
                "gvd",
                "finished the write that stopped: done.txt; 2 tasks changed",
                (1, 0),
            ),
        ],
        ["\n", ""],
    ),
    (
        "",
        &[
            WriteDone("x 2026-09-01 B\nx 2026-09-01 C\n"),
            Read,
            Keys(":set hidden_tasks=<CR>GVkx", "2 tasks changed", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("u", TODO_HELD, (0, 1)),
            Hold(None),
            Keys("gvy", "yanked 2 tasks", (0, 1)),
            Copied("x 2026-09-01 B\nx 2026-09-01 C"),
        ],
        ["B\nC\n", "x 2026-09-01 B\nx 2026-09-01 C\n"],
    ),
    (
        "",
        &[
            WriteDone("x 2026-09-01 B\nx 2026-09-01 C"),
            Read,
            Keys(":set hidden_tasks=<CR>GVkx", "2 tasks changed", (1, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys("u", TODO_HELD, (0, 1)),
            Hold(None),
            Keys("gvy", "yanked 2 tasks", (0, 1)),
            Copied("x 2026-09-01 B\nx 2026-09-01 C"),
        ],
        ["B\nC\n", "x 2026-09-01 B\nx 2026-09-01 C"],
    ),
    // So too when no write stopped.
    (
        "B\nC\n",
        &[
            Keys(
                "GVkx",
                "2 tasks changed; hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Keys("u", "undid: 2 tasks changed", (0, 1)),
            Keys("gvd", "2 tasks changed", (1, 0)),
        ],
        ["\n\n", ""],
    ),
    (
        "B\nC",
        &[
            Keys(
                "GVkx",
                "2 tasks changed; hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Keys("u", "undid: 2 tasks changed", (0, 1)),
            Keys("gvd", "2 tasks changed", (1, 0)),
        ],
        ["\n", ""],
    ),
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
    // One made while the last yank owes the text of a refused undo.
    (
        "A id:a\nB id:b\nH dep:b\nI dep:b\nD\nx 2026-09-01 Z\n",
        &[
            Keys("ggyy", "yanked 1 task", (0, 0)),
            Keys(":del 2<CR>", "2 deleted; unblocked 2, 3", (1, 0)),
            Keys("ggyy", "yanked 1 task", (1, 0)),
            Write("A id:a\n\nH q\nI\nD\nx 2026-09-01 Z\n"),
            Keys("u", LOST, (0, 0)),
            Hold(Some(&Held("todo.txt"))),
            Keys(":archive<CR>", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "Gp",
                "finished the write that stopped: todo.txt; moved 1 task; \
                 relinked 3; a dependent of b changed since; dep:b not \
                 restored",
                (2, 0),
            ),
        ],
        ["A id:a\nH q\nI dep:b\nD\nB id:b\n", "x 2026-09-01 Z\n"],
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
                "can't undo: 3 → 2 → 3 is a dependency cycle",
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
                (2, 0),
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
    // The redo of an archive that is given up took no dependent.
    (
        LINKS,
        &[
            Keys("jjdd", "3 deleted; unblocked 2", (1, 0)),
            Keys(
                "ggjx",
                "2 done: Beta; archived to done.txt; hides at the \
                next key or in 2 seconds",
                (2, 0),
            ),
            Keys("u", "undid: 2 done: Beta", (1, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (2, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Read,
            Keys(
                "p",
                "did not finish the write that stopped: done.txt changed \
                 since; moved 1 task; relinked 2",
                (2, 0),
            ),
        ],
        ["Old\nBeta dep:a\nAlpha id:a\n\n", "x 2026-09-01 Other\n"],
    ),
    // An undo given up, a twin of its task in the todo file and a line
    // added there: the step is back, and says again what it said.
    (
        "A\nA\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nA\nB\nC\n"),
            Read,
            Keys("u", TODO_GIVEN_UP, (0, 1)),
            Keys("<C-r>", REDONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
        ],
        ["A\nA\nB\nC\n", ""],
    ),
    // A write after that ends no step: `p` has nothing, `u` still has it.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            Read,
            Keys(
                "t",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 started",
                (2, 0),
            ),
            Keys("p", "nothing to paste", (2, 0)),
            Keys("u", "undid: 1 started", (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\n", ""],
    ),
    // With a new line too: `<C-r>` has none to redo, and no text is lost.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\nNew\n"),
            Read,
            Keys("<C-r>", "nothing to redo", (1, 0)),
            Keys("u", TODO_GIVEN_UP, (0, 1)),
            Keys("p", "nothing to paste", (0, 1)),
        ],
        ["A\nB\nNew\n", ""],
    ),
    // The line it put back changed since is another line.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("A z\nB\n"),
            Read,
            Keys("u", TODO_GIVEN_UP, (0, 1)),
        ],
        ["A\nA z\nB\n", ""],
    ),
    // One that it put back stands: again it would stand there twice.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("A\nB\nNew\n"),
            Read,
            Keys("u", "nothing to undo", (0, 1)),
        ],
        ["A\nB\nNew\n", "x 2026-09-29 A\n"],
    ),
    (
        "A\nB\n",
        &[
            Keys(
                "Vjx",
                "2 tasks changed; hides at the next key or in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            Read,
            Keys("u", "nothing to undo", (0, 1)),
        ],
        ["\nB\n", "x 2026-09-29 A\nx 2026-09-29 B\n"],
    ),
    // The step finds its line in no file: it is not back, and `p` has it.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Read,
            Keys("u", "nothing to undo", (0, 1)),
        ],
        ["\nB\n", "x 2026-09-01 Other\n"],
    ),
    // Two given up, in one reading or in two: the later step is undone first.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            WriteDone(TWO_DONE),
            Keys("u", UNDO_HELD_TOO, (0, 2)),
            Hold(None),
            Write("\n\nC\n"),
            Keys("u", B_GIVEN_UP, (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\nC\n", "\n\nx 2026-09-01 Z\n"],
    ),
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            WriteDone(TWO_DONE),
            Keys("u", UNDO_HELD_TOO, (0, 2)),
            Hold(None),
            Write("A\n\nC\n"),
            Read,
            Write("\n\nC\n"),
            Keys("u", B_GIVEN_UP, (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\nC\n", "\n\nx 2026-09-01 Z\n"],
    ),
    // Of three, the second is the last to be given up: under the third.
    (
        "A\nB\nC\nD\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Keys("x", C_DONE, (3, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            WriteDone(THREE_DONE),
            Keys("u", UNDO_HELD_TOO, (1, 2)),
            WriteDone(THREE_MORE),
            Keys("u", UNDO_HELD_TOO, (0, 3)),
            Hold(None),
            Write("\nB\n\nD\n"),
            Read,
            Write("\n\n\nD\n"),
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 1 done: C",
                (2, 1),
            ),
            Keys("u", "undid: 1 done: B", (1, 2)),
            Keys("u", "undid: 1 done: A", (0, 3)),
        ],
        ["A\nB\nC\nD\n", "\n\n\nx 2026-09-01 Z\nx 2026-09-01 More\n"],
    ),
    // The second is under the third, and under the first redone since.
    (
        "A\nB\nC\nD\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Keys("x", C_DONE, (3, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            WriteDone(THREE_DONE),
            Keys("u", UNDO_HELD_TOO, (1, 2)),
            Hold(None),
            WriteDone(THREE_MORE),
            Keys("u", A_NOT_B, (0, 3)),
            Write("A\nB\n\nD\n"),
            Keys("<C-r>", REDONE, (2, 1)),
            Write("\n\n\nD\n"),
            Read,
            Keys("u", "undid: 1 done: A", (2, 1)),
            Keys("u", "undid: 2 done: C", (1, 2)),
            Keys("u", "undid: 2 done: B", (0, 3)),
        ],
        ["A\nB\nC\nD\n", "\n\n\nx 2026-09-01 Z\nx 2026-09-01 More\n"],
    ),
    // One redone while the later step was away is the last done.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone(TWO_DONE),
            Keys("u", A_NOT_B, (0, 2)),
            Keys("<C-r>", REDONE, (1, 1)),
            Write("\n\nC\n"),
            Read,
            Keys("u", "undid: 1 done: A", (1, 1)),
            Keys("u", "undid: 2 done: B", (0, 2)),
        ],
        ["A\nB\nC\n", "\n\nx 2026-09-01 Z\n"],
    ),
    // Not over the step that a new write kept half undone, whole again.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone(TWO_DONE),
            Keys("u", A_NOT_B, (0, 2)),
            Keys("<C-r>", REDONE, (1, 1)),
            Keys("Gt", "2 started", (3, 0)),
            Write("\n\nC started:2026-09-29T0900Z\n"),
            Keys("u", "undid: 1 started", (2, 1)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 2)),
            Hold(None),
            Write("\n\nC\n"),
            Keys("u", B_GIVEN_UP, (1, 2)),
            Keys("u", "undid: 1 done: A", (0, 3)),
        ],
        ["A\nB\nC\n", "\n\nx 2026-09-01 Z\n"],
    ),
    // An undo that is the first to find the files so takes the step that is
    // back, then the older one.
    (
        "A\nB\n",
        &[
            Keys("jt", "2 started", (1, 0)),
            Keys("ggx", DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("\nB started:2026-09-29T0900Z\n"),
            Keys("u", TODO_GIVEN_UP, (1, 1)),
            Keys("u", "undid: 2 started", (0, 2)),
        ],
        ["A\nB\n", ""],
    ),
    (
        "A\nB\n",
        &[
            Keys("jt", "2 started", (1, 0)),
            Keys("ggx", DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("\nB z\n"),
            Keys("u", TODO_GIVEN_UP, (1, 1)),
            Keys("u", "can't undo: the list changed — look again", (0, 1)),
        ],
        ["A\nB z\n", ""],
    ),
    // One of the other way finds no step, and none is lost.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            Keys("<C-r>", "nothing to redo", (1, 0)),
            Keys("u", TODO_GIVEN_UP, (0, 1)),
        ],
        ["A\nB\n", ""],
    ),
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Keys("u", "nothing to undo", (0, 1)),
            Keys("<C-r>", DONE_GIVEN_UP, (1, 0)),
        ],
        ["\nB\n", "x 2026-09-29 A\nx 2026-09-01 Other\n"],
    ),
    // Nor where another writer has the files: `:undo` keeps its line to try
    // again.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            Lock(true),
            Keys(
                ":undo<CR>",
                "todo.txt is busy (locked by another writer) — nothing \
                 changed, try again",
                (0, 1),
            ),
            Lock(false),
            Keys("<CR>", TODO_GIVEN_UP, (0, 1)),
        ],
        ["A\nB\n", ""],
    ),
    // Nor is the step that a redo has after the one that is back.
    (
        "A\nB\n",
        &[
            WriteDone("x 2026-09-01 Z\n"),
            Read,
            Keys("x", DONE, (1, 0)),
            Keys(":reopen done:1<CR>", "done:1 reopened as 2", (2, 0)),
            Keys(
                "u",
                "undid: 2 reopened as 2; hides at the next key or in 2 seconds",
                (1, 1),
            ),
            Keys("u", "undid: 1 done: A", (0, 2)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Z\n"),
            Keys("<C-r>", DONE_GIVEN_UP, (1, 1)),
            Keys("<C-r>", "redid: 3 reopened as 3", (2, 0)),
        ],
        ["\nB\nZ\n", "\nx 2026-09-29 A\n"],
    ),
    // The task is named by its row at the press, not in that reading.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            Write("Newer\nA\nB\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Keys(
                "<C-r>",
                "did not finish the write that stopped: done.txt, todo.txt \
                 changed since; redid: 1 done: A; archived to done.txt \
                 as 2; hides at the next key or in 2 seconds",
                (1, 0),
            ),
        ],
        ["Newer\n\nB\n", "x 2026-09-29 A\nx 2026-09-01 Other\n"],
    ),
    // The undo of another step between, which ran, forgets none.
    (
        "A\nB\n",
        &[
            Keys("jt", "2 started", (1, 0)),
            Keys("ggx", DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("New\nA\nB started:2026-09-29T0900Z\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 3 started",
                (0, 2),
            ),
            Write("\nB\n"),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\n", ""],
    ),
    // Files put back only while an older undo runs: it takes its own step.
    (
        "A\nB\n",
        &[
            Keys("jt", "2 started", (1, 0)),
            Keys("ggx", DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(Some(&BackAgain)),
            Keys(
                "u",
                "finished the write that stopped: done.txt; undid: 1 started",
                (1, 1),
            ),
            Hold(None),
            Keys("u", "undid: 1 done: A", (0, 2)),
        ],
        ["A\nB\n", ""],
    ),
    // A dependent that is out again is on no line: the task that
    // comes to stand on its old one is not it.
    (
        "Old\nAlpha id:a\nBeta dep:a\nDelta\nGamma\n",
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("x", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("Old\n\n\nDelta\nGamma\n"),
            Keys(
                ":archive<CR>",
                "did not finish the write that stopped: todo.txt changed \
                 since; removed 2 blank lines",
                (2, 0),
            ),
            Keys("Gp", "moved 1 task; a dependent of a is gone", (3, 0)),
        ],
        ["Old\nDelta\nGamma\nAlpha id:a\n", "x 2026-09-29 Beta\n"],
    ),
    // The redo of a stopped undo that stops too, before the todo file: what
    // it did not do to the yank is not turned back.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys(
                "<C-r>",
                "finished the write that stopped: done.txt; done.txt was \
                 written, todo.txt was not; held — the next write finishes it",
                (2, 0),
            ),
            Hold(None),
            WriteDone(""),
            Read,
            Keys(
                "p",
                "did not finish the write that stopped: done.txt changed \
                 since; moved 1 task; relinked 2",
                (2, 0),
            ),
        ],
        ["Old\n\nBeta dep:a\nAlpha id:a\n", ""],
    ),
    // The redo refused, as the done file changed: the dependent that the
    // undo put back stays in the list, and `p` gives it its link.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone("x 2026-09-29 Beta\nx 2026-09-01 Other\n"),
            Keys(
                "<C-r>",
                "can't redo: the list changed — look again; did not finish \
                 the write that stopped: done.txt changed since",
                (1, 0),
            ),
            Keys("p", "moved 1 task; relinked 2", (2, 0)),
        ],
        [
            "Old\n\nBeta dep:a\nAlpha id:a\n",
            "x 2026-09-29 Beta\nx 2026-09-01 Other\n",
        ],
    ),
    // Of two stopped undos only the one given up takes its dependent out.
    (
        "Old\nAlpha id:a\nBeta dep:a\nGamma dep:a\n",
        &[
            Keys("jdd", "2 deleted; unblocked 2, 3", (1, 0)),
            Keys("x", BETA_DONE, (2, 0)),
            Keys(
                "jx",
                "2 done: Gamma; archived to done.txt; hides at the next key or \
                 in 2 seconds",
                (3, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            Hold(None),
            Keys(
                "ggt",
                "finished the write that stopped: done.txt; 1 started",
                (3, 0),
            ),
            Keys("u", "undid: 1 started", (2, 1)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 2)),
            Hold(None),
            Write("Old\n\n\nGamma\n"),
            Read,
            Keys("u", BETA_BACK, (1, 2)),
            Keys("p", "moved 1 task; relinked 2, 4", (2, 0)),
        ],
        ["Old\n\nBeta dep:a\nAlpha id:a\nGamma dep:a\n", ""],
    ),
    // An undo that stopped and was finished, redone and stopped again on a
    // dependent another program put in anew: that it was lost stays so.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone(""),
            Read,
            Write("Old\n\n\n"),
            Read,
            Write("Old\n\nBeta\nNew\n"),
            Read,
            Keys(
                "<C-r>",
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since; redid: 2 done: Beta; archived to done.txt; \
                 hides at the next key or in 2 seconds",
                (2, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("Old\n\n\nNew\n"),
            Read,
            Keys("u", BETA_BACK, (1, 1)),
            Keys(
                "p",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
                (2, 0),
            ),
        ],
        ["Old\n\nBeta\nAlpha id:a\nNew\n", ""],
    ),
    // The same over a step kept half undone, which a reading may show whole.
    (
        "First\nOld\nAlpha id:a\nBeta dep:a\n",
        &[
            Keys(
                "x",
                "1 done: First; archived to done.txt; hides at the next key \
                 or in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("First\nOld\nAlpha id:a\nBeta dep:a\nNew\n"),
            Keys(
                "jjdd",
                "did not finish the write that stopped: todo.txt changed \
                 since; 3 deleted; unblocked 3",
                (2, 0),
            ),
            Keys(
                "x",
                "3 done: Beta; archived to done.txt; hides at the next key \
                 or in 2 seconds",
                (3, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            Hold(None),
            WriteDone("x 2026-09-29 First\n"),
            Read,
            Write("First\nOld\n\n\nNew\n"),
            Read,
            Write("First\nOld\n\nBeta\nNew\nX\n"),
            Read,
            Keys(
                "<C-r>",
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since; redid: 3 done: Beta; archived to done.txt; \
                 hides at the next key or in 2 seconds",
                (3, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            Hold(None),
            Write("First\nOld\n\n\nNew\nX\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 3 done: Beta",
                (2, 1),
            ),
            Keys(
                "p",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
                (3, 0),
            ),
        ],
        [
            "First\nOld\n\nBeta\nAlpha id:a\nNew\nX\n",
            "x 2026-09-29 First\n",
        ],
    ),
    // The links of a yank go back with the step: its undo gives the
    // dependent its link again.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("Old\n\n\n"),
            Read,
            Keys("u", BETA_BACK, (1, 1)),
            Keys("ggP", "moved 1 task; relinked 3", (2, 0)),
        ],
        ["Alpha id:a\nOld\n\nBeta dep:a\n", ""],
    ),
    // With a line another program added, which the key is the first to read.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("Newer\nOld\n\n\n"),
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 3 done: Beta",
                (1, 1),
            ),
            Keys("p", "moved 1 task; relinked 3", (2, 0)),
        ],
        ["Newer\nOld\n\nBeta dep:a\nAlpha id:a\n", ""],
    ),
    // Through a paste between, and its undo.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("Old\n\n\n"),
            Read,
            Keys(
                "p",
                "did not finish the write that stopped: todo.txt changed \
                 since; moved 1 task; a dependent of a is gone",
                (3, 0),
            ),
            Keys("u", "undid: moved 1 task", (2, 1)),
            Keys("u", "undid: 2 done: Beta", (1, 2)),
            Keys("p", "moved 1 task; relinked 2", (2, 0)),
        ],
        ["Old\n\nBeta dep:a\nAlpha id:a\n", ""],
    ),
    // One dependent in the archive, the other in the list all along.
    (
        "Alpha id:a\nx 2026-09-01 Beta dep:a\nGamma dep:a\n",
        &[
            Keys("dd", "1 deleted; unblocked 1, 2", (1, 0)),
            Keys(
                ":archive<CR>",
                "archived 1 task to done.txt; removed 1 blank line; hides at \
                 the next key or in 2 seconds",
                (2, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("\nGamma\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: archived 1 task to done.txt; removed 1 blank \
                 line",
                (1, 1),
            ),
            Keys("p", "moved 1 task; relinked 1, 3", (2, 0)),
        ],
        ["x 2026-09-01 Beta dep:a\nAlpha id:a\n\nGamma dep:a\n", ""],
    ),
    // A redo given up, the done file as it was before it.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-01 Other\n"),
            Read,
            Keys("u", "nothing to undo", (0, 1)),
            Keys("<C-r>", DONE_GIVEN_UP, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
        ],
        ["A\nB\n", "x 2026-09-01 Other\n"],
    ),
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-29 A\nx 2026-09-01 New\n"),
            Read,
            Keys("<C-r>", "nothing to redo", (1, 0)),
        ],
        ["A\nB\n", "x 2026-09-29 A\nx 2026-09-01 New\n"],
    ),
    // Tried again first, though its step is the later one.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone(TWO_DONE),
            Keys("u", A_NOT_B, (0, 2)),
            Write("A\n\nC\n"),
            Keys("u", "undid: 2 done: B", (0, 2)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 1)),
            Hold(None),
            WriteDone("\n\nx 2026-09-01 Z\n"),
            Keys(
                "<C-r>",
                "did not finish the write that stopped: done.txt changed \
                 since; redid: 2 done: B; archived to done.txt; hides at the \
                 next key or in 2 seconds",
                (1, 1),
            ),
            Keys("<C-r>", REDONE, (2, 0)),
        ],
        ["\n\nC\n", TWO_DONE],
    ),
    // Two given up, in one reading or in two: the last undone is redone first.
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Keys("u", "undid: 2 done: B", (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 1)),
            Write("A\nB\nC\nN\n"),
            Keys("<C-r>", REDO_HELD_TOO, (2, 0)),
            Hold(None),
            WriteDone("x 2026-09-29 B\n"),
            Read,
            WriteDone(""),
            Keys("<C-r>", DONE_GIVEN_UP, (1, 1)),
            Keys("<C-r>", B_REDONE, (2, 0)),
        ],
        ["\n\nC\nN\n", "x 2026-09-29 A\nx 2026-09-29 B\n"],
    ),
    (
        "A\nB\nC\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Keys("u", "undid: 2 done: B", (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 1)),
            Write("A\nB\nC\nN\n"),
            Keys("<C-r>", REDO_HELD_TOO, (2, 0)),
            Hold(None),
            WriteDone(""),
            Keys("<C-r>", DONE_GIVEN_UP, (1, 1)),
            Keys("<C-r>", B_REDONE, (2, 0)),
        ],
        ["\n\nC\nN\n", "x 2026-09-29 A\nx 2026-09-29 B\n"],
    ),
    // An older step redone over a paste that stands: what the paste gave stays
    // its own through the next paste, so a link taken off by hand stays off.
    (
        "2026-09-29 A id:a\nB dep:a\nC\n",
        &[
            Keys("Gxggdd", "1 deleted; unblocked 1", (2, 0)),
            Keys(
                "Go2026-09-29 A id:a<CR><Esc>p",
                "pasted 1 task; relinked 1",
                (4, 0),
            ),
            Keys("uuuu", "undid: 3 done: C", (0, 4)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 3)),
            Hold(None),
            Write("2026-09-29 A id:a\nB dep:a\nC\nN\n"),
            Keys(
                "<C-r><C-r><C-r>",
                "redid: pasted 1 task; relinked 1",
                (4, 0),
            ),
            WriteDone(""),
            Keys(
                "<C-r>",
                "redid: 4 done: C; archived to done.txt; hides at the next \
                 key or in 2 seconds",
                (4, 0),
            ),
            Keys("Gkyy", "yanked 1 task", (4, 0)),
            Keys("p", "pasted 1 task", (5, 0)),
            Keys("uuuuu", "undid: 1 deleted; unblocked 2", (0, 5)),
            Keys("ggjA<BS><BS><BS><BS><BS><BS><CR>", "2 B", (1, 0)),
            Keys("ggP", "moved 1 task", (2, 0)),
        ],
        ["2026-09-29 A id:t001\n2026-09-29 A id:a\nB\nC\nN\n", ""],
    ),
    // The step as it was written: it added its line to a done file that its
    // undo found longer, and took a last line with no newline.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            WriteDone("x 2026-09-29 A\nx 2026-09-01 New\n"),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            WriteDone("x 2026-09-29 A\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since; undid: 1 done: A",
                (0, 1),
            ),
        ],
        ["A\nB\n", ""],
    ),
    (
        "B\nA",
        &[
            Keys(
                "jx",
                "2 done: A; archived to done.txt; hides at the next \
                key or in 2 seconds",
                (1, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("B\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 2 done: A",
                (0, 1),
            ),
        ],
        ["B\nA", ""],
    ),
    // The last line end is as before the step, not as the undo found it.
    (
        "Alpha\nB\n",
        &[
            Keys(
                "x",
                "1 done: Alpha; archived to done.txt; hides at the next key \
                 or in 2 seconds",
                (1, 0),
            ),
            Write("\nB"),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            WriteDone("x 2026-09-29 Alpha\nx 2026-09-01 New\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since; undid: 1 done: Alpha",
                (0, 1),
            ),
        ],
        ["Alpha\nB\n", "\nx 2026-09-01 New\n"],
    ),
    // The undo found a line fewer than the step left, and only the other
    // file has no last line end.
    (
        "A\n",
        &[
            WriteDone("x 2026-09-01 Z"),
            Read,
            Keys("x", DONE, (1, 0)),
            Write(""),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 1 done: A",
                (0, 1),
            ),
        ],
        ["A\n", "x 2026-09-01 Z"],
    ),
    // A line goes back with its own line end, and what ends its text: it is
    // the line that went, so it is back at once, and once more when the
    // undo is given up.
    (
        "L\nA\nA\r\r\n",
        &[
            Keys(
                "jjx",
                "3 done: A\r; archived to done.txt; hides at the next key or \
                 in 2 seconds",
                (1, 0),
            ),
            Write("L\nA\r\r\n"),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("L\nA\n"),
            Read,
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 3 done: A\r",
                (0, 1),
            ),
        ],
        ["L\nA\nA\r\r\n", ""],
    ),
    // It is not back where its line is in no file.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Write("\nB\nNew\n"),
            Read,
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("\nB\n"),
            WriteDone("x 2026-09-01 Other\n"),
            Read,
            Keys("u", "nothing to undo", (0, 1)),
        ],
        ["\nB\n", "x 2026-09-01 Other\n"],
    ),
    // One finished is a step like any other, whatever undoes it outside.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            Keys(
                "jt",
                "finished the write that stopped: todo.txt; 1 started",
                (2, 0),
            ),
            Write("A\nB\n"),
            WriteDone(""),
            Read,
            Keys("<C-r>", "nothing to redo", (2, 0)),
        ],
        ["A\nB\n", ""],
    ),
    // A new write while an undo is stopped ends that undo and not its step,
    // which stands in one file only: once the files show it whole again, the
    // undo of it is back, and gives the yank its link.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("New\nOld\n\nBeta\n"),
            Keys(
                "Gp",
                "did not finish the write that stopped: todo.txt changed \
                 since; moved 1 task; relinked 3",
                (3, 0),
            ),
            Keys("u", "undid: moved 1 task; relinked 3", (2, 1)),
            Write("Old\n\n\n"),
            Keys("u", "undid: 2 done: Beta", (1, 2)),
            Keys("Gp", "moved 1 task; relinked 2", (2, 0)),
        ],
        ["Old\n\nBeta dep:a\nAlpha id:a\n", ""],
    ),
    // Whole in the list, `p` needs no undo of it: the dependent is out. With
    // no line of it in the done file either, it is one that changed.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("New\nOld\n\nBeta\n"),
            Keys("ggt", B_STARTED, (3, 0)),
            Write("New\nOld\n\nZeta\n"),
            Read,
            Keys("Gp", "moved 1 task; a dependent of a is gone", (4, 0)),
        ],
        ["New\nOld\n\nZeta\nAlpha id:a\n", "x 2026-09-29 Beta\n"],
    ),
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("New\nOld\n\nBeta\n"),
            Keys("ggt", B_STARTED, (3, 0)),
            Write("New\nOld\n\nZeta\n"),
            WriteDone(""),
            Read,
            Keys(
                "Gp",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
                (4, 0),
            ),
        ],
        ["New\nOld\n\nZeta\nAlpha id:a\n", ""],
    ),
    // So it is where the undo of a later step stopped and was finished.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("New\nOld\n\nBeta\n"),
            Keys(
                "ggx",
                "did not finish the write that stopped: todo.txt changed \
                 since; 1 done: Old; archived to done.txt as 2; hides at \
                 the next key or in 2 seconds",
                (3, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            Hold(None),
            WriteDone("x 2026-09-29 Beta\n"),
            Read,
            Write("New\nOld\n\nGamma\n"),
            Read,
            Keys(
                "Gp",
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since; moved 1 task; a dependent of a is gone",
                (3, 0),
            ),
        ],
        ["New\nOld\n\nGamma\nAlpha id:a\n", "x 2026-09-29 Beta\n"],
    ),
    // Two undos that stopped, one after the other: the later step first.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("x", B_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Write("\nB\nN\n"),
            Keys(
                "u",
                "todo.txt was written, done.txt was not; held — the next \
                 write finishes it; did not finish the write that stopped: \
                 todo.txt changed since",
                (0, 2),
            ),
            Hold(None),
            Write("A\nB\nN\nM\n"),
            Keys(
                "Gt",
                "did not finish the write that stopped: todo.txt changed \
                 since; 3 started",
                (3, 0),
            ),
            Write("\n\nN started:2026-09-29T0900Z\nM\n"),
            Keys("u", "undid: 1 started", (2, 1)),
            Keys("u", "undid: 1 done: B", (1, 2)),
            Keys("u", "undid: 1 done: A", (0, 3)),
        ],
        ["A\nB\nN\nM\n", ""],
    ),
    // Whole in a reading and not at the key: still half undone.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("A\nB\nN\n"),
            Keys("2Gt", B_STARTED, (2, 0)),
            Keys("u", "undid: 2 started", (1, 1)),
            Write("\nB\n"),
            Read,
            Write("A\nB\n"),
            Read,
            Keys("u", CANNOT, (0, 1)),
        ],
        ["A\nB\n", "x 2026-09-29 A\n"],
    ),
    // Never whole again, it is refused: undone, `A` would stand there twice.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("A\nB\nN\n"),
            Keys("2Gt", B_STARTED, (2, 0)),
            Keys("u", "undid: 2 started", (1, 1)),
            Keys("u", CANNOT, (0, 1)),
        ],
        ["A\nB\nN\n", "x 2026-09-29 A\n"],
    ),
    // So with a dependent that its undo put back, which stays in the list.
    (
        TEXT,
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys("jx", BETA_DONE, (2, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("New\nOld\n\nBeta\n"),
            Keys("ggt", B_STARTED, (3, 0)),
            Keys("u", "undid: 2 started", (2, 1)),
            Keys("u", CANNOT, (1, 1)),
            Keys("Gp", "moved 1 task; relinked 3", (2, 0)),
        ],
        [
            "New\nOld\n\nBeta dep:a\nAlpha id:a\n",
            "x 2026-09-29 Beta\n",
        ],
    ),
    // Whole again under the new write, both are undone and redone in turn.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (0, 1)),
            Hold(None),
            Write("A\nB\nN\n"),
            Keys("2Gt", B_STARTED, (2, 0)),
            Write("\nB started:2026-09-29T0900Z\nN\n"),
            Keys("u", "undid: 1 started", (1, 1)),
            Keys("u", "undid: 1 done: A", (0, 2)),
            Keys("<C-r>", REDONE, (1, 1)),
            Keys("<C-r>", "redid: 2 started", (2, 0)),
        ],
        ["\nB started:2026-09-29T0900Z\nN\n", "x 2026-09-29 A\n"],
    ),
    // A step whose redo stopped is not to be redone after a new write, nor
    // when a later undo stops.
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-29 A\nx 2026-09-01 New\n"),
            Keys(
                "2Gt",
                "did not finish the write that stopped: done.txt changed \
                 since; 2 started",
                (2, 0),
            ),
            WriteDone(""),
            Keys("u", "undid: 2 started", (1, 1)),
            Keys("u", CANNOT, (0, 1)),
            Keys("<C-r>", "redid: 2 started", (1, 0)),
            Keys("<C-r>", "nothing to redo", (1, 0)),
        ],
        ["A\nB started:2026-09-29T0900Z\n", ""],
    ),
    (
        "A\nB\n",
        &[
            Keys("x", DONE, (1, 0)),
            Keys("u", "undid: 1 done: A", (0, 1)),
            Hold(Some(&Held("todo.txt"))),
            Keys("<C-r>", TODO_HELD, (1, 0)),
            Hold(None),
            WriteDone("x 2026-09-29 A\nx 2026-09-01 New\n"),
            Keys(
                "2Gx",
                "did not finish the write that stopped: done.txt changed \
                 since; 2 done: B; archived to done.txt; hides at the next \
                 key or in 2 seconds",
                (2, 0),
            ),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (1, 1)),
            Hold(None),
            Write("A\n\n"),
            WriteDone("x 2026-09-29 B\n"),
            Read,
            Keys("<C-r>", "nothing to redo", (2, 0)),
        ],
        ["A\n\n", "x 2026-09-29 B\n"],
    ),
    // The dependent that such a redo put back stays in the list.
    (
        "Old\nAlpha id:a\n",
        &[
            WriteDone("x 2026-09-01 Beta dep:a\n"),
            Read,
            Keys(":set hidden_tasks=<CR>Gx", "3 reopened as 3", (1, 0)),
            Keys("kdd", "2 deleted; unblocked 2", (2, 0)),
            Keys("u", "undid: 2 deleted; unblocked 3", (1, 1)),
            Keys("u", "undid: 3 reopened as 3", (0, 2)),
            Hold(Some(&Held("done.txt"))),
            Keys("<C-r>", UNDO_HELD, (1, 1)),
            Hold(None),
            WriteDone("x 2026-09-01 Beta dep:a\nx 2026-09-01 New\n"),
            Keys(
                "ggt",
                "did not finish the write that stopped: done.txt changed \
                 since; 1 started",
                (2, 0),
            ),
        ],
        [
            "Old started:2026-09-29T0900Z\nAlpha id:a\nBeta dep:a\n",
            "x 2026-09-01 Beta dep:a\nx 2026-09-01 New\n",
        ],
    ),
    // An undo of another step between: the one given up is still known.
    (
        "Old\nAlpha id:a\nBeta dep:a\nGamma\n",
        &[
            Keys("jdd", "2 deleted; unblocked 2", (1, 0)),
            Keys(
                ":done 3<CR>",
                "3 done: Gamma; archived to done.txt; hides at the next key \
                 or in 2 seconds",
                (2, 0),
            ),
            Keys(":done 2<CR>", BETA_DONE, (3, 0)),
            Hold(Some(&Held("done.txt"))),
            Keys("u", UNDO_HELD, (2, 1)),
            Hold(None),
            Write("Old\n\nBeta\n\nNew\n"),
            Keys(
                "u",
                "did not finish the write that stopped: todo.txt changed \
                 since; undid: 3 done: Gamma",
                (1, 2),
            ),
            Write("Old\n\n\nGamma\nNew\n"),
            Keys("u", "undid: 2 done: Beta", (1, 2)),
            Keys("p", "moved 1 task; relinked 2", (2, 0)),
        ],
        ["Old\n\nBeta dep:a\nAlpha id:a\nGamma\nNew\n", "\n"],
    ),
];

/// An undo of `x` that stopped after a cut, between two edits of the todo
/// file from outside: the list, the keys of that `x`, the file as the first
/// edit leaves it and as the second does, which gives the undo up; what the
/// next `u` and a paste of the cut then say, and the file they leave.
pub(super) type GivenUp = (
    &'static str,
    &'static str,
    [&'static str; 2],
    [&'static str; 2],
    &'static str,
);

const BOTH: &str = "Old\nAlpha id:a\nBeta dep:a\nGamma dep:a\n";
const THIRD_BACK: &str = "did not finish the write that stopped: todo.txt \
    changed since; undid: 3 done: Beta";
const TWINS: &str = "Old\nAlpha id:a\nBeta dep:a\nBeta\n";
const RELINKED: &str = "moved 1 task; relinked 2";

pub(super) const GIVEN_UP: &[GivenUp] = &[
    // A line added, which goes again or stays.
    (
        TEXT,
        "x",
        ["New\nOld\n\nBeta\n", "Old\n\n\n"],
        [BETA_BACK, RELINKED],
        "Old\n\nBeta dep:a\nAlpha id:a\n",
    ),
    (
        TEXT,
        "x",
        ["Newer\nOld\n\nBeta\n", "Newer\nOld\n\n\n"],
        [THIRD_BACK, "moved 1 task; relinked 3"],
        "Newer\nOld\n\nBeta dep:a\nAlpha id:a\n",
    ),
    // The line above taken out.
    (
        TEXT,
        "x",
        ["\nBeta\n", "\n\n"],
        [
            "did not finish the write that stopped: todo.txt changed since; \
             undid: 1 done: Beta",
            "moved 1 task; relinked 1",
        ],
        "\nBeta dep:a\nAlpha id:a\n",
    ),
    // Two dependents, one of them moved.
    (
        BOTH,
        "Vjx<Esc>",
        ["Old\n\nGamma\nBeta\n", "Old\n\n\n\n"],
        [
            "did not finish the write that stopped: todo.txt changed since; \
             undid: 2 tasks changed",
            "moved 1 task; relinked 2, 4",
        ],
        "Old\n\nBeta dep:a\nAlpha id:a\nGamma dep:a\n",
    ),
    // One done, and the other moved: only that one is not known again.
    (
        BOTH,
        "x",
        ["Gamma\nOld\n\nBeta\n", "Gamma\nOld\n\n\n"],
        [
            THIRD_BACK,
            "moved 1 task; relinked 3; a dependent of a changed since; dep:a \
             not restored",
        ],
        "Gamma\nOld\nBeta dep:a\nAlpha id:a\n\n\n",
    ),
    // Its text changed, the line gone, and a twin of it.
    (
        TEXT,
        "x",
        ["Old\n\nBeta z\n", "Old\n\n\n"],
        [BETA_BACK, RELINKED],
        "Old\n\nBeta dep:a\nAlpha id:a\n",
    ),
    (
        TEXT,
        "x",
        ["Old\n\n", "Old\n\n\n"],
        [BETA_BACK, RELINKED],
        "Old\n\nBeta dep:a\nAlpha id:a\n",
    ),
    (
        TEXT,
        "x",
        ["Beta\nOld\n\nBeta\n", "Old\n\n\n"],
        [BETA_BACK, RELINKED],
        "Old\n\nBeta dep:a\nAlpha id:a\n",
    ),
    // A twin that stays may be the line of the undo, so nothing is written.
    (
        TEXT,
        "x",
        ["Beta\nOld\n\nBeta\n", "Beta\nOld\n\n\n"],
        [
            "can't undo: the list changed — look again; p pastes the lost \
             text, if any; did not finish the write that stopped: todo.txt \
             changed since",
            "moved 1 task; a dependent of a changed since; dep:a not restored",
        ],
        "Beta\nOld\nAlpha id:a\n\n\n",
    ),
    // One that was there before the undo is not its line, wherever it stands.
    (
        TWINS,
        "x",
        ["New\nOld\n\nBeta\nBeta\n", "Old\n\n\nBeta\n"],
        [BETA_BACK, RELINKED],
        "Old\n\nBeta dep:a\nAlpha id:a\nBeta\n",
    ),
    (
        TWINS,
        "x",
        ["New\nOld\n\nBeta\nBeta\n", "Old\n\nBeta\n\n"],
        [THIRD_BACK, "moved 1 task; relinked 3"],
        "Old\n\nBeta\nBeta dep:a\nAlpha id:a\n",
    ),
    // The twin moved, and no blank line left.
    (
        TWINS,
        "x",
        ["New\nOld\n\nBeta\nBeta\n", "Beta\nOld\n"],
        [THIRD_BACK, "moved 1 task; relinked 3"],
        "Beta\nOld\nBeta dep:a\nAlpha id:a\n",
    ),
    // Two other tasks swapped.
    (
        "Old\nAlpha id:a\nBeta dep:a\nGamma\n",
        "x",
        ["Gamma\n\nBeta\nOld\n", "Gamma\n\n\nOld\n"],
        [THIRD_BACK, "moved 1 task; relinked 3"],
        "Gamma\n\n\nOld\nBeta dep:a\nAlpha id:a\n",
    ),
];

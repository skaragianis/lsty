//! What an undo or a redo names of a task it removed.

use std::fs;

use lsty_core::clip::Pasteboard;

use crate::{
    deps::Deps,
    messages::Tone,
    model::Model,
    test_util::{Board, alone, deps, keys, reload, started, workdir},
    yank::{owed::SOUGHT, texts::FEW},
};

/// A press of keys and the message after them; what another writer does to
/// todo.txt: leaves this text in it, or adds this line to it; another text on
/// the clipboard, or the one it holds; or a `p` that leaves this text.
enum Step {
    Keys(&'static str),
    Says(&'static str),
    Outside(&'static str),
    /// `Outside`, which the watch then shows.
    Shown(&'static str),
    Append(&'static str),
    Copies(&'static str),
    Holds(&'static str),
    Pastes(&'static str),
}
use Step::{Append, Copies, Holds, Keys, Outside, Pastes, Says, Shown};

/// A todo.txt, what is done to it, and the message after its last keys.
type Row<'a> = (&'a str, &'a [Step], &'a str);

const WAITING: &str = "C dep:b started:2026-09-29T0800Z\nB\n";

/// A task claimed by agent2 and two it can wait for; then the first done.
const CLAIMED: &str =
    "P id:p\nQ id:q\nG started:2026-09-29T0800Z owner:agent2\n";
const DONE_P: &str =
    "x 2026-09-29 P id:p\nQ id:q\nG started:2026-09-29T0800Z owner:agent2\n";

/// A removed task is named by its id only where the list read finds it by
/// that id at each undo or redo: another line may have taken the id since,
/// and stand on its line, or have let it go again.
const ROWS: [Row<'_>; 9] = [
    (
        "A id:b\nB\n",
        &[
            Keys("dd:archive<CR>u"),
            Outside("A id:b\nB id:b\n"),
            Keys("/zzz<CR><C-r>"),
        ],
        "redid: line 1 deleted",
    ),
    (
        "A id:b\nB\n",
        &[
            Keys("dd:archive<CR>u"),
            Outside("A id:b\nB\n"),
            Keys("/zzz<CR><C-r>"),
        ],
        "redid: id:b deleted",
    ),
    // the redo of an add names the first line of an id two lines share
    (
        WAITING,
        &[
            Keys("OA id:b<CR>"),
            Append("T id:b\n"),
            Keys("u"),
            Keys("<C-r>"),
        ],
        "redid: 1 added as id:b: A; 2 stopped: waits for 1; \
             id:b is on 2 lines of todo.txt",
    ),
    // the id that came back to a line and went again
    (
        "A id:b\nB\n",
        &[
            Keys("ddu"),
            Outside("A id:b\nB id:b\n"),
            Keys("<C-r>"),
            Outside("B\n"),
            Keys("u/zzz<CR><C-r>"),
        ],
        "redid: id:b deleted",
    ),
    (
        "B\n",
        &[
            Keys("oA id:b<CR>"),
            Append("T id:b\n"),
            Keys("/zzz<CR>u"),
            Outside("B\n"),
            Keys("<C-r>/zzz<CR>u"),
        ],
        "undid: id:b added as id:b: A",
    ),
    // an id that finds no single task is said once, however many tasks the
    // step linked to it
    (
        "P id:p\nQ\nR\nS\n",
        &[
            Keys(":dep 2 3 4 on 1<CR>u"),
            Append("T id:p\n"),
            Keys("<C-r>"),
        ],
        "redid: id:p is on 2 lines of todo.txt",
    ),
    (
        "P id:p\nQ\nR\nS\n",
        &[
            Keys(":dep 2 3 4 on 1<CR>u"),
            Outside("Q\nR\nS\n"),
            Keys("<C-r>"),
        ],
        "redid: no task id:p",
    ),
    // a stop names only the blockers still open
    (
        CLAIMED,
        &[Keys(":dep 3 on 1<CR>u"), Outside(DONE_P), Keys("<C-r>")],
        "redid: 3 now waits for 1; 3 stopped (was claimed by agent2)",
    ),
    (
        CLAIMED,
        &[Keys(":dep 3 on 1 2<CR>u"), Outside(DONE_P), Keys("<C-r>")],
        "redid: 3 now waits for 1; 3 now waits for 2; \
             3 stopped: waits for 2 (was claimed by agent2)",
    ),
];

/// Lists whose other writer writes a wait the other way round after the
/// keys took one off or on.
const LOOPED: &str = "A id:a dep:b\nB id:b\nC\n";
const LOOPED_NOW: Step = Outside("A id:a\nB id:b dep:a\n(D) C\n");
const UNDEP: Step = Keys("G<C-a>:undep 1 on 2<CR>");
const PAIR: &str = "A id:a\nB id:b\n";
const PAIR_NOW: Step = Outside("A id:a\nB id:b dep:a\n");
const DEP: Step = Keys(":dep 1 on 2<CR>u");

/// A list another writer left on a loop.
const ON_LOOP: &str = "A id:a dep:b\nB id:b dep:a\nC id:c\n";
/// Both ids of two cut tasks, taken by another writer.
const RETAKEN: Step = Outside("X id:a\nB id:b\nY id:c\n");
const CUTS: Step = Keys("ddGdd");
/// Both texts of two replaced tasks, changed by another writer.
const RETOLD: Step = Outside("Now id:a\nB id:b\nNow id:c\n");
const REPLACES: Step = Keys(":replace 1 New<CR>:replace 3 New<CR>");

const CANNOT: &str = "can't undo: the list changed — look again";
/// What is said while a dropped step may have held a text no line has.
const OWES: &str = "; p pastes the lost text, if any";
const LOST: &str = "can't undo: the list changed — look again; p pastes the \
    lost text, if any";
const REDO_LOST: &str = "can't redo: the list changed — look again; p \
    pastes the lost text, if any";
const LOOP_LOST: &str = "can't undo: 1 → 2 → 1 would be a dependency cycle; \
    p pastes the lost text, if any";
const LINE_LOOP_LOST: &str = "can't undo: line 1 → 1 → line 1 would be a \
    dependency cycle; p pastes the lost text, if any";

/// An undo or a redo that is refused for good drops its step: the key again
/// takes the next one, and what only the step still held is what `p` pastes.
const REFUSED: [Row<'_>; 109] = [
    (
        LOOPED,
        &[UNDEP, LOOPED_NOW, Keys("u")],
        "can't undo: 1 → 2 → 1 would be a dependency cycle",
    ),
    (
        LOOPED,
        &[UNDEP, LOOPED_NOW, Keys("uu")],
        "undid: 3 prioritized (D)",
    ),
    (
        PAIR,
        &[DEP, PAIR_NOW, Keys("<C-r>")],
        "can't redo: 1 → 2 → 1 would be a dependency cycle",
    ),
    (
        PAIR,
        &[DEP, PAIR_NOW, Keys("<C-r><C-r>")],
        "nothing to redo",
    ),
    // the text a replace wrote over
    (
        ON_LOOP,
        &[
            Keys(":replace 1 New<CR>u"),
            Pastes(
                "New id:a\n2026-09-29 A dep:b id:t001\nB id:b dep:a\nC id:c\n",
            ),
        ],
        LOOP_LOST,
    ),
    // which is there again
    (
        "A id:a\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("A id:a\n"),
            Keys("u"),
            Says(LOST),
            Keys("p"),
        ],
        "nothing to paste",
    ),
    // the last yank, with another text on the clipboard: pasted only when
    // the step held it
    (
        ON_LOOP,
        &[
            Keys("Gyy"),
            Keys("ggddu"),
            Pastes("\nB id:b\nA id:a dep:b\nC id:c\n"),
        ],
        LINE_LOOP_LOST,
    ),
    (
        "A id:a\nB id:b\nC id:c\n",
        &[
            Keys("yy"),
            Keys("jddG<C-a>"),
            Outside("A id:a\n\n(B) C id:c\n"),
            Keys("u"),
        ],
        CANNOT,
    ),
    // a cut that is not the last yank; then one that is, which `P` puts
    // back without the link that closed the loop
    (
        ON_LOOP,
        &[
            Keys("ddGddu:undo<CR>"),
            Pastes("\nB id:b\nC id:c\nA id:a dep:b\n"),
        ],
        LINE_LOOP_LOST,
    ),
    (
        ON_LOOP,
        &[Keys("dd"), Keys("u"), Says(LINE_LOOP_LOST), Keys("P")],
        "moved 1 task; 2 → 1 → 2 would be a dependency cycle; dep:a not \
         restored",
    ),
    // the second drop keeps what the first did, in the order dropped, and
    // says so of a step that lost no text too
    (
        "A id:a\nB id:b\nC id:c\n",
        &[
            REPLACES,
            RETOLD,
            Keys("uu"),
            Pastes(
                "Now id:a\n2026-09-29 C id:t001\n2026-09-29 A id:t002\n\
                 B id:b\nNow id:c\n",
            ),
        ],
        LOST,
    ),
    (
        "A id:a\nB id:b\nC id:c\n",
        &[
            Keys(":start 2<CR>:replace 1 New<CR>"),
            Outside("Now id:a\nNow id:b\nC id:c\n"),
            Keys("u"),
            Shown("Now id:a\nNow id:b\nC z\n"),
            Keys("u"),
            Says(LOST),
            Keys("P"),
        ],
        "pasted 1 task",
    ),
    // it is the text of no line at the drop, whatever the list is at the `p`
    (
        "A id:a\nB\nC dep:a\nD\n",
        &[
            Keys("ggVj:append q<CR>"),
            Outside("C z\nD\n"),
            Keys("u"),
            Shown("C z\nB\nD\n"),
            Pastes("C z\nA id:a\n2026-09-29 B id:t001\nB\nD\n"),
        ],
        LOST,
    ),
    (
        "A\nB\nD\n",
        &[
            Keys("yyVj:append q<CR>"),
            Outside("A\nD\n"),
            Keys("u"),
            Shown("D\n"),
            Pastes("D\nB\n"),
        ],
        LOST,
    ),
    // each step on the list it was dropped on: `B` stood at the first drop
    (
        "A id:a\nB id:b\n",
        &[
            Keys(":replace 1 New<CR>:replace 2 New<CR>"),
            Shown("Now id:a\nB id:b\n"),
            Keys("u"),
            Shown("Now id:a\n"),
            Keys("u"),
            Shown("Now id:a\nZ\n"),
            Pastes("Now id:a\n2026-09-29 A id:t001\nZ\n"),
        ],
        LOST,
    ),
    // so is a task the person yanked: `D` stood at the drop
    (
        "A id:a\nD\n",
        &[
            Keys("Gyy:replace 1 New<CR>"),
            Shown("Now\nD\n"),
            Keys("u"),
            Shown("Now\n"),
            Pastes("Now\nA id:a\n"),
        ],
        LOST,
    ),
    // a drop that adds nothing to the yank takes nothing from it, though
    // another program copied something before the first
    (
        "A\nA\nB\nC\n",
        &[
            Keys(":replace 1 New<CR>jVj:append foo<CR>"),
            Copies("Other"),
            Shown("Now\nC\n"),
            Keys("u"),
            Shown("Now\nB\nC\n"),
            Keys("u"),
            Shown("Now\nB\nC z\n"),
            Pastes("Now\nA\n2026-09-29 B id:t001\nB\nC z\n"),
        ],
        LOST,
    ),
    // the dependents that a later delete of a lost line took the link off
    // go with it, once the step that held it is the one settled
    (
        "A id:a\nB id:b\nC dep:b\nD\n",
        &[
            Keys(":replace 2 New<CR>:replace 1 New<CR>"),
            Shown("Now\nNew\nC\nD\n"),
            Keys("uu"),
            Shown("Now\nB id:b\nC dep:b\nD\n"),
            Keys(":del 2<CR>"),
            Pastes("Now\nA id:a\nB id:b\n\nC dep:b\nD\n"),
        ],
        "2 deleted; unblocked 2",
    ),
    // but with no other line, when the step did not lose that one
    (
        "A id:a\nB id:b\nC dep:b\nD\n",
        &[
            Keys("ggVj:append q<CR>"),
            Shown("Now\nB id:b\nC dep:b\nD\n"),
            Keys("u"),
            Keys(":del 2<CR>"),
            Pastes("Now\nA id:a\n\nC\nD\n"),
        ],
        "2 deleted; unblocked 2",
    ),
    // and are let go: a later step that gives the yank that line has none
    (
        "B id:b\nC dep:b\nD\n",
        &[
            Keys("Gyy"),
            Keys("ggV:append q<CR>"),
            Shown("B id:b\nC dep:b\nD\n"),
            Keys("u"),
            Keys(":del 1<CR>"),
            Copies("X"),
            Pastes("\nC\n2026-09-29 X id:t001\nD\n"),
            Shown("B id:b\nC\nD\n"),
            Keys("ggV:append q<CR>"),
            Shown("Other\nC\nD\n"),
            Keys("u"),
            Keys("p"),
        ],
        "moved 1 task",
    ),
    // of lines alike that the step lost, with the first
    (
        "B id:b\nA id:a\nB id:b\nC dep:b\nD dep:a\n",
        &[
            Keys("ggVjj:append q<CR>"),
            Shown("Now\nNow\nNow\nC dep:b\nD dep:a\n"),
            Keys("u"),
            Shown("B id:b\nA id:a\nB id:b\nC dep:b\nD dep:a\n"),
            Keys("ggVjj:del<CR>"),
            Shown("\n\n\nC z\nD z\n"),
            Keys("p"),
        ],
        "pasted 3 tasks (2 tasks moved); a dependent of b changed since; \
         dep:b not restored; a dependent of a changed since; dep:a not \
         restored",
    ),
    // of texts that differ only at their end
    (
        "A task whose words run on to line 1\n\
         A task whose words run on to line 2\n\
         A task whose words run on to line 3\n",
        &[
            Keys("Vjj:append q<CR>"),
            Outside(
                "A task whose words run on to line 3\n\
                 A task whose words run on to line 1\n",
            ),
            Keys("u"),
            Outside("D\n"),
            Pastes("D\nA task whose words run on to line 2\n"),
        ],
        LOST,
    ),
    // the drop leaves the clipboard alone; the `p` fills it, whatever another
    // program copied before or since
    (
        "A id:a\nB id:b\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("Now\nB id:b\n"),
            Copies("Before"),
            Keys("u"),
            Holds("Before"),
            Copies("Other"),
            Pastes("Now\nA id:a\nB id:b\n"),
            Holds("A id:a"),
        ],
        LOST,
    ),
    // of two yanked, the one lost, with the links a delete made since cut
    (
        "A id:a\nB\nH dep:a\nI dep:a\nD\n",
        &[
            Keys("gg2yy"),
            Keys(":append 1 w<CR>"),
            Outside("A w q id:a\nB\nH dep:a\nI dep:a\nD\n"),
            Keys("u"),
            Holds("A id:a\nB"),
            Keys(":del 1<CR>"),
            Copies("other"),
            Keys("G"),
            Pastes("\nB\nH dep:a\nI dep:a\nD\nA id:a\n"),
            Holds("A id:a"),
            // what the paste said
            Keys(""),
        ],
        "moved 1 task; relinked 2, 3",
    ),
    // and with them once the undo of that delete is refused for a loop that
    // is broken since
    (
        "A id:a dep:b\nB id:b\nC dep:a\nD\n",
        &[
            Keys("gg2yy:append 1 w<CR>"),
            Outside("A w q id:a dep:b\nB id:b\nC dep:a\nD\n"),
            Keys("u"),
            Keys(":del 1<CR>"),
            Shown("\nB id:b dep:a\nC\nD\n"),
            Keys("u"),
            Shown("\nB id:b\nC\nD\n"),
            Copies("Other"),
            Pastes(
                "\nB id:b\nA id:a dep:b\n2026-09-29 A w q dep:b id:t001\n\
                 C dep:a\nD\n",
            ),
        ],
        LINE_LOOP_LOST,
    ),
    // but for one that lost nothing
    (
        "A id:a\nB id:b\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("A id:a\nB id:b\n"),
            Keys("u"),
            Copies("Other"),
            Pastes("A id:a\n2026-09-29 Other id:t001\nB id:b\n"),
            Holds("Other"),
        ],
        LOST,
    ),
    // both of two yanked, while the clipboard still holds them
    (
        "A\nB\nD\n",
        &[
            Keys("gg2yy"),
            Keys(":append 1 w<CR>"),
            Shown("A w q\nB\nD\n"),
            Keys("u"),
            Shown("A w q\nB\nZ\n"),
            Pastes("A w q\nA\n2026-09-29 B id:t001\nB\nZ\n"),
        ],
        LOST,
    ),
    // of three yanked, the lost ones of three steps, in the order dropped:
    // two sought at one write, the last at the `p`
    (
        "A\nB\nC\nD\n",
        &[
            Keys("gg3yy:append 1 w<CR>:append 2 w<CR>"),
            Outside("A w q\nB w q\nC\nD\n"),
            Keys("uu"),
            Keys(":append 4 w<CR>"),
            Shown("A w q\nB w q\nC\nD w q\n"),
            Keys("u"),
            Copies("Other"),
            Pastes("A w q\nB\nA\nD\nB w q\nC\nD w q\n"),
            Holds("B\nA\nD"),
        ],
        LOST,
    ),
    // the yank itself, once settled, is copied out over another text
    (
        "A\nD\n",
        &[
            Keys("ggyy:append 1 w<CR>"),
            Shown("A w q\nD\n"),
            Keys("u"),
            Shown("A w q\nZ\n"),
            Copies("Other"),
            Pastes("A w q\nA\nZ\n"),
            Holds("A"),
        ],
        LOST,
    ),
    // a yank made since is lost lines of its own, not those of the last
    (
        "A\nB\nC\nD\nE\n",
        &[
            Keys("gg2yy"),
            Keys(":append 1 w<CR>"),
            Shown("A w q\nB\nC\nD\nE\n"),
            Keys("u"),
            Shown("A w q\nB\nC\nD\nZ\n"),
            Keys("Gkyy:append 3 w<CR>"),
            Shown("A w q\nB\nC w q\nD\nZ\n"),
            Keys("u"),
            Shown("A w q\nB\nC w q\nD\nY\n"),
            Copies("Other"),
            Pastes("A w q\nB\nC w q\nD\nC\nY\n"),
        ],
        LOST,
    ),
    // and so is a cut
    (
        "A\nB\nC\nD\nE\n",
        &[
            Keys("gg2yy"),
            Keys(":append 1 w<CR>"),
            Shown("A w q\nB\nC\nD\nE\n"),
            Keys("u"),
            Shown("A w q\nB\nC\nD\nZ\n"),
            Keys("Gkdd:append 3 w<CR>"),
            Shown("A w q\nB\nC w q\n\nZ\n"),
            Keys("u"),
            Shown("A w q\nB\nC w q\n\nY\n"),
            Copies("Other"),
            Pastes("A w q\nB\nC w q\n\nY\nC\n"),
        ],
        LOST,
    ),
    // a first step that lost nothing does not make the yank the lost text
    (
        "A\nB\nC\nD\nE\n",
        &[
            Keys("gg2yy"),
            Keys(":append 1 w<CR>:append 4 w<CR>"),
            Shown("A w q\nB\nC\nD\nE\n"),
            Keys("uu"),
            Shown("A w q\nB\nC\nD\nZ\n"),
            Copies("Other"),
            Pastes("A w q\nA\nB\nC\nD\nZ\n"),
        ],
        LOST,
    ),
    // the lost ones are copied out too when the clipboard holds the yank and
    // a second step lost a line it lacks
    (
        "A\nB\nD\n",
        &[
            Keys("gg2yy"),
            Keys(":append 1 w<CR>"),
            Shown("A w q\nB\nD\n"),
            Keys("u"),
            Keys(":append 3 w<CR>"),
            Shown("A w q\nB\nD w q\n"),
            Keys("u"),
            Shown("A w q\nB\nZ\n"),
            Pastes("A w q\nA\nD\nB\nZ\n"),
            Holds("A\nD"),
        ],
        LOST,
    ),
    // a second that lost nothing leaves the first's
    (
        "A\nD\nD\n",
        &[
            Keys(":append 1 w<CR>"),
            Shown("A w q\nD\nD\n"),
            Keys("u"),
            Keys(":append 2 w<CR>"),
            Shown("A w q\nD w q\nD\n"),
            Keys("u"),
            Shown("A w q\nZ\nD\n"),
            Copies("Other"),
            Pastes("A w q\nA\nZ\nD\n"),
        ],
        LOST,
    ),
    // as does one that lost again a line of two that were put back
    (
        "A\nB\n",
        &[
            Keys("Vj:append w<CR>"),
            Outside("Now\n"),
            Keys("u"),
            Shown("A\nB\n"),
            Keys(":append 2 w<CR>"),
            Outside("A\nB w q\n"),
            Keys("u"),
            Copies("Other"),
            Pastes("A\n2026-09-29 A id:t001\nB\nB w q\n"),
        ],
        LOST,
    ),
    // a new yank or cut lets go of it
    (
        "A id:a\nB\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("Now\nB\n"),
            Keys("u"),
            Keys("Gyy"),
            Says("yanked 1 task"),
            Keys("p"),
        ],
        "pasted 1 task",
    ),
    (
        "A id:a\nB\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("Now\nB\n"),
            Keys("u"),
            Keys("Gdd"),
            Pastes("Now\nB\n\n"),
        ],
        "2 deleted",
    ),
    // but no task the person yanked or a paste put back
    (
        ON_LOOP,
        &[Keys("Gddp<C-a>:replace 1 New<CR>u"), Keys("p")],
        "pasted 1 task",
    ),
    (
        "A id:a\nB id:b\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("Now id:a\nB id:b\n"),
            Keys("u"),
            Keys("p"),
            Keys(":replace 3 New<CR>"),
            Outside("Now id:a\nA id:c\nNow id:b\n"),
            Keys("u"),
            Pastes("Now id:a\nA id:c\n2026-09-29 B id:t002\nNow id:b\n"),
        ],
        LOST,
    ),
    (
        "A id:a\nB id:b\nC id:c\n",
        &[
            Keys(":replace 3 New<CR>ggVjy:replace 1 New<CR>"),
            Outside("Now id:a\nB id:b\nNow id:c\n"),
            Keys("uu"),
            Pastes(
                "Now id:a\n2026-09-29 A id:t001\n2026-09-29 C id:t002\n\
                 B id:b\nNow id:c\n",
            ),
        ],
        LOST,
    ),
    // nor one another program put back
    (
        "Alpha id:a\nB id:b\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("Now id:a\nB id:b\n"),
            Keys("u"),
            Keys(":replace 2 New<CR>"),
            Outside("Alpha id:a\nNow id:b\n"),
            Keys("u"),
            Shown("Alpha id:a\nNow id:b\nZ\n"),
            Pastes("Alpha id:a\n2026-09-29 B id:t001\nNow id:b\nZ\n"),
        ],
        LOST,
    ),
    // also after a `p` that was refused had looked for it
    (
        "Alpha id:a dep:b\nB id:b\nC\n",
        &[
            Keys(":append 3 foo<CR>:append 1 foo<CR>"),
            Shown("B id:b dep:a\n"),
            Keys("u"),
            Keys("p"),
            Shown("Alpha id:a dep:b\nB id:b\n"),
            Keys("u"),
            Shown("Alpha id:a dep:b\nB id:b\nZ\n"),
            Pastes("Alpha id:a dep:b\nB id:b\nC\nZ\n"),
        ],
        LOST,
    ),
    // the dependents of a cut stay with its line
    (
        "A id:a\nE\nB id:b\nC dep:b\nD\nF dep:a\n",
        &[
            Keys(":replace 5 New<CR>ggVjjd"),
            Outside("A id:a\nE\n\nC\nNow\nF now\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 2 tasks; relinked 3",
    ),
    // a line is lost also where one that reads the same still stands, and
    // once for each of them that was taken out, also by more cuts than one
    (
        "A id:a\nT\nT\nC dep:a\n",
        &[
            Keys(":del 1,2<CR>"),
            Outside("\n\nT\nC q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 2 tasks; a dependent of a changed since; dep:a not restored",
    ),
    (
        "A id:a\nT\nB id:b\nT\nC dep:a\nD dep:b\nT\n",
        &[
            Keys(":del 1,2<CR>:del 1,2<CR>"),
            Outside("\n\n\n\nC q\nD q\nT\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of b changed since; dep:b not restored; \
         a dependent of a changed since; dep:a not restored",
    ),
    (
        "A id:a\nT\nB id:b\nT\nC dep:a\nD dep:b\n",
        &[
            Keys(":del 1,2<CR>ggVjd"),
            Outside("\n\n\n\nC q\nD q\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of b changed since; dep:b not restored; \
         a dependent of a changed since; dep:a not restored",
    ),
    // but not one that is back, nor as more than one a line yanked with it
    (
        "A id:a\nT\nT\nC dep:a\n",
        &[
            Keys(":del 1,2<CR>"),
            Outside("\n\nT\nC q\nT\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 1 task; a dependent of a changed since; dep:a not restored",
    ),
    (
        "A id:a\nT\nT\nC dep:a\n",
        &[
            Keys("ggVjd"),
            Copies("Other"),
            Outside("\n\nT\nC q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 2 tasks; a dependent of a changed since; dep:a not restored",
    ),
    // nor one that another program took out, beside what the cut took
    (
        "A\nA\nZed id:z\nOld dep:z\n",
        &[
            Keys("ggjVjd"),
            Outside("\n\n\nOld q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 2 tasks; a dependent of z changed since; dep:z not restored",
    ),
    // as many of them are lost as fewer stand than did, also once a later
    // step is dropped: of two, of three, and of two with one of them yanked
    (
        "T\nT\nA id:a\nD dep:a\nX\nB id:b\nE dep:b\n",
        &[
            Keys(":del 1,2,3<CR>"),
            Outside("\n\n\nD q\nX\nB id:b\nE dep:b\n"),
            Keys("u"),
            Keys(":del 2,3<CR>"),
            Outside("\nT\n\nD q\n\n\nE q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of a changed since; dep:a not restored; \
         a dependent of b changed since; dep:b not restored",
    ),
    (
        "T\nT\nT\nA id:a\nD dep:a\nX\nB id:b\nE dep:b\n",
        &[
            Keys(":del 1,2,4<CR>"),
            Outside("\n\nT\n\nD q\nX\nB id:b\nE dep:b\n"),
            Keys("u"),
            Keys(":del 3,4<CR>"),
            Outside("\nT\nT\n\nD q\n\n\nE q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of a changed since; dep:a not restored; \
         a dependent of b changed since; dep:b not restored",
    ),
    (
        "A\nZed id:z\nOld dep:z\nYed id:y\nBeta dep:y\nEnd\n",
        &[
            Keys("ggyy"),
            Outside("A\nA\nZed id:z\nOld dep:z\nYed id:y\nBeta dep:y\nEnd\n"),
            Keys(":del 4<CR>:del 1,2,3<CR>"),
            Outside("A\nOld q\nBeta q\nEnd\n"),
            Keys("u"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 3 tasks; a dependent of z changed since; dep:z not restored; \
         a dependent of y changed since; dep:y not restored",
    ),
    // those of two cuts, the yank of the later one
    (
        "A id:a\nT\nT\nT\nB id:b\nC dep:a\nD dep:b\n",
        &[
            Keys(":del 1,2<CR>ggVjjd"),
            Outside("T\n\n\n\n\nC q\nD q\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of b changed since; dep:b not restored; \
         a dependent of a changed since; dep:a not restored",
    ),
    // each with its own line, also once one before that is let go
    (
        "A id:a\nB id:b\nC id:c\nP dep:a\nQ dep:b\nR dep:c\nD\n",
        &[
            Keys(":replace 7 New<CR>ggVjjd"),
            Outside("P\nQ\nR now\nNow\n"),
            Keys("u"),
            Outside("A id:a\nP\nQ\nR now\nNow\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 3 tasks; relinked 3; a dependent of c changed since; \
         dep:c not restored",
    ),
    // and those of cuts of one line, dropped one after the other
    (
        "A id:a\nB id:b\nC dep:a dep:b\nD dep:a\nE dep:b\n",
        &[
            Keys(":del 1<CR>:del 1<CR>"),
            Outside("\n\nC\nD now\nE now\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 2 tasks; relinked 1; a dependent of b changed since; \
         dep:b not restored; a dependent of a changed since; \
         dep:a not restored",
    ),
    // a link still there when the refused cuts are dropped comes back
    (
        "A id:a\nB id:b\nH dep:a\nK dep:b dep:a\n",
        &[
            Keys(":del 1<CR>"),
            Outside("\nB id:b\nH z\nK dep:b\n"),
            Keys(":del 1<CR>"),
            Outside("\n\nH\nK z\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 2 tasks; relinked 1; a dependent of b changed since; \
         dep:b not restored; a dependent of a changed since; \
         dep:a not restored",
    ),
    (
        "A id:a\nB id:b\nH dep:b dep:a\nx1 dep:b dep:a\nD\n",
        &[
            Keys(":del 2<CR>:del 1<CR>"),
            Outside("\n\nH\nx1 dep:a\nD\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 2 tasks; relinked 1, 2; a dependent of a changed since; \
         dep:a not restored",
    ),
    (
        "A id:a\nB id:b\nC id:c\nH dep:c dep:a dep:b\nJ dep:c dep:b dep:a\n",
        &[
            Keys(":del 3<CR>:del 1<CR>:del 1<CR>"),
            Outside("\n\n\nH dep:b\nJ\n"),
            Keys("uuu"),
            Keys("Gp"),
        ],
        "moved 3 tasks; relinked 1, 2; a dependent of b changed since; \
         dep:b not restored; a dependent of c changed since; \
         dep:c not restored",
    ),
    // one that another program put back and took off stays off
    (
        "A id:a\nH dep:a\nJ dep:a\n",
        &[
            Keys(":del 1<CR>Gdd"),
            Outside("\nH dep:a\nJ dep:a\n"),
            Keys("u"),
            Outside("\nH dep:a\nJ\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 1 task; 2 dependents of a changed since; dep:a not restored",
    ),
    // also where the line had no link between the cuts
    (
        "A id:a\nB id:b\nH dep:a\nK dep:b\nM dep:a\n",
        &[
            Keys(":del 1<CR>:tag 2 dep:b<CR>:del 1<CR>"),
            Outside("\n\nH\nK now\nM now\n"),
            Keys("uuu"),
            Keys("Gp"),
        ],
        "moved 2 tasks; relinked 1; a dependent of b changed since; \
         dep:b not restored; a dependent of a changed since; \
         dep:a not restored",
    ),
    // and of a cut of the task that the refused step made a line wait for:
    // a line put back to what the cut left is a changed one
    (
        "A id:a\nH id:h dep:x\nJ dep:a\nM dep:a\nX id:x\n",
        &[
            Keys(":del 1<CR>:append 2 z<CR>GoA id:a<CR><Esc>"),
            Keys(":replace 1 H id:h dep:a<CR>"),
            Outside(
                "\nH id:h dep:a\nJ\nM now\nX id:x dep:h\n\
                 2026-09-29 A id:a\n",
            ),
            Keys("u"),
            Keys("u"),
            Keys("u"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 1 task; 2 dependents of a changed since; dep:a not restored",
    ),
    // a step refused with no link of its own leaves those as they were
    (
        "A id:a\nB id:b\nH dep:b dep:a\nJ dep:b dep:a\n",
        &[
            Keys(":del 1,2<CR>:append 1 z<CR>"),
            Outside("\n\nH\nJ z\n"),
            Keys("uu"),
            Keys("Gp"),
        ],
        "moved 2 tasks; relinked 1; a dependent of a changed since; \
         dep:a not restored; a dependent of b changed since; \
         dep:b not restored",
    ),
    // a link given since, put back by another program and undone
    (
        "A id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n",
        &[
            Keys("dd"),
            Keys("GoA id:a<CR><Esc>:tag 2 dep:a<CR>"),
            Outside("\nH dep:a\nI\nJ\nD\nA id:a\n"),
            Keys("j"),
            Outside("Q\nH dep:a\nI dep:a\nJ\nD now\nA id:a\n"),
            Keys("uuu"),
            Keys("Gp"),
        ],
        "pasted 1 task; relinked 3, 4; a dependent of a changed since; \
         dep:a not restored",
    ),
    // each of many cut at once keeps its own
    (
        "A id:a\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\n\
         H id:h\nI id:i\nJ id:j\nWaits dep:j\n",
        &[Keys("10dd"), Keys("Gp")],
        "moved 10 tasks; relinked 1",
    ),
    // a tag lsty has no meaning for is the person's text, as a `file:`
    (
        "Call phone:555-1234 id:a dep:b\nB id:b dep:a\nC\n",
        &[
            Keys(":replace 1 Call<CR>u"),
            Pastes(
                "Call id:a\n2026-09-29 Call phone:555-1234 dep:b id:t001\n\
                 B id:b dep:a\nC\n",
            ),
        ],
        LOOP_LOST,
    ),
    (
        "Call file:a.md\n",
        &[
            Keys(":replace 1 Call<CR>"),
            Outside("Call now\n"),
            Keys("u"),
            Pastes("Call now\nCall file:a.md\n"),
        ],
        LOST,
    ),
    // a deleted task of tags alone is none of the blank lines
    (
        "id:a dep:b\nB id:b\n",
        &[
            Keys(":del 1<CR>"),
            Outside("\nB id:b dep:a\n"),
            Keys("u"),
            Keys(":del 1 dep:a<CR>"),
            Pastes("\nB id:b\nid:a dep:b\n"),
        ],
        "1 B id:b",
    ),
    // a deleted task whose words stand only in its dependent, which the
    // delete took the link off
    (
        "Old\nB id:b\nB dep:b\nE\n",
        &[
            Keys("jdd"),
            Keys("ggyy"),
            Outside("Old\nNew\n"),
            Keys("u"),
            Pastes("Old\nB id:b\nNew\n"),
        ],
        LOST,
    ),
    // every one of the same tasks a step held, of which the last yank has
    // one; and none twice when a second step that held them is refused: the
    // three cut, and the copy a paste gave an id of its own
    (
        "Old\nB id:b\nB\nB\nB dep:b\nE\n",
        &[
            Keys("jVjjdpuggVjy"),
            Outside("Old\nNew\n"),
            Keys("<C-r>u"),
            Pastes("Old\nB\nB id:b\n2026-09-29 B id:t001\nB\nB\nNew\n"),
        ],
        LOST,
    ),
    // of three the person yanked, the step held two
    (
        "B id:b\nB\nB\nB\nB\nB dep:b\n",
        &[
            Keys("VjjdggVjjy"),
            Outside("New\n"),
            Keys("u"),
            Pastes("New\nB\nB\nB\nB id:b\n"),
        ],
        LOST,
    ),
    // a paste moves every copy of a text, as it was: more lost than yanked
    (
        "A id:a\nx 2026-09-01 B\nx 2026-09-01 B\nx 2026-09-01 B\n\
         x 2026-09-01 B\nx 2026-09-01 B\nx 2026-09-01 B\nC dep:a\n",
        &[
            Keys("ggVjjjdggVjy"),
            Outside("C z\n"),
            Keys("u"),
            Pastes(
                "C z\nx 2026-09-01 B\nx 2026-09-01 B\nA id:a\n\
                 x 2026-09-01 B\n",
            ),
        ],
        LOST,
    ),
    // none yanked
    (
        "A id:a\nB\nB\nB\nC dep:a\n",
        &[
            Keys("ggVjjjdGyy"),
            Outside("C z\n"),
            Keys("u"),
            Pastes("C z\nA id:a\nB\nB\nB\n"),
        ],
        LOST,
    ),
    // the last one yanked; and so again once that paste is undone
    (
        "A id:a\nB\nB\nB\nB\nC dep:a\n",
        &[
            Keys("ggVjjjdggyy"),
            Outside("C z\n"),
            Keys("u"),
            Pastes("C z\nB\nA id:a\nB\nB\n"),
            Keys("u"),
            Pastes("C z\nB\nA id:a\nB\nB\n"),
        ],
        "undid: moved 4 tasks",
    ),
    // and two that read the same, each cut once the cut of the other is
    // refused: the one lost already is not the next
    (
        "T\nT\nA id:a\nD dep:a\nB id:b\nE dep:b\n",
        &[
            Keys(":del 1,3<CR>"),
            Outside("T\nD q\nB id:b\nE dep:b\n"),
            Keys("u"),
            Keys(":del 1,3<CR>"),
            Outside("D q\nE q\n"),
            Keys("u"),
            Pastes("D q\nT\nA id:a\nT\nB id:b\nE q\n"),
        ],
        LOST,
    ),
    // nor is one back that the undo of its own cut puts back between two
    // refused ones
    (
        "T\nT\nA id:a\nD dep:a\nB id:b\nE dep:b\n",
        &[
            Keys(":del 5<CR>:del 1<CR>:del 1,2<CR>"),
            Outside("D q\nE q\n"),
            Keys("u"),
            Keys("u"),
            Keys("u"),
            Pastes("T\nT\nA id:a\nB id:b\nD q\nE q\n"),
        ],
        LOST,
    ),
    (
        "T\nT\nA id:a\nD dep:a\n",
        &[
            Keys(":del 1<CR>:del 1,2<CR>"),
            Outside("D q\n"),
            Keys("u"),
            Keys("u"),
            Pastes("T\nT\nA id:a\nD q\n"),
        ],
        "undid: 1 deleted",
    ),
    // and a third, once two are lost
    (
        "T\nT\nA id:a\nB id:b\nT\nC id:c\nD dep:a\nE dep:b\nF dep:c\n",
        &[
            Keys(":del 2,3<CR>"),
            Outside("T\n\n\nB id:b\nT\nC id:c\nD q\nE dep:b\nF dep:c\n"),
            Keys("u"),
            Keys(":del 1,2<CR>"),
            Outside("\n\n\n\nT\nC id:c\nD q\nE q\nF dep:c\n"),
            Keys("u"),
            Keys(":del 1,2<CR>"),
            Outside("\n\n\n\n\n\nD q\nE q\nF q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 6 tasks; a dependent of a changed since; dep:a not \
            restored; a dependent of b changed since; dep:b not restored; \
            a dependent of c changed since; dep:c not restored",
    ),
    // or two more by one step, while one stands
    (
        "B id:b\nT\nT\nT\nA id:a\nT\nD dep:a\nE dep:b\n",
        &[
            Keys(":del 3,5<CR>"),
            Outside("B id:b\nT\n\nT\n\nT\nD q\nE dep:b\n"),
            Keys("u"),
            Keys(":del 1,3,4<CR>"),
            Outside("\nT\n\n\n\n\nD q\nE q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 5 tasks; a dependent of a changed since; dep:a not \
            restored; a dependent of b changed since; dep:b not restored",
    ),
    // one of them by the redo refused after an older step
    (
        "T\nB id:b\nT\nT\nA id:a\nD dep:a\nE dep:a\nF dep:b\n",
        &[
            Keys(":del 1,2<CR>:del 1,3<CR>"),
            Outside("\n\n\nT\n\nD q\nE\nF\n"),
            Keys("u"),
            Keys("Gp"),
            Keys("u"),
            Keys("ggjyy"),
            Outside("\n\n\nT\n\nD q\nE q\nF q\n"),
            Keys("u"),
            Keys("<C-r>"),
            Says(REDO_LOST),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of b changed since; dep:b not \
            restored; a dependent of a changed since; dep:a not restored",
    ),
    // nor is one still lost that a redo of ours put back before the next is
    // refused, be it a task with an id or a line that others read the same as
    (
        "A id:a\nT\nM\nC dep:a\nC\nE\n",
        &[
            Keys("ggVjd:replace 2 D<CR>Gp:replace 1 D<CR>"),
            Keys("uu"),
            Outside("C\n\n\nM\nM\nD q\nC\nC\nE\n"),
            Keys("u"),
            Says(LOST),
            Keys("u"),
            Says(LOST),
            Keys("<C-r>"),
            Says("redid: moved 2 tasks"),
            Keys("<C-r>"),
            Says(REDO_LOST),
            Keys("Gp"),
        ],
        "moved 1 task",
    ),
    // or an undo
    (
        "A id:a\nB id:b\nO dep:b\nE\n",
        &[
            Keys(":replace 4 F<CR>ggddGp:del 1,4<CR>"),
            Outside("\n\nO q\nF q\n"),
            Keys("u"),
            Says(LOST),
            Keys("u"),
            Says(LOST),
            Keys("u"),
            Says("undid: 1 deleted"),
            Keys("u"),
            Says(LOST),
            Keys("Gp"),
        ],
        "moved 2 tasks; a dependent of b changed since; dep:b not restored",
    ),
    // one stays lost where a redo moves another to the done file
    (
        "A id:a\nO dep:a\nx 2026-09-01 P\nx 2026-09-01 P\nB id:b\nO dep:b\n",
        &[
            Keys(":del 1,4<CR>:archive<CR>u"),
            Outside("O q\nx 2026-09-01 P\nB id:b\nO dep:b\n"),
            Keys("u"),
            Says(LOST),
            Keys("<C-r>:del 2<CR>"),
            Outside("O q\n\nO q\n"),
            Keys("u"),
            Says(LOST),
            Keys("Gp"),
        ],
        "moved 3 tasks; a dependent of a changed since; \
         dep:a not restored; a dependent of b changed since; \
         dep:b not restored",
    ),
    // one stays lost where a step written since, undone before another was
    // lost, is redone
    (
        "O dep:b\nP dep:a\nB id:b\nT\nA id:a\nE\n",
        &[
            Keys(":del 3<CR>:del 3,4<CR>"),
            Outside("O\nP q\n\n\n\nE\n"),
            Keys("u"),
            Says(LOST),
            Keys(":replace 3 T<CR>u"),
            Outside("O q\nP q\n\n\n\nE\n"),
            Keys("u"),
            Says(LOST),
            Keys("<C-r>Gp"),
        ],
        "moved 3 tasks; a dependent of a changed since; \
         dep:a not restored; a dependent of b changed since; \
         dep:b not restored",
    ),
    // or where one that puts in another is redone and undone
    (
        "O dep:b\nZ id:z\nY dep:z\nP\nB id:b\nT\nE\n",
        &[
            Keys(":del 2<CR>:del 4,5<CR>:replace 4 T<CR>u"),
            Outside("O q\n\nY\nP\n\n\nE\n"),
            Keys("u"),
            Says(LOST),
            Keys("<C-r>u"),
            Outside("O q\n\nY q\nP\n\n\nE\n"),
            Keys("u"),
            Says(LOST),
            Keys("Gp"),
        ],
        "moved 3 tasks; a dependent of b changed since; \
         dep:b not restored; a dependent of z changed since; \
         dep:z not restored",
    ),
    // or one puts back what another yank lost
    (
        "Y dep:z\nO dep:x\nP\nZ id:z\nT\nX id:x\nT\nE\n",
        &[
            Keys("ggjjjVjdggjjjVjd"),
            Outside("Y\nO q\nP\n\n\n\n\nE\n"),
            Keys("Gpuu"),
            Says(LOST),
            Keys("ggjjyy"),
            Outside("Y q\nO q\nP\n\n\n\n\nE\n"),
            Keys("u"),
            Says(LOST),
            Keys("<C-r>Gp"),
        ],
        "moved 2 tasks; a dependent of z changed since; \
         dep:z not restored",
    ),
    // or one that another program put back is replaced: none reads so then
    (
        "H dep:g\nG id:g\nO dep:x\nP\nX id:x\nT\nE\n",
        &[
            Keys(":del 5,6<CR>"),
            Outside("H dep:g\nG id:g\nO q\nP\n\n\nE\n"),
            Keys("u"),
            Says(LOST),
            Shown("H dep:g\nG id:g\nO q\nP\nT\n\nE\n"),
            Keys(":replace 5 W<CR>:del 2<CR>"),
            Outside("H q\n\nO q\nP\nW\n\nE\n"),
            Keys("u"),
            Says(LOST),
            Keys("Gp"),
        ],
        "moved 3 tasks; a dependent of x changed since; \
         dep:x not restored; a dependent of g changed since; \
         dep:g not restored",
    ),
    // pasted, it stands: the next paste copies it
    (
        "A id:a\nT\nO dep:a\n",
        &[
            Keys(":del 1,2<CR>"),
            Outside("\n\nO q\n"),
            Keys("u"),
            Says(LOST),
            Keys("GpGp"),
        ],
        "pasted 2 tasks; clipboard not readable — pasted the last yank",
    ),
    // though not one the yank has already
    (
        "T\nT\nA id:a\nT\nB id:b\nD dep:b\nE dep:a\n",
        &[
            Keys("2GV5Gy"),
            Keys(":del 4,5<CR>"),
            Outside("T\nT\nA id:a\n\n\nD q\nE dep:a\n"),
            Keys("u"),
            Keys(":del 1,3<CR>"),
            Outside("\nT\n\n\n\nD q\nE q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of a changed since; dep:a not \
            restored; a dependent of b changed since; dep:b not restored",
    ),
    // nor is one lost that a later cut takes, and the list has again: one
    // the undo of its own cut put back,
    (
        "T\nT\nA id:a\nD dep:a\nB id:b\nE dep:b\n",
        &[
            Keys(":del 2,3<CR>"),
            Outside("T\n\n\nD q\nB id:b\nE dep:b\n"),
            Keys("u"),
            Keys(":del 1<CR>"),
            Keys("u"),
            Keys(":del 3<CR>"),
            Outside("T\nT\n\nD q\n\nE q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 2 tasks; a dependent of a changed since; dep:a not \
            restored; a dependent of b changed since; dep:b not restored",
    ),
    // or one cut before the other was lost
    (
        "T\nT\nA id:a\nD dep:a\nB id:b\nE dep:b\n",
        &[
            Keys(":del 1<CR>"),
            Keys(":del 1,2<CR>"),
            Outside("\n\n\nD q\nB id:b\nE dep:b\n"),
            Keys("u"),
            Keys("u"),
            Keys("<C-r>"),
            Keys("u"),
            Keys(":del 3<CR>"),
            Outside("T\nT\n\nD q\n\nE q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 2 tasks; a dependent of a changed since; dep:a not \
            restored; a dependent of b changed since; dep:b not restored",
    ),
    // but two lost by one step are two, and only one of them is back
    (
        "T\nT\nT\nA id:a\nD dep:a\nB id:b\nE dep:b\n",
        &[
            Keys(":del 1<CR>"),
            Keys(":del 1,2,3<CR>"),
            Outside("\n\n\n\nD q\nB id:b\nE dep:b\n"),
            Keys("u"),
            Keys("u"),
            Keys(":del 3<CR>"),
            Outside("T\n\n\n\nD q\n\nE q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "moved 4 tasks; a dependent of a changed since; dep:a not \
            restored; a dependent of b changed since; dep:b not restored",
    ),
    // the one that is back is pasted as a copy where the yank is of the
    // refused cut itself
    (
        "T\nA id:a\nT\nT\nD dep:a\n",
        &[
            Keys("2GV4Gd"),
            Outside("T\n\n\nT\n\nD q\n"),
            Keys("u"),
            Keys("Gp"),
        ],
        "pasted 3 tasks (2 tasks moved); a dependent of a changed since; dep:a not restored",
    ),
    // one yanked of four, of which the list has three again
    (
        "A id:a\nB\nB\nB\nB\nB\nB\nC dep:a\n",
        &[
            Keys("ggVjjdggyy"),
            Outside("C z\n"),
            Keys("u"),
            Outside("C z\nB\nB\nB\n"),
            Pastes("C z\nB\nA id:a\n2026-09-29 B id:t001\nB\nB\nB\n"),
        ],
        LOST,
    ),
    // and after a second refusal, of a step whose text the yank has
    (
        "A id:a\nB\nB\nB\nB\nC dep:a\n",
        &[
            Keys("5GV:append foo<CR>ggVjjjdGyy"),
            Outside("C z\n"),
            Keys("u"),
            Keys("u"),
            Pastes("C z\nA id:a\nB\nB\nB\n"),
        ],
        LOST,
    ),
    // the lines in the order they were yanked, while the clipboard holds the
    // text it was given: also when steps refused later lost two more
    (
        "C\nB\nA\nD\nE\n",
        &[
            Keys("j2yy"),
            Keys(":append 4 v<CR>"),
            Keys("ggVj:append q<CR>:append 3 w<CR>"),
            Outside("New\nB\nE\n"),
            Keys("u"),
            Shown("New\nE\n"),
            Keys("u"),
            Shown("New\nE z\n"),
            Keys("u"),
            Shown("New\nE y\n"),
            Holds("B\nA"),
            Pastes("New\nB\nA\nC\nD\nE y\n"),
        ],
        LOST,
    ),
    // a step that wrote only tags, marks, dates or places lost no text
    (
        "A id:a\nB id:b\nC\nD\n",
        &[
            Keys(":dep 1 on 2<CR>:undep 1 on 2<CR>:pri 1 B<CR>:depri 1<CR>"),
            Keys(":due 1 2026-10-01<CR>:id 3 c<CR>:start 1<CR>:stop 1<CR>"),
            Keys(":up 2<CR>:down 1<CR>:wontdo 3<CR>:reopen 3<CR>"),
            Keys(":do 1<CR>:archive<CR>:restore done:1<CR>ggJ"),
            Keys(":do 1<CR>:report<CR>:restore done:2<CR>"),
            Outside("Now\n"),
            Keys("uuuuuuuuuuuuuuuuuuu"),
            Says(CANNOT),
            Keys("u"),
            Says("nothing to undo"),
            Keys("p"),
        ],
        "nothing to paste",
    ),
    // nor did the redo of one that moved lines to the other file
    (
        "x 2026-09-01 A\nB\n",
        &[
            Keys(":report<CR>u"),
            Outside("B q\n"),
            Keys("<C-r>"),
            Keys("p"),
        ],
        "nothing to paste",
    ),
    // but the tags its keys write are not
    (
        "A id:a\nB id:b\n",
        &[
            Keys(":dep 1 on 2<CR>:undep 1 on 2<CR><C-a>gD"),
            Keys(":tag 1 t:2026-09-01 rec:1w<CR>tttxxT"),
            Outside("Now\nB id:b\n"),
            Keys("uuuuuuuuuu"),
            Says(LOST),
            Keys("p"),
        ],
        "nothing to paste",
    ),
    // a step refused for an id now on another line stays: nothing to yank
    (
        "A id:a\nB id:b\nC id:c\n",
        &[CUTS, RETAKEN, Keys("uu")],
        "can't undo: the list changed — look again — id:c is now on 3",
    ),
    // the text a redo would write again, only a space from the one it takes
    (
        "A b id:a\n",
        &[
            Keys(":replace 1 Ab<CR>u"),
            Outside("A z id:a\n"),
            Keys("<C-r>"),
            Pastes("A z id:a\n2026-09-29 Ab id:t001\n"),
        ],
        REDO_LOST,
    ),
    // or with its priority or its date gone
    (
        "(A)  B\ndue:2026-10-01 D\n",
        &[
            Keys("I<Home><Del><Del><Del><Del><CR>:replace 2 D<CR>"),
            Outside("Now\n"),
            Keys("uu"),
            Says(LOST),
            Keys("p"),
        ],
        "nothing to paste",
    ),
    // or as one of the same texts it took
    (
        "A\nNew due:2026-10-01\n",
        &[
            Keys("Vj:replace New<CR>u"),
            Outside("Now\n"),
            Keys("<C-r>"),
            Says(REDO_LOST),
            Keys("p"),
        ],
        "nothing to paste",
    ),
    // the last of them now written with its date first
    (
        "A\ndue:2026-10-01 New\n",
        &[
            Keys("Vj:replace New<CR>u"),
            Outside("Now\n"),
            Keys("<C-r>"),
            Says(REDO_LOST),
            Keys("p"),
        ],
        "nothing to paste",
    ),
    // a text that differs from the one written in one letter, which is in
    // the 16 bytes compared at once from its start and in those from its end
    (
        "Call the bank about a loan\nB\n",
        &[
            Keys(":replace 1 Call the bunk about a loan<CR>"),
            Outside("Now\nB\n"),
            Keys("u"),
            Pastes("Now\nCall the bank about a loan\nB\n"),
        ],
        LOST,
    ),
    // a text it wrote is not lost when it stood on another of its lines
    (
        "q Z\nA\nqr A\n",
        &[
            Keys("Vjj:prepend qr<CR>"),
            Outside("Now\n"),
            Keys("u"),
            Pastes("Now\nq Z\nA\n"),
        ],
        LOST,
    ),
    // a task that stands with its words leaves the last yank alone
    (
        PAIR,
        &[Keys("yyG<C-a>"), Outside("A id:a\n(B) B id:b\n"), Keys("u")],
        CANNOT,
    ),
    (
        PAIR,
        &[
            Keys("yy"),
            Keys("Gt"),
            Outside("A id:a\nB id:b\n"),
            Keys("u"),
            Keys("p"),
        ],
        "pasted 1 task",
    ),
    // a text on a loop another writer closed waits for its link to go, and
    // a `p` refused for it lets go of none
    (
        LOOPED,
        &[
            Keys(":append 1 foo<CR>"),
            Outside("B id:b dep:a\nC\n"),
            Keys("u"),
            Keys("p"),
            Holds("A id:a dep:b"),
            Outside("B id:b\nC\n"),
            Pastes("B id:b\nA id:a dep:b\nC\n"),
        ],
        "A → 1 → A would be a dependency cycle",
    ),
    (
        LOOPED,
        &[
            Keys("dd"),
            Outside("\nB id:b dep:a\nC\n"),
            Keys("u"),
            Keys(":del 1 dep:a<CR>p"),
        ],
        "moved 1 task",
    ),
];

/// The message, and whether it asks to look again.
fn shown(model: &Model) -> (Option<String>, bool) {
    let said = &model.message;
    (said.text().map(str::to_owned), said.looks())
}

/// Presses `k`, and tells whether lines are owed after it, when `owes` says
/// whether any were before.
fn pressed(model: &mut Model, board: &Board, k: &str, owes: bool) -> bool {
    let (count, was) = (model.message.count(), shown(model));
    board.take(&keys(model, k));
    let now = shown(model);
    // another text is up for its own time
    assert!(model.message.count() != count || now == was, "{k}");
    let said = now.0.unwrap_or_default();
    // a yank with no line is none: no paste is tried
    let none = said == "nothing to paste";
    assert!(!none || model.message.tone == Tone::Warning, "{k}");
    // a refused key looks for no line of its step; once some are owed, the
    // next write or reading does
    assert!(owes || SOUGHT.get() == 0, "{k}");
    // a new yank or cut owes nothing, nor does a paste
    let new = said.starts_with("yanked")
        || said.ends_with("deleted")
        || k.ends_with('p');
    said.ends_with(OWES) || owes && !new
}

fn check(rows: &[Row<'_>]) {
    for (todo, steps, said) in rows {
        let dir = workdir(todo);
        let board = Board::default();
        let mut model = started(Deps {
            clipboard: Box::new(board.clone()),
            ..deps(dir.path(), alone())
        });
        let path = dir.path().join("todo.txt");
        let mut message = shown(&model);
        let mut owes = false;
        for step in *steps {
            // counted from the key that dropped a step to the paste
            if !owes {
                SOUGHT.set(0);
            }
            match step {
                Keys(k) => {
                    owes = pressed(&mut model, &board, k, owes);
                    message = shown(&model);
                }
                Says(said) => {
                    let now = message.0.as_deref();
                    assert_eq!(now, Some(*said), "{todo:?}");
                }
                Pastes(text) => {
                    board.take(&keys(&mut model, "p"));
                    let list = fs::read_to_string(&path).unwrap();
                    assert_eq!(list, *text, "{todo:?}");
                    let sought = SOUGHT.get() > 0;
                    assert_eq!(sought, owes, "{todo:?}: {text}");
                    owes = false;
                }
                Copies(text) => board.set(text),
                Holds(text) => {
                    let held = board.read().unwrap_or_default();
                    let held = String::from_utf8_lossy(&held);
                    assert_eq!(held, *text, "{todo:?}");
                }
                Outside(text) => fs::write(&path, text).unwrap(),
                Shown(text) => {
                    fs::write(&path, text).unwrap();
                    reload(&mut model);
                }
                Append(line) => {
                    let mut text = fs::read_to_string(&path).unwrap();
                    text.push_str(line);
                    fs::write(&path, text).unwrap();
                }
            }
        }
        // a note after it keeps a refusal's ask to look again
        let looks = said.contains("look again");
        assert_eq!(message, (Some((*said).to_owned()), looks), "{todo:?}");
    }
}

#[test]
fn a_removed_task_is_named_by_its_id_only_where_that_id_finds_it() {
    check(&ROWS);
}

/// The dependents of a dropped cut are looked for by what later cuts did to
/// each line, whatever it reads: each step is followed once.
fn looks_for_dependents() {
    let lost = "4 dependents of i changed since; dep:i not restored";
    let most = "a dependent of i changed since; dep:i not restored";
    let looked = [("", ""), (" dep:b", ""), ("", " q"), (" dep:b", " q")];
    for (dep, edit) in looked {
        let rows = |end: String| {
            let rows = (1..=3).map(|i| format!("D{i}{end}\n"));
            rows.collect::<Vec<_>>().concat()
        };
        let waits = rows(format!(" dep:i{dep}"));
        let todo = format!("T id:i\nS id:s\n{waits}E dep:i\nF dep:s\n");
        let left = rows(format!("{dep}{edit}"));
        let left = format!("\n\n{left}E z\nF z\n").leak();
        let steps = [Keys("dddd"), Outside(left), Keys("uu"), Keys("Gp")];
        let (back, told) = match edit {
            "" => ("relinked 1, 2, 3; ", most),
            _ => ("", lost),
        };
        let said = format!(
            "moved 2 tasks; {back}a dependent of s changed since; dep:s not \
             restored; {told}"
        );
        check(&[(&todo, &steps, &said)]);
        assert_eq!(SOUGHT.get(), 14, "{dep}{edit}");
    }
}

#[test]
fn a_refused_step_is_dropped_and_its_text_yanked() {
    check(&REFUSED);
    // on both sides of where the texts are hashed: the last yank lacks `Q`
    // and one `T0` of the step's, has its last `T` once more than the step,
    // and in the second scene three tasks that the step did not hold
    for n in FEW - 1..FEW + 3 {
        let tasks: String = (0..n)
            .flat_map(|i| ["T", &i.to_string(), "\n"].map(str::to_owned))
            .collect();
        let todo = format!("{tasks}T0\nQ\n{tasks}T{}\nX\nY\nZ\n", n - 1);
        let list = format!("New\n{tasks}T{}\nT0\nQ\n", n - 1);
        let list: &str = list.leak();
        for more in [0, 3] {
            let yank = format!("{}GV{}jy", n + 3, n + more);
            let append = format!("ggV{}j:append foo<CR>", n + 1);
            let steps = [
                Keys(yank.leak()),
                Keys(append.leak()),
                Outside("New\n"),
                Keys("u"),
                Pastes(list),
            ];
            check(&[(&todo, &steps, LOST)]);
        }
    }
    // the step's lines are looked for once in the list it was dropped on,
    // and once each among those found, by the reading after the refused
    // key: the dependents of the lines, deleted after it, go with them as
    // with any yanked line, with no look more
    let linked = [(" dep:i", "; unblocked ", 2), (" ", "", 1)];
    let sizes = linked.iter().flat_map(|row| [(row, 25), (row, 100)]);
    for (&(dep, unblocked, looks), n) in sizes {
        let rows = |text: &str, end: &str| {
            let rows = (1..=n).map(|i| format!("{text}{i}{end}"));
            rows.collect::<Vec<_>>().concat()
        };
        let held = rows("T id:i", "\n");
        let waits = rows(&format!("D{dep}"), "\n");
        let todo = format!("{held}{waits}");
        let select = format!("ggV{}j", n - 1);
        let (first, rest) = waits.split_once('\n').unwrap();
        let pasted = format!("{}{first}\n{held}{rest}", "\n".repeat(n));
        let steps = [
            Keys(format!("{select}:append q<CR>").leak()),
            Shown(format!("{}{waits}", rows("Other id:i", "\n")).leak()),
            Keys("u"),
            Shown(todo.clone().leak()),
            Keys(format!("{select}:del<CR>").leak()),
            Pastes(pasted.leak()),
        ];
        let unblocked = rows(unblocked, "").repeat(looks - 1);
        let said = format!("{n} tasks changed{unblocked}");
        check(&[(&todo, &steps, &said)]);
        assert_eq!(SOUGHT.get(), 2 * n, "{n} lines with{dep}");
    }
    looks_for_dependents();
}

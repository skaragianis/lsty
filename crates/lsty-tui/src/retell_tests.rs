//! What an undo or a redo names of a task it removed.

use std::fs;

use crate::{
    deps::Deps,
    model::Model,
    test_util::{Board, alone, deps, keys, started, workdir},
    yank::FEW,
};

/// A press of keys, or what another writer does to todo.txt: leaves this
/// text in it, or adds this line to it; or a `p` that leaves this text.
enum Step {
    Keys(&'static str),
    Outside(&'static str),
    Append(&'static str),
    Pastes(&'static str),
}
use Step::{Append, Keys, Outside, Pastes};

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

/// An undo or a redo that is refused for good drops its step: the key again
/// takes the next one, and what only the step still held is the last yank.
const REFUSED: [Row<'_>; 37] = [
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
        &[Keys(":replace 1 New<CR>u")],
        "can't undo: 1 → 2 → 1 would be a dependency cycle; yanked 1 task",
    ),
    // which is there again
    (
        "A id:a\n",
        &[Keys(":replace 1 New<CR>"), Outside("A id:a\n"), Keys("u")],
        "can't undo: the list changed — look again",
    ),
    // the last yank, with another text on the clipboard: yanked again only
    // when the step held it
    (
        ON_LOOP,
        &[Keys("Gyy"), Keys("ggddu")],
        "can't undo: line 1 → 1 → line 1 would be a dependency cycle; \
         yanked 1 task",
    ),
    (
        "A id:a\nB id:b\nC id:c\n",
        &[
            Keys("yy"),
            Keys("jddG<C-a>"),
            Outside("A id:a\n\n(B) C id:c\n"),
            Keys("u"),
        ],
        "can't undo: the list changed — look again",
    ),
    // a cut that is not the last yank; then one that is, which `p` puts
    // back without the link that closed the loop
    (
        ON_LOOP,
        &[Keys("ddGddu:undo<CR>")],
        "can't undo: line 1 → 1 → line 1 would be a dependency cycle; \
         yanked 1 task",
    ),
    (
        ON_LOOP,
        &[Keys("ddu")],
        "can't undo: line 1 → 1 → line 1 would be a dependency cycle",
    ),
    (ON_LOOP, &[Keys("dd"), Keys("u"), Keys("p")], "moved 1 task"),
    // the second drop keeps what the first did
    (
        "A id:a\nB id:b\nC id:c\n",
        &[REPLACES, RETOLD, Keys("uu")],
        "can't undo: the list changed — look again; yanked 2 tasks",
    ),
    (
        "A id:a\nB id:b\nC id:c\n",
        &[REPLACES, RETOLD, Keys("uu"), Keys("p")],
        "pasted 2 tasks",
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
        ],
        "can't undo: the list changed — look again; yanked 1 task",
    ),
    (
        "A id:a\nB id:b\nC id:c\n",
        &[
            Keys(":replace 3 New<CR>ggVjy:replace 1 New<CR>"),
            Outside("Now id:a\nB id:b\nNow id:c\n"),
            Keys("uu"),
        ],
        "can't undo: the list changed — look again; yanked 2 tasks",
    ),
    // nor one another program put back
    (
        "A id:a\nB id:b\n",
        &[
            Keys(":replace 1 New<CR>"),
            Outside("Now id:a\nB id:b\n"),
            Keys("u"),
            Keys(":replace 2 New<CR>"),
            Outside("A id:a\nNow id:b\n"),
            Keys("u"),
        ],
        "can't undo: the list changed — look again; yanked 1 task",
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
    // a tag lsty has no meaning for is the person's text, as a `file:`
    (
        "Call phone:555-1234 id:a dep:b\nB id:b dep:a\nC\n",
        &[Keys(":replace 1 Call<CR>u")],
        "can't undo: 1 → 2 → 1 would be a dependency cycle; yanked 1 task",
    ),
    (
        "Call file:a.md\n",
        &[
            Keys(":replace 1 Call<CR>"),
            Outside("Call now\n"),
            Keys("u"),
        ],
        "can't undo: the list changed — look again; yanked 1 task",
    ),
    // a deleted task of tags alone is none of the blank lines
    (
        "id:a dep:b\nB id:b\n",
        &[Keys(":del 1<CR>"), Outside("\nB id:b dep:a\n"), Keys("u")],
        "can't undo: line 1 → 1 → line 1 would be a dependency cycle; \
         yanked 1 task",
    ),
    // a deleted task whose words stand only in its dependent, which the
    // delete took the link off
    (
        "Old\nB id:b\nB dep:b\nE\n",
        &[Keys("jdd"), Keys("ggyy"), Outside("Old\nNew\n"), Keys("u")],
        "can't undo: the list changed — look again; yanked 1 task",
    ),
    // every one of the same tasks a step held, of which the last yank has
    // one; and none twice when a second step that held them is refused: the
    // three cut, and the copy a paste gave an id of its own
    (
        "Old\nB id:b\nB\nB\nB dep:b\nE\n",
        &[Keys("jVjjdpuggVjy"), Outside("Old\nNew\n"), Keys("<C-r>u")],
        "can't undo: the list changed — look again; yanked 4 tasks",
    ),
    // of three the person yanked, the step held two
    (
        "B id:b\nB\nB\nB\nB\nB dep:b\n",
        &[Keys("VjjdggVjjy"), Outside("New\n"), Keys("u")],
        "can't undo: the list changed — look again; yanked 4 tasks",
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
        "can't undo: the list changed — look again; yanked 4 tasks",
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
        "can't undo: the list changed — look again; yanked 4 tasks",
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
        "can't undo: the list changed — look again; yanked 3 tasks",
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
        "can't undo: the list changed — look again",
    ),
    // but the tags its keys write are not
    (
        "A id:a\nB id:b\n",
        &[
            Keys(":dep 1 on 2<CR>:undep 1 on 2<CR><C-a>gD"),
            Keys(":tag 1 t:2026-09-01 rec:1w<CR>tttxxT"),
            Outside("Now\nB id:b\n"),
            Keys("uuuuuuuuuuu"),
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
        ],
        "can't redo: the list changed — look again; yanked 1 task",
    ),
    // a task that stands with its words leaves the last yank alone
    (
        PAIR,
        &[Keys("yyG<C-a>"), Outside("A id:a\n(B) B id:b\n"), Keys("u")],
        "can't undo: the list changed — look again",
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
    // a text on a loop another writer closed waits for its link to go
    (
        LOOPED,
        &[
            Keys("dd"),
            Outside("\nB id:b dep:a\nC\n"),
            Keys("u"),
            Keys("p"),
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

fn check(rows: &[Row<'_>]) {
    for (todo, steps, said) in rows {
        let dir = workdir(todo);
        let board = Board::default();
        let mut model = started(Deps {
            clipboard: Box::new(board.clone()),
            ..deps(dir.path(), alone())
        });
        let path = dir.path().join("todo.txt");
        let shown = |model: &Model| {
            let said = &model.message;
            (said.text().map(str::to_owned), said.looks())
        };
        let mut message = shown(&model);
        for step in *steps {
            match step {
                Keys(k) => {
                    board.take(&keys(&mut model, k));
                    message = shown(&model);
                }
                Pastes(text) => {
                    board.take(&keys(&mut model, "p"));
                    let list = fs::read_to_string(&path).unwrap();
                    assert_eq!(list, *text, "{todo:?}");
                }
                Outside(text) => {
                    fs::write(&path, text).unwrap();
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
        let said = format!(
            "can't undo: the list changed — look again; yanked {} tasks",
            n + 3
        );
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
            check(&[(&todo, &steps, &said)]);
        }
    }
}

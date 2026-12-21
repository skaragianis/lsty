//! What an undo or a redo names of a task it removed.

use std::fs;

use crate::test_util::{alone, keys, workdir_model};

/// A press of keys, or what another writer does to todo.txt: leaves this
/// text in it, or adds this line to it.
enum Step {
    Keys(&'static str),
    Outside(&'static str),
    Append(&'static str),
}
use Step::{Append, Keys, Outside};

/// A todo.txt, what is done to it, and the message after.
type Row = (&'static str, &'static [Step], &'static str);

const WAITING: &str = "C dep:b started:2026-09-29T0800Z\nB\n";

/// A task claimed by agent2 and two it can wait for; then the first done.
const CLAIMED: &str =
    "P id:p\nQ id:q\nG started:2026-09-29T0800Z owner:agent2\n";
const DONE_P: &str =
    "x 2026-09-29 P id:p\nQ id:q\nG started:2026-09-29T0800Z owner:agent2\n";

/// A removed task is named by its id only where the list read finds it by
/// that id at each undo or redo: another line may have taken the id since,
/// and stand on its line, or have let it go again.
const ROWS: [Row; 9] = [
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

#[test]
fn a_removed_task_is_named_by_its_id_only_where_that_id_finds_it() {
    for (todo, steps, said) in ROWS {
        let (dir, mut model) = workdir_model(todo, alone());
        let path = dir.path().join("todo.txt");
        for step in steps {
            match step {
                Keys(k) => drop(keys(&mut model, k)),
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
        assert_eq!(model.message.text(), Some(said), "{todo:?}");
    }
}

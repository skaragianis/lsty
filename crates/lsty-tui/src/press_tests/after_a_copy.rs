//! The rows of a message after a write over the copy an interrupted move left.

use super::{Board, in_rows::IN_ROWS, keys, watched, write};

/// What is in todo.txt and done.txt, what another program then writes to
/// todo.txt, the keys and the message: the row the copy of an interrupted
/// move had holds another task after the write, and no name is of that row.
type Row = (
    (&'static str, &'static str),
    &'static str,
    &'static str,
    &'static str,
);
/// The same with no done.txt.
pub(super) type Said =
    (&'static str, &'static str, &'static str, &'static str);
const AFTER_A_COPY: [Row; 6] = [
    (
        ("B id:b\n", STOPS),
        "",
        "s:reopen 2 3 4<CR>",
        "2 reopened as 1; finished an interrupted move of 2; 4 reopened as 3; \
         3 stopped: waits for 2",
    ),
    (
        (
            "H id:h dep:b started:2026-09-28T0900Z\n",
            "x 2026-09-01 H id:h dep:b started:2026-09-28T0900Z\nx 2026-09-01 B id:b\n\
         x 2026-09-01 Z pri:A\n",
        ),
        "",
        "s:reopen 2 3 4<CR>",
        "2 reopened as 1; finished an interrupted move of 2; 4 reopened as 3; \
         2 stopped: waits for 3",
    ),
    (
        (
            "A id:a dep:b\n",
            "x 2026-09-01 A id:a dep:b\nx 2026-09-01 B id:b dep:a\n\
         x 2026-09-01 Z pri:A\n",
        ),
        "",
        "s:reopen 2 3 4<CR>",
        "4 → 1 → 4 is a dependency cycle — use <Esc>, then :undep 1 on 4 first",
    ),
    (
        ("B id:b\nQ\n", STOPS),
        "N\nB id:b\nQ\n",
        ":reopen 3 4<CR>",
        "finished an interrupted move of 2; 4 reopened as 4; \
         4 stopped: waits for 2",
    ),
    (
        ("W id:b\nV\n", PASSED),
        "",
        ":set auto_archive<CR>:do 4,1<CR>",
        "3 is already done; 1 done: W; archived to done.txt as 3; \
         finished an interrupted move of 3",
    ),
    (
        ("W id:b\nV\n", PASSED),
        "",
        ":set auto_archive<CR>:wontdo 4,1<CR>",
        "1 won't do: W; archived to done.txt as 3; \
         finished an interrupted move of 3",
    ),
];
const STOPS: &str = "x 2026-09-01 B wontdo:true id:b\n\
    x 2026-09-01 H dep:b started:2026-09-28T0900Z\nx 2026-09-01 Z pri:A\n";
const PASSED: &str = "x 2026-09-01 Z\nx 2026-09-29 W id:b\nx 2026-09-01 Y\n";

/// The rows of `a_message_names_tasks_by_their_place` (no done.txt), those
/// of `IN_ROWS` and these: press the keys, write what another program
/// writes to todo.txt behind the list, press the rest (`|` parts them), and
/// read the message.
pub(super) fn says(rows: impl IntoIterator<Item = Said>) {
    let rows = rows
        .into_iter()
        .chain(IN_ROWS)
        .map(|(todo, o, key, said)| ((todo, ""), o, key, said));
    for ((todo, done), outside, key, said) in rows.chain(AFTER_A_COPY) {
        let name = format!("{key} on {todo:?} {done:?}");
        let (dir, mut model, _opened) =
            watched((todo, done), &Board::default());
        let (first, rest) = key.split_once('|').unwrap_or(("", key));
        keys(&mut model, first);
        if !outside.is_empty() {
            write(&dir, "todo.txt", outside);
        }
        keys(&mut model, rest);
        assert_eq!(model.message.text(), Some(said), "{name}");
    }
}

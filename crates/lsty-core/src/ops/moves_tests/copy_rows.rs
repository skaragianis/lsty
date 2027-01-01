//! The rows for the copy a move goes over: several copies of one id.

use super::{BASE, Case, Code, Op, Toggle};

pub(super) const ARCHIVE: &[Case] = &[
    Case {
        name: "named: twins that all move leave none behind",
        todo: "x 2026-09-28 B id:k\nx 2026-09-27 B id:k\nx 2026-09-27 C\n",
        done: Some("x 2026-09-28 B id:k\n"),
        op: Op::ArchiveNamed,
        refs: "1,2,3",
        want_todo: "\n\n\n",
        want_done: Some(
            "x 2026-09-28 B id:k\nx 2026-09-27 B id:k\nx 2026-09-27 C\n",
        ),
        msgs: &[
            "archived 3 tasks to done.txt",
            "finished an interrupted move of done:1",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "over the copy with the same bytes, not the first",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        want_todo: "",
        want_done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "finished an interrupted move of done:2",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "several copies, none the same bytes: added",
        todo: "x 2026-09-29 B id:k\n",
        done: Some(
            "x 2026-09-27 B id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 B id:k\n",
        ),
        want_todo: "",
        want_done: Some(
            "x 2026-09-27 B id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 C id:k\n\
             x 2026-09-28 B id:k\n\
             x 2026-09-29 B id:k\n",
        ),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 9 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "two lines of the same bytes go over one copy, then add",
        todo: "x 2026-09-28 B id:k\nx 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        want_todo: "",
        want_done: Some(
            "x 2026-09-27 B id:k\nx 2026-09-28 B id:k\nx 2026-09-28 B id:k\n",
        ),
        msgs: &[
            "archived 2 tasks to done.txt",
            "finished an interrupted move of done:2",
            "id:k is on 3 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "an undated done line is no copy of a dated record",
        todo: "x B id:k\n",
        done: Some("x 2026-09-27 B id:k\n"),
        want_todo: "",
        want_done: Some("x 2026-09-27 B id:k\nx B id:k\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "a record left in todo.txt beside the line that goes over its copy",
        todo: "x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n",
        done: Some("x 2026-09-28 B id:k\n"),
        want_todo: "",
        want_done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        msgs: &[
            "archived 2 tasks to done.txt",
            "finished an interrupted move of done:1",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "a named archive of the identical half beside a record is \
               refused",
        todo: "x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n",
        done: Some("x 2026-09-28 B id:k\n"),
        op: Op::ArchiveNamed,
        refs: "2",
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on 1",
            "use lsty id 1 --expect 'B' to give one a new id",
        )),
        msgs: &[
            "archived 1 task to done.txt",
            "finished an interrupted move of id:k",
        ],
        want_todo: "x 2026-09-27 B id:2gx1\n\n",
        want_done: Some("x 2026-09-28 B id:k\n"),
        ..BASE
    },
];

pub(super) const DO: &[Case] = &[
    Case {
        name: "auto-archive over the done copy that is the line written",
        todo: "B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-29 B id:k\n"),
        op: Op::Do(Toggle::Config),
        auto: true,
        want_todo: "\n",
        want_done: Some("x 2026-09-27 B id:k\nx 2026-09-29 B id:k\n"),
        msgs: &[
            "1 done: B",
            "archived to done.txt as done:2",
            "finished an interrupted move of done:2",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "auto-archive over the first copy, the line as it was, before \
               the line written",
        todo: "B id:k\n",
        done: Some("B id:k\nx 2026-09-29 B id:k\n"),
        op: Op::Do(Toggle::Config),
        auto: true,
        want_todo: "\n",
        want_done: Some("x 2026-09-29 B id:k\nx 2026-09-29 B id:k\n"),
        msgs: &[
            "1 done: B",
            "archived to done.txt as done:1",
            "finished an interrupted move of done:1",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "auto-archive keeps two older records of the id",
        todo: "B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        op: Op::Do(Toggle::Config),
        auto: true,
        want_todo: "\n",
        want_done: Some(
            "x 2026-09-27 B id:k\nx 2026-09-28 B id:k\nx 2026-09-29 B id:k\n",
        ),
        msgs: &[
            "1 done: B",
            "archived to done.txt as done:3",
            "id:k is on 3 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "auto-archive takes the first of the line and the done line",
        todo: "B id:k\n",
        done: Some("x 2026-09-29 B id:k\nB id:k\n"),
        op: Op::Do(Toggle::Config),
        auto: true,
        want_todo: "\n",
        want_done: Some("x 2026-09-29 B id:k\nB id:k\n"),
        msgs: &[
            "1 done: B",
            "archived to done.txt as done:1",
            "finished an interrupted move of done:1",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "auto-archive keeps a record of another day",
        todo: "B id:k\n",
        done: Some("x 2026-09-27 B id:k\n"),
        op: Op::Do(Toggle::Config),
        auto: true,
        want_todo: "\n",
        want_done: Some("x 2026-09-27 B id:k\nx 2026-09-29 B id:k\n"),
        msgs: &[
            "1 done: B",
            "archived to done.txt as done:2",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "auto-archive finds the done line behind many of the id",
        todo: "B id:k\n",
        done: Some(TWENTY_ONE),
        op: Op::Do(Toggle::Config),
        auto: true,
        want_todo: "\n",
        want_done: Some(TWENTY_ONE),
        msgs: &[
            "1 done: B",
            "archived to done.txt as done:21",
            "finished an interrupted move of done:21",
            "id:k is on 21 lines of done.txt",
        ],
        ..BASE
    },
];

/// Seven lines of the id, one more than are read for each question.
macro_rules! behind_seven {
    ($($line:literal)*) => {
        concat!(
            "Z id:k\nZ id:k\nZ id:k\nZ id:k\nZ id:k\nZ id:k\nZ id:k\n",
            $($line, "\n"),*
        )
    };
}

/// A done line behind twenty others of the id.
const TWENTY_ONE: &str = concat!(
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
    "x 2026-09-29 B id:k\n",
);

pub(super) const RESTORE: &[Case] = &[
    Case {
        name: "the same done lines behind many of the id",
        todo: behind_seven!(
            "A started:2026-09-28T0800Z id:k"
            "x 2026-09-28 A id:k" "x 2026-09-28 A id:k t:1"
            "x 2026-09-28 (B) A pri:C id:k" "x 2026-09-28 (B) A pri:C id:k t:1"
        ),
        done: Some(concat!(
            "x 2026-09-28 Q id:k\nx 2026-09-28 R id:k\nx 2026-09-28 S id:k\n",
            "x 2026-09-28 A id:k\nx 2026-09-28 (B) A pri:C id:k\n",
        )),
        refs: "done:1,done:2,done:3,done:4,done:5",
        want_todo: behind_seven!(
            "A started:2026-09-28T0800Z id:k"
            "x 2026-09-28 A id:k" "x 2026-09-28 A id:k t:1"
            "x 2026-09-28 (B) A pri:C id:k" "x 2026-09-28 (B) A pri:C id:k t:1"
            "Q id:k" "R id:k" "S id:k"
        ),
        want_done: Some("\n\n\n\n\n"),
        msgs: &[
            "done:1 reopened as 13",
            "done:2 reopened as 14",
            "done:3 reopened as 15",
            "finished an interrupted move of 9",
            "finished an interrupted move of 11",
            "id:k is on 15 lines of todo.txt",
        ],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "lines with no mark, one with its priority before its bytes",
        todo: behind_seven!(
            "(B) A id:k" "A pri:B id:k" "(D) C started:2026-09-28T0800Z id:k"
            "C pri:D id:k" "C pri:D id:k t:1"
        ),
        done: Some(concat!(
            "x 2026-09-28 Q id:k\nx 2026-09-28 R id:k\nx 2026-09-28 S id:k\n",
            "A pri:B id:k\nC pri:D id:k\n",
        )),
        refs: "done:1,done:2,done:3,done:4,done:5",
        want_todo: behind_seven!(
            "(B) A id:k" "A pri:B id:k" "(D) C started:2026-09-28T0800Z id:k"
            "C pri:D id:k" "C pri:D id:k t:1"
            "Q id:k" "R id:k" "S id:k"
        ),
        want_done: Some("\n\n\n\n\n"),
        msgs: &[
            "done:1 reopened as 13",
            "done:2 reopened as 14",
            "done:3 reopened as 15",
            "finished an interrupted move of 8",
            "finished an interrupted move of 11",
            "id:k is on 15 lines of todo.txt",
        ],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "a line with two copies behind many of the id",
        todo: behind_seven!("A id:k t:1" "A id:k t:2"),
        done: Some("x 2026-09-28 A id:k\n"),
        refs: "done:1",
        want_todo: behind_seven!("A id:k t:1" "A id:k t:2" "A id:k"),
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 10", "id:k is on 10 lines of todo.txt"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "a line no claim started is no half of one with a claim first",
        todo: "Fix id:k\nFix id:k\n",
        done: Some(
            "x 2026-09-28 started:2026-09-27T0800Z owner:al Fix id:k\n",
        ),
        refs: "done:1",
        want_todo: "Fix id:k\nFix id:k\nstarted:2026-09-27T0800Z owner:al Fix id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "done:1 reopened as 3; back to al",
            "id:k is on 3 lines of todo.txt",
        ],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "reopen of a done line and of its done copy, beside a record",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        refs: "1,done:2",
        op: Op::Reopen,
        want_todo: "B id:k\n",
        want_done: Some("x 2026-09-27 B id:k\n\n"),
        msgs: &[
            "finished an interrupted move of id:k",
            "1 reopened",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        ..BASE
    },
    Case {
        name: "reopen of a done line with a second id its copy lacks",
        todo: "x 2026-09-28 B id:k id:x\n",
        done: Some("B id:k\n"),
        op: Op::Reopen,
        want_todo: "B id:k id:x\n",
        want_done: Some("\n"),
        msgs: &["finished an interrupted move of id:k", "1 reopened"],
        ..BASE
    },
    Case {
        name: "archive of a done line with a second id over its copy",
        todo: "x 2026-09-28 B id:k id:x\n",
        done: Some("B id:k\n"),
        want_done: Some("x 2026-09-28 B id:k id:x\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "finished an interrupted move of id:k",
        ],
        ..BASE
    },
    Case {
        name: "restore of two done lines, one todo line the copy of both",
        todo: "(B) Fix id:k\n",
        done: Some("x 2026-09-28 (B) Fix id:k\nx 2026-09-27 Fix id:k\n"),
        refs: "done:1,done:2",
        op: Op::Restore(false),
        want_todo: "(B) Fix id:k\nFix id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "finished an interrupted move of 1",
            "done:2 reopened as 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore of a done line with pri:, among several copies",
        todo: "(A) B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k pri:A\n"),
        refs: "done:1,done:2",
        op: Op::Restore(false),
        want_todo: "(A) B id:k\nB id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "done:1 reopened as 2",
            "finished an interrupted move of 1",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore of two copies finishes the move of the line with its bytes",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        refs: "done:1,done:2",
        op: Op::Restore(false),
        want_todo: "x 2026-09-28 B id:k\nB id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "done:1 reopened as 2",
            "finished an interrupted move of 1",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore finishes the move of the line that is the same \
               task, not the first line of the same words",
        todo: "(A) B id:k\nB id:k\n",
        done: Some("x 2026-09-27 B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(A) B id:k\nB id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "reopen of an open line leaves its only done copy",
        todo: "A\nB id:k t:1\n",
        done: Some("x 2026-09-28 B id:k\n"),
        refs: "2",
        op: Op::Reopen,
        want_todo: "A\nB id:k t:1\n",
        want_done: Some("x 2026-09-28 B id:k\n"),
        msgs: &[
            "2 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "a line with a creation date the done line lacks is no half",
        todo: "2026-09-20 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:2",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "restore of copies adds them beside a line with a creation \
               date they lack",
        todo: "2026-09-20 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        refs: "done:1,done:2",
        op: Op::Restore(false),
        want_todo: "2026-09-20 B id:k\nB id:k\nB id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "done:1 reopened as 2",
            "done:2 reopened as 3",
            "id:k is on 3 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore of the done line with the priority word, over the \
               line with the priority",
        todo: "(B) Fix id:k\n",
        done: Some("x 2026-09-28 (B) Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["finished an interrupted move of id:k"],
        ..BASE
    },
    Case {
        name: "restore goes over the line a move once wrote with the first \
               word as its priority, not over another with its words",
        todo: "(C) Fix id:k\n(B) Fix t:1 id:k\n(B) Fix id:k\n",
        done: Some("x 2026-09-28 (B) Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(C) Fix id:k\n(B) Fix t:1 id:k\n(B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 3",
            "id:k is on 3 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "the first word as the priority is no half of a done line \
               with a priority",
        todo: "(B) Fix id:k\n(B) Fix t:1 id:k\n",
        done: Some("x 2026-09-28 (B) Fix id:k pri:A\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(B) Fix id:k\n(B) Fix t:1 id:k\n(A) (B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "nor is it with another priority than the one that comes back",
        todo: "(C) Fix id:k\nFix t:1 id:k\n",
        done: Some("x 2026-09-28 Fix pri:B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(C) Fix id:k\nFix t:1 id:k\n(B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "nor is it with a creation date, which the done line lacks",
        todo: "(B) 2026-09-20 Fix id:k\n(B) Fix t:1 id:k\n",
        done: Some("x 2026-09-28 (B) Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(B) 2026-09-20 Fix id:k\n(B) Fix t:1 id:k\n\
                    2026-09-29 (B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "nor with a date that a text behind a priority does not need",
        todo: "(C) 2026-09-20 (B) Fix id:k\n(C) (B) Fix t:1 id:k\n",
        done: Some("x 2026-09-28 (B) Fix pri:C id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(C) 2026-09-20 (B) Fix id:k\n(C) (B) Fix t:1 id:k\n\
                    (C) (B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "nor when the text after that word needs a date",
        todo: "(B) 2026-09-20 2026-01-01 Fix id:k\n\
               (B) 2026-01-01 2026-01-01 Fix t:1 id:k\n",
        done: Some("x 2026-09-28 (B) 2026-01-01 Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(B) 2026-09-20 2026-01-01 Fix id:k\n\
                    (B) 2026-01-01 2026-01-01 Fix t:1 id:k\n\
                    2026-09-29 (B) 2026-01-01 Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "nor with a date of its own when the text needs none",
        todo: "2026-09-20 (b) Fix id:k\n2026-09-21 (b) Fix id:k\n",
        done: Some("x 2026-09-28 (b) Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "2026-09-20 (b) Fix id:k\n2026-09-21 (b) Fix id:k\n\
                    (b) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "a done line with a creation date has its half with that date, \
               in front of the word",
        todo: "2026-09-02 (B) Fix id:k\n(B) 2026-09-01 Fix id:k\n",
        done: Some("x 2026-09-28 2026-09-01 (B) Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "2026-09-02 (B) Fix id:k\n(B) 2026-09-01 Fix id:k\n\
                    2026-09-01 (B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "restore goes over the copy that keeps the tags that only \
               look like the ones it takes off",
        todo: "B id:k\nB  prix:1 endedx:1 ownerx:1 wontdo:no id:k\n",
        done: Some(
            "x 2026-09-28 B prix:1 endedx:1 ownerx:1 wontdo:true wontdo:no id:k\n",
        ),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "B id:k\nB  prix:1 endedx:1 ownerx:1 wontdo:no id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore goes over the copy that keeps the word that only \
               starts like a tag it takes off",
        todo: "(A) B pri: id:k\nB  pri: id:k\n",
        done: Some("x 2026-09-28 B pri: id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(A) B pri: id:k\nB  pri: id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore goes over the line without a claim, not over a started one before it",
        todo: "Fix started:2026-09-29T0001Z owner:bob id:k\nFix id:k\n",
        done: Some("x 2026-09-28 Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "Fix started:2026-09-29T0001Z owner:bob id:k\nFix id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "a line with an owner or an end but no start is no half",
        todo: "Fix owner:bob id:k\nFix ended:2026-09-29T0001Z id:k\n",
        done: Some("x 2026-09-28 Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "Fix owner:bob id:k\nFix ended:2026-09-29T0001Z id:k\nFix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 3", "id:k is on 3 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "a started line with another word, tag, priority, date or mark is no half",
        todo: "Fix started:2026-09-29T0001Z t:1 id:k\n(A) Fix started:2026-09-29T0001Z id:k\n2026-09-29 Fix started:2026-09-29T0001Z id:k\nx 2026-09-29 Fix started:2026-09-29T0001Z id:k\nFix owner: started:2026-09-29T0001Z id:k\n",
        done: Some("x 2026-09-28 Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "Fix started:2026-09-29T0001Z t:1 id:k\n(A) Fix started:2026-09-29T0001Z id:k\n2026-09-29 Fix started:2026-09-29T0001Z id:k\nx 2026-09-29 Fix started:2026-09-29T0001Z id:k\nFix owner: started:2026-09-29T0001Z id:k\nFix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 6", "id:k is on 6 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "restore goes over the started line with the first word as its priority",
        todo: "(B) Fix started:2026-09-29T0001Z t:1 id:k\n(B) Fix started:2026-09-29T0001Z owner:bob id:k\n",
        done: Some("x 2026-09-28 (B) Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(B) Fix started:2026-09-29T0001Z t:1 id:k\n(B) Fix started:2026-09-29T0001Z owner:bob id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore of a line somebody had goes over the line of whoever took it over",
        todo: "Fix started:2026-09-29T0001Z t:1 id:k\nFix started:2026-09-29T0001Z owner:bob id:k\n",
        done: Some(
            "x 2026-09-28 Fix started:2026-09-28T0800Z owner:al ended:2026-09-28T0900Z id:k\n",
        ),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "Fix started:2026-09-29T0001Z t:1 id:k\nFix started:2026-09-29T0001Z owner:bob id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "the half of a plain line is not the started line of another",
        todo: "Fix started:2026-09-28T0800Z owner:al id:k\nFix id:k\n",
        done: Some(
            "x 2026-09-28 Fix id:k\n\
             x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        refs: "done:1,done:2",
        op: Op::Restore(false),
        want_todo: "Fix started:2026-09-28T0800Z owner:al id:k\nFix id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "finished an interrupted move of 1",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "so it does with a claim in front of that word, over the first of two",
        todo: "(B) Fix started:2026-09-29T0001Z t:1 id:k\n\
               (B) Fix started:2026-09-29T0001Z owner:bob id:k\n\
               (B) Fix started:2026-09-29T0002Z owner:al id:k\n",
        done: Some("x 2026-09-28 owner:al (B) Fix id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "(B) Fix started:2026-09-29T0001Z t:1 id:k\n\
                    (B) Fix started:2026-09-29T0001Z owner:bob id:k\n\
                    (B) Fix started:2026-09-29T0002Z owner:al id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 3 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "reopen of a done line finishes the move of its half, beside \
               another line of the same words",
        todo: "2026-09-05 B id:k\n2026-09-01 B id:k\n",
        done: Some("x 2026-09-28 2026-09-01 B id:k\n"),
        refs: "done:1",
        op: Op::Reopen,
        want_todo: "2026-09-05 B id:k\n2026-09-01 B id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "reopen of a started line leaves its only done copy",
        todo: "Fix started:2026-09-29T0001Z owner:bob id:k\n",
        done: Some("x 2026-09-28 Fix id:k\n"),
        refs: "1",
        op: Op::Reopen,
        want_todo: "Fix started:2026-09-29T0001Z owner:bob id:k\n",
        want_done: Some("x 2026-09-28 Fix id:k\n"),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "reopen of the done line with the claim of a started line \
               finishes its move, beside a record",
        todo: "Fix started:2026-09-28T0800Z owner:al id:k\n",
        done: Some(
            "x 2026-09-27 Fix id:k\n\
             x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        refs: "done:2",
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:1",
            "use lsty id done:1 --expect 'Fix' to give one a new id",
        )),
        want_todo: "Fix started:2026-09-28T0800Z owner:al id:k\n",
        want_done: Some("x 2026-09-27 Fix id:aaaa\n\n"),
        msgs: &["finished an interrupted move of id:k"],
        ..BASE
    },
    Case {
        name: "reopen of a done line too short to have a claim is not of a \
               started line",
        todo: "(B) started:2026-09-29T0001Z owner:bob id:k\n(B) id:k\n",
        done: Some("x 2026-09-28 (B) id:k\n"),
        refs: "done:1",
        op: Op::Reopen,
        want_todo: "(B) started:2026-09-29T0001Z owner:bob id:k\n(B) id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "reopen of the done copy of an interrupted move keeps a record",
        todo: "A\nx 2026-09-28 B id:k\n",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        refs: "2",
        op: Op::Reopen,
        want_todo: "A\nB id:k\n",
        want_done: Some("\nx 2026-09-27 B id:k\n"),
        msgs: &[
            "finished an interrupted move of id:k",
            "2 reopened",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        ..BASE
    },
    Case {
        name: "reopen beside a record of another day keeps it",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\n"),
        op: Op::Reopen,
        want_todo: "B id:k\n",
        want_done: Some("x 2026-09-27 B id:k\n"),
        msgs: &[
            "1 reopened",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        ..BASE
    },
    Case {
        name: "reopen again beside a record of another day keeps it",
        todo: "x 2026-09-29 B id:k\n",
        done: Some("x 2026-09-27 B id:k\n"),
        times: 2,
        op: Op::Reopen,
        want_todo: "B id:k\n",
        want_done: Some("x 2026-09-27 B id:k\n"),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "reopen again takes the identical half and keeps the record",
        todo: "x 2026-09-29 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-29 B id:k\n"),
        times: 2,
        op: Op::Reopen,
        want_todo: "B id:k\n",
        want_done: Some("x 2026-09-27 B id:k\n\n"),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "restore beside a record of another day keeps it",
        todo: "x 2026-09-27 B id:k\n",
        done: Some("x 2026-09-28 B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: "x 2026-09-27 B id:k\nB id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 2", "id:k is on 2 lines of todo.txt"],
        ..BASE
    },
    Case {
        name: "reopen takes the identical half beside two records",
        todo: "x 2026-09-28 B id:k\n",
        done: Some(
            "x 2026-09-27 B id:k\nx 2026-09-28 B id:k\nx 2026-09-26 B id:k\n",
        ),
        op: Op::Reopen,
        want_todo: "B id:k\n",
        want_done: Some("x 2026-09-27 B id:k\n\nx 2026-09-26 B id:k\n"),
        msgs: &[
            "finished an interrupted move of id:k",
            "1 reopened",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore of the identical half beside a record",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        refs: "done:2",
        op: Op::Restore(false),
        want_todo: "x 2026-09-28 B id:k\n",
        want_done: Some("x 2026-09-27 B id:k\n\n"),
        msgs: &[
            "finished an interrupted move of id:k",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        ..BASE
    },
    Case {
        name: "restore of a line both open and done among many takes the \
               first, the open one",
        todo: concat!(
            "Z id:k\nZ id:k\nZ id:k\n",
            "Z id:k\nZ id:k\nZ id:k\n",
            "B id:k\nx 2026-09-28 B id:k\n"
        ),
        done: Some("x 2026-09-28 B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: concat!(
            "Z id:k\nZ id:k\nZ id:k\n",
            "Z id:k\nZ id:k\nZ id:k\n",
            "B id:k\nx 2026-09-28 B id:k\n"
        ),
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 7",
            "id:k is on 8 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "and the done one when that is first",
        todo: concat!(
            "Z id:k\nZ id:k\nZ id:k\n",
            "Z id:k\nZ id:k\nZ id:k\n",
            "x 2026-09-28 B id:k\nB id:k\n"
        ),
        done: Some("x 2026-09-28 B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        want_todo: concat!(
            "Z id:k\nZ id:k\nZ id:k\n",
            "Z id:k\nZ id:k\nZ id:k\n",
            "x 2026-09-28 B id:k\nB id:k\n"
        ),
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 7",
            "id:k is on 8 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "restore of the identical half without a date beside a record",
        todo: "x B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx B id:k\n"),
        refs: "done:2",
        op: Op::Restore(false),
        want_todo: "x B id:k\n",
        want_done: Some("x 2026-09-27 B id:k\n\n"),
        msgs: &[
            "finished an interrupted move of id:k",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        ..BASE
    },
    Case {
        name: "two identical records of the done file are no halves",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-28 B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:2",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "two identical halves beside a record are twins",
        todo: "x 2026-09-28 B id:k\n",
        done: Some(
            "x 2026-09-27 B id:k\nx 2026-09-28 B id:k\nx 2026-09-28 B id:k\n",
        ),
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 3 lines, also on done:1, done:3",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "the second of two halves of their own days is on a third line",
        todo: "x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n",
        done: Some(
            "x 2026-09-28 B id:k\nx 2026-09-27 B id:k\nx 2026-09-27 B id:k\n",
        ),
        refs: "done:1,done:2",
        op: Op::Restore(false),
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:3",
            "use lsty id done:3 --expect 'B' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "the identical half beside an open twin is refused",
        todo: "x 2026-09-28 B id:k\nB id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:1",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        msgs: &[
            "finished an interrupted move of 1",
            "1 reopened",
            "id:k is on 2 lines of todo.txt",
        ],
        want_todo: "B id:k\nB id:k\n",
        want_done: Some("x 2026-09-27 B id:aaaa\n\n"),
        ..BASE
    },
    Case {
        name: "a half of the same day with other bytes beside a record is \
               refused",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k k:1\n"),
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:1",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        want_todo: "B id:k\n",
        want_done: Some("x 2026-09-27 B id:aaaa\n\n"),
        msgs: &["finished an interrupted move of id:k", "1 reopened"],
        ..BASE
    },
];

/// Done lines whose text starts like a stamp, or does once the tags a
/// reopen or a takeover takes off are gone, and the line a reopen gives on
/// 2026-09-29.
pub(super) const STAMP_TEXTS: &[(&str, &str)] = &[
    ("x 2026-09-28 (B) Fix id:k", "2026-09-29 (B) Fix id:k"),
    ("x 2026-09-28 x Fix id:k", "2026-09-29 x Fix id:k"),
    (
        "x 2026-09-28 (B) 2026-01-01 Fix id:k",
        "2026-09-29 (B) 2026-01-01 Fix id:k",
    ),
    (
        "x 2026-09-28 wontdo:true 2026-01-01 Fix id:k",
        "2026-09-29 2026-01-01 Fix id:k",
    ),
    (
        "x 2026-09-28 wontdo:true (B) Fix id:k",
        "2026-09-29 (B) Fix id:k",
    ),
    ("x 2026-09-28 pri:A (B) Fix id:k", "(A) (B) Fix id:k"),
    (
        "x 2026-09-28 pri:A 2026-01-01 Fix id:k",
        "(A) 2026-09-29 2026-01-01 Fix id:k",
    ),
    ("x (A) 2026-09-28 x Fix id:k", "(A) x Fix id:k"),
    (
        "x 2026-09-28 owner:al (B) Fix started:2026-09-27T0800Z id:k",
        "owner:al (B) Fix started:2026-09-27T0800Z id:k",
    ),
];

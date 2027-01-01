//! The rows for a move of a task that waits or is on a loop.

use super::{BASE, Case, Code, Op};

const REOPENED: (Code, &str, &str) = (
    Code::Cycle,
    "1 → 2 → 1 is a dependency cycle",
    "use lsty undep 1 on 2 first",
);

const HELD: &str = "C id:c\nx 2026-09-28 B id:b dep:c \
                    started:2026-09-28T0800Z owner:agent1\n";
const HELD_COPY: Option<&str> =
    Some("B id:b dep:c started:2026-09-28T0800Z owner:agent2\n");
const HELD_SAID: &[&str] = &[
    "finished an interrupted move of id:b",
    "2 reopened",
    "2 stopped: waits for 1 (was claimed by agent1)",
];

pub(super) const ROWS: &[Case] = &[
    Case {
        name: "archive of the done task of a loop",
        todo: "x 2026-09-28 A id:a dep:b\nB id:b dep:a\n",
        want_todo: "B id:b dep:a\n",
        want_done: Some("x 2026-09-28 A id:a dep:b\n"),
        msgs: &["archived 1 task to done.txt"],
        renumbered: true,
        ..BASE
    },
    // the write finishes the move alone: the loop was there
    Case {
        name: "restore of the copy of an interrupted move on a cycle",
        todo: "R id:p dep:p\n",
        done: Some("x 2026-09-28 R id:p dep:p\n"),
        refs: "done:1",
        want_todo: "R id:p dep:p\n",
        want_done: Some("\n"),
        msgs: &["finished an interrupted move of id:p"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "reopen of the copy of an interrupted move on a cycle",
        todo: "R id:p dep:p\n",
        done: Some("x 2026-09-28 R id:p dep:p\n"),
        refs: "done:1",
        want_todo: "R id:p dep:p\n",
        want_done: Some("\n"),
        msgs: &["finished an interrupted move of id:p"],
        op: Op::Reopen,
        ..BASE
    },
    // the text is the copy's, but the task it is given to was done
    Case {
        name: "reopen of a done task on a cycle by its open copy",
        todo: "x 2026-09-28 A id:a dep:b\nB id:b dep:a\n",
        done: Some("A id:a dep:b\n"),
        refs: "done:1",
        err: Some(REOPENED),
        op: Op::Reopen,
        ..BASE
    },
    Case {
        name: "reopen of a done task on a cycle that has an open copy",
        todo: "x 2026-09-28 A id:a dep:b\nB id:b dep:a\n",
        done: Some("A id:a dep:b\n"),
        refs: "1",
        err: Some(REOPENED),
        op: Op::Reopen,
        ..BASE
    },
    // a `dep:` of the task is not new, though the copy lacks it
    Case {
        name: "reopen of a task on a done loop, its copy with fewer deps",
        todo: "x 2026-09-28 A id:a dep:b dep:d\nx 2026-09-28 D id:d dep:a\n\
               B id:b\n",
        done: Some("A id:a dep:b\n"),
        want_todo: "A id:a dep:b dep:d\nx 2026-09-28 D id:d dep:a\nB id:b\n",
        want_done: Some("\n"),
        msgs: &["finished an interrupted move of id:a", "1 reopened"],
        op: Op::Reopen,
        ..BASE
    },
    Case {
        name: "archive of a task on a loop over its copy with other deps",
        todo: "(B) A id:a dep:b\nx 2026-09-28 B id:b dep:a\n",
        done: Some("B id:b dep:b\n"),
        want_todo: "(B) A id:a dep:b\n",
        want_done: Some("x 2026-09-28 B id:b dep:a\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "finished an interrupted move of id:b",
        ],
        ..BASE
    },
    // the claim that ends is the task's, not its copy's
    Case {
        name: "reopen of a task that waits, its copy another's",
        todo: HELD,
        done: HELD_COPY,
        refs: "2",
        want_todo: "C id:c\nB id:b dep:c\n",
        want_done: Some("\n"),
        msgs: HELD_SAID,
        op: Op::Reopen,
        ..BASE
    },
    Case {
        name: "reopen by its copy of a task that waits, the copy another's",
        todo: HELD,
        done: HELD_COPY,
        refs: "done:1",
        want_todo: "C id:c\nB id:b dep:c\n",
        want_done: Some("\n"),
        msgs: HELD_SAID,
        op: Op::Reopen,
        ..BASE
    },
    Case {
        name: "restore of a task that an open one waits for and it for that",
        todo: "B id:b dep:h\n",
        done: Some("x 2026-09-28 H id:h dep:b\n"),
        refs: "done:1",
        err: Some((
            Code::Cycle,
            "done:1 → 1 → done:1 is a dependency cycle",
            "use lsty undep 1 on done:1 first",
        )),
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "restore of a prerequisite stops what waits for it",
        todo: "B dep:a started:2026-09-29T0800Z\n",
        done: Some("x 2026-09-28 A id:a\n"),
        refs: "done:1",
        want_todo: "B dep:a\nA id:a\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 2", "1 stopped: waits for 2"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "restore of a started task that waits stops it",
        todo: "A id:a\n",
        done: Some("x 2026-09-28 B dep:a started:2026-09-29T0800Z\n"),
        refs: "done:1",
        want_todo: "A id:a\nB dep:a\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 2", "2 stopped: waits for 1"],
        op: Op::Restore(false),
        ..BASE
    },
    // archived without its mark: its text is not changed, and it is open
    Case {
        name: "reopen of an unmarked archived task that waits for itself",
        todo: "",
        done: Some("T10 id:c dep:c\n"),
        refs: "done:1",
        err: Some((Code::Cycle, "done:1 → done:1 is a dependency cycle", "")),
        op: Op::Reopen,
        ..BASE
    },
    Case {
        name: "restore of an unmarked archived task that waits for itself",
        todo: "",
        done: Some("T10 id:c dep:c\n"),
        refs: "done:1",
        err: Some((Code::Cycle, "done:1 → done:1 is a dependency cycle", "")),
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "reopen of an unmarked archived task that an open one waits for",
        todo: "U id:d dep:c\n",
        done: Some("T10 id:c dep:d\n"),
        refs: "done:1",
        err: Some((
            Code::Cycle,
            "done:1 → 1 → done:1 is a dependency cycle",
            "use lsty undep 1 on done:1 first",
        )),
        op: Op::Reopen,
        ..BASE
    },
];

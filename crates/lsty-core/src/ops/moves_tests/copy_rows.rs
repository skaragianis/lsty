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
        name: "reopen of a done line and of its done copy, over another copy",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-28 B id:k\n"),
        refs: "1,done:2",
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:1",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        want_todo: "B id:k\n",
        msgs: &["finished an interrupted move of id:k", "1 reopened"],
        want_done: Some("x 2026-09-27 B id:aaaa\n\n"),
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
        name: "reopen of an open line finishes the move of its only done copy",
        todo: "A\nB id:k t:1\n",
        done: Some("x 2026-09-28 B id:k\n"),
        refs: "2",
        op: Op::Reopen,
        want_todo: "A\nB id:k t:1\n",
        want_done: Some("\n"),
        msgs: &["finished an interrupted move of id:k"],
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
        name: "reopen of a line with the priority, over its done word",
        todo: "(B) Fix id:k\n",
        done: Some("x 2026-09-28 (B) Fix id:k\n"),
        refs: "1",
        op: Op::Reopen,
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
        name: "reopen of the open half finishes the move, beside another \
               line of the same words",
        todo: "2026-09-05 B id:k\n2026-09-01 B id:k\n",
        done: Some("x 2026-09-28 2026-09-01 B id:k\n"),
        refs: "2",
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
        name: "reopen of two lines with one half gives it to the first",
        todo: "B id:k\nB id:k\n",
        done: Some("x 2026-09-28 B id:k\n"),
        refs: "1,2",
        op: Op::Reopen,
        want_todo: "B id:k\nB id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 1",
            "2 is already open",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "reopen of that other line finishes nothing",
        todo: "2026-09-05 B id:k\n2026-09-01 B id:k\n",
        done: Some("x 2026-09-28 2026-09-01 B id:k\n"),
        refs: "1",
        op: Op::Reopen,
        want_todo: "2026-09-05 B id:k\n2026-09-01 B id:k\n",
        want_done: Some("x 2026-09-28 2026-09-01 B id:k\n"),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of todo.txt",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "nor does reopen of a started line, beside the one that fits \
               with its claim",
        todo: "Fix it started:2026-09-29T0001Z owner:bob id:k\nFix it id:k\n",
        done: Some("x 2026-09-28 Fix it id:k\n"),
        refs: "1",
        op: Op::Reopen,
        want_todo: "\
                    Fix it started:2026-09-29T0001Z owner:bob id:k\nFix it id:k\n",
        want_done: Some("x 2026-09-28 Fix it id:k\n"),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of todo.txt",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "reopen of the line of a takeover finishes its move",
        todo: "Fix t:1 id:k\nFix started:2026-09-29T0001Z owner:bob id:k\n",
        done: Some("x 2026-09-28 Fix id:k\n"),
        refs: "2",
        op: Op::Reopen,
        want_todo: "Fix t:1 id:k\nFix started:2026-09-29T0001Z owner:bob id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "and so beside a line that another claim keeps from being \
               the half",
        todo: "Fix started:2026-09-29T0001Z owner:bob id:k\n\
               Fix started:2026-09-29T0002Z owner:al id:k\n",
        done: Some(
            "x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        refs: "1",
        op: Op::Reopen,
        want_todo: "Fix started:2026-09-29T0001Z owner:bob id:k\n\
                    Fix started:2026-09-29T0002Z owner:al id:k\n",
        want_done: Some("\n"),
        msgs: &[
            "finished an interrupted move of 1",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "reopen of a started line finishes the move of the done line \
               with its claim",
        todo: "Fix started:2026-09-28T0800Z owner:al id:k\n",
        done: Some(
            "x 2026-09-27 Fix id:k\n\
             x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        refs: "1",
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
        name: "but not when two done lines have its claim, whatever else \
               stands between them",
        todo: "Fix started:2026-09-28T0800Z owner:al id:k\n",
        done: Some(
            "x 2026-09-26 Fix started:2026-09-28T0800Z owner:al id:k\n\
             x 2026-09-27 Fix id:k\n\
             x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        refs: "1",
        op: Op::Reopen,
        want_todo: "Fix started:2026-09-28T0800Z owner:al id:k\n",
        want_done: Some(
            "x 2026-09-26 Fix started:2026-09-28T0800Z owner:al id:k\n\
             x 2026-09-27 Fix id:k\n\
             x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 3 lines of done.txt",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "nor when one of the two that fit but for their claims has \
               another open line as its half",
        todo: "Fix started:2026-09-29T0001Z owner:bob id:k\nFix id:k\n",
        done: Some(
            "x 2026-09-27 Fix id:k\n\
             x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        refs: "1",
        op: Op::Reopen,
        want_todo: "Fix started:2026-09-29T0001Z owner:bob id:k\nFix id:k\n",
        want_done: Some(
            "x 2026-09-27 Fix id:k\n\
             x 2026-09-28 Fix started:2026-09-28T0800Z owner:al id:k\n",
        ),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of todo.txt",
            "id:k is on 2 lines of done.txt",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "nor when two done lines fit but for their claims",
        todo: "Fix started:2026-09-29T0001Z owner:bob id:k\n",
        done: Some("x 2026-09-27 Fix id:k\nx 2026-09-28 Fix id:k\n"),
        refs: "1",
        op: Op::Reopen,
        want_todo: "Fix started:2026-09-29T0001Z owner:bob id:k\n",
        want_done: Some("x 2026-09-27 Fix id:k\nx 2026-09-28 Fix id:k\n"),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of done.txt",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "nor when its half is another line, too short to have a claim",
        todo: "(B) started:2026-09-29T0001Z owner:bob id:k\n(B) id:k\n",
        done: Some("x 2026-09-28 (B) id:k\n"),
        refs: "1",
        op: Op::Reopen,
        want_todo: "(B) started:2026-09-29T0001Z owner:bob id:k\n(B) id:k\n",
        want_done: Some("x 2026-09-28 (B) id:k\n"),
        msgs: &[
            "1 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of todo.txt",
        ],
        no_op: true,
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

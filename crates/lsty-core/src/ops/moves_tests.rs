use std::{cell::Cell, fs, io, path::Path as FsPath, time::Duration};

use rustix::io::Errno;

use super::{
    Actor, AddParams, ClaimOpts, DoOpts, Env, LIST_CHANGED, NextParams,
    Outcome, Toggle, UndoRecord, add, archive, archive_named, del, finish, id,
    landing::{list_changed, same},
    lands, next_start, parse_refs, reopen, report, restore,
    run::{self, run},
    test_util::{Dir, Order, folder, lines, parts, said},
    tx::{Tx, gone},
};
use crate::{
    discover::{FileState, Found},
    errs::{self, Code, Error, Field, Lsty, Msg, Result, Source},
    fsio::{self, Hooks},
    list::{Snapshot, SortField},
    lock::{Mode, tests::held_lock},
    query::Query,
};

mod copy_rows;
pub(super) mod held;
mod loop_rows;
mod settled_elsewhere;

const B: &str = "x 2026-09-28 B";
const C: &str = "x 2026-09-27 C";
const Z: &str = "x 2026-09-01 Z";

#[derive(Clone, Copy)]
enum Op {
    Archive,
    ArchiveNamed,
    Do(Toggle),
    Restore(bool),
    Reopen,
    Del,
    Id(Option<&'static str>),
    Next,
    Report,
}

fn apply(env: &Env<'_>, op: Op, refs: &str) -> Result<Outcome> {
    let targets = parse_refs(refs)?;
    match op {
        Op::Archive => archive(env),
        Op::ArchiveNamed => archive_named(env, &targets),
        Op::Do(archive) => {
            let opts = DoOpts {
                archive,
                ..DoOpts::default()
            };
            finish(env, &targets, opts)
        }
        Op::Restore(takeover) => {
            restore(env, &targets, ClaimOpts { takeover })
        }
        Op::Reopen => reopen(env, &targets, ClaimOpts::default()),
        Op::Del => del(env, &targets, ClaimOpts::default()),
        Op::Id(chosen) => id(env, &targets, chosen),
        Op::Next => {
            let params = NextParams {
                filter: Query::default(),
                sort: SortField::File,
            };
            next_start(env, &params).map(|started| started.outcome)
        }
        Op::Report => report(env),
    }
}

/// Runs `op` `times` times and gives the last outcome.
fn repeat(env: &Env<'_>, op: Op, refs: &str, times: usize) -> Outcome {
    let mut last = None;
    for _ in 0..times {
        last = Some(apply(env, op, refs).expect("operation"));
    }
    last.expect("one run")
}

/// The done file, or `None` when there is none: an empty one is `Some`,
/// and a file that cannot be read fails the test.
pub(super) fn read_done(dir: &Dir) -> Option<String> {
    match fs::read(&dir.found.done) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        read => Some(String::from_utf8(read.expect("read")).expect("utf8")),
    }
}

struct Case {
    name: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    op: Op,
    auto: bool,
    agent: &'static str,
    refs: &'static str,
    times: usize,
    want_todo: &'static str,
    want_done: Option<&'static str>,
    msgs: &'static [&'static str],
    /// The refusal of the operation, which writes nothing. With `msgs`,
    /// its hint is then run as printed, and the operation again, which
    /// leaves `want_todo` and `want_done` and says `msgs`.
    err: Option<(Code, &'static str, &'static str)>,
    no_op: bool,
    renumbered: bool,
}

const BASE: Case = Case {
    name: "",
    todo: "",
    done: None,
    op: Op::Archive,
    auto: false,
    agent: "",
    refs: "1",
    times: 1,
    want_todo: "",
    want_done: None,
    msgs: &[],
    err: None,
    no_op: false,
    renumbered: false,
};

/// A refused operation says `want` and writes nothing.
fn check_refused(
    case: &Case,
    dir: &Dir,
    env: &Env<'_>,
    want: (Code, &str, &str),
) {
    let name = case.name;
    let err = apply(env, case.op, case.refs).unwrap_err();
    assert_eq!(parts(&err), want, "{name}");
    if let Some(Field::Refs(refs)) = err.field("refs") {
        assert!(refs.is_sorted_by_key(|r| r.nr), "{name}: refs");
    }
    assert_eq!(dir.todo(), case.todo, "{name}: todo");
    assert_eq!(read_done(dir).as_deref(), case.done, "{name}: done");
}

/// Runs `hint`, `use lsty id REF --expect 'TEXT' to give one a new id`.
fn follow(env: &Env<'_>, hint: &str) {
    let args = hint.strip_prefix("use lsty id ");
    let args = args.and_then(|h| h.strip_suffix(" to give one a new id"));
    let (at, text) =
        args.and_then(|a| a.split_once(" --expect '")).expect(hint);
    let mut targets = parse_refs(at).expect(hint);
    targets[0].set_expect(text.strip_suffix('\'').expect(hint), false);
    id(env, &targets, None).expect(hint);
}

fn check(case: &Case) {
    let mut dir = folder(case.todo, case.done);
    dir.config.auto_archive = case.auto;
    let mut env = dir.env();
    env.actor = Actor::named(case.agent).expect("actor");
    let name = case.name;
    if let Some(want) = case.err {
        check_refused(case, &dir, &env, want);
        if case.msgs.is_empty() {
            return;
        }
        follow(&env, want.2);
    }
    let out = repeat(&env, case.op, case.refs, case.times);
    assert_eq!(dir.plain_todo(), case.want_todo, "{name}: todo");
    assert_eq!(read_done(&dir).as_deref(), case.want_done, "{name}: done");
    assert_eq!(out.messages(), said(case.msgs), "{name}: messages");
    assert_eq!(out.no_op(), case.no_op, "{name}: no-op");
    assert_eq!(out.renumbered(), case.renumbered, "{name}: renumbered");
}

const ARCHIVE_ROWS: &[Case] = &[
    Case {
        name: "archive with a blank line",
        todo: "A\nx 2026-09-28 B\n\nx 2026-09-27 C\nD\n",
        done: Some("x 2026-09-01 Z\n"),
        want_todo: "A\nD\n",
        want_done: Some("x 2026-09-01 Z\nx 2026-09-28 B\nx 2026-09-27 C\n"),
        msgs: &["archived 2 tasks to done.txt", "removed 1 blank line"],
        renumbered: true,
        ..BASE
    },
    Case {
        name: "archive again",
        todo: "A\nx 2026-09-28 B\n\nx 2026-09-27 C\nD\n",
        done: Some("x 2026-09-01 Z\n"),
        times: 2,
        want_todo: "A\nD\n",
        want_done: Some("x 2026-09-01 Z\nx 2026-09-28 B\nx 2026-09-27 C\n"),
        msgs: &["nothing to archive"],
        no_op: true,
        ..BASE
    },
    Case {
        name: "blank lines without a done file",
        todo: "A\n\nB\n",
        want_todo: "A\nB\n",
        msgs: &["removed 1 blank line"],
        renumbered: true,
        ..BASE
    },
    Case {
        name: "done file keeps its blank lines",
        todo: "A\n\nB\n",
        done: Some("x 2026-09-01 Z\n\n\nx 2026-09-28 B\n"),
        want_todo: "A\nB\n",
        want_done: Some("x 2026-09-01 Z\n\n\nx 2026-09-28 B\n"),
        msgs: &["removed 1 blank line"],
        renumbered: true,
        ..BASE
    },
    Case {
        name: "a done file without a final newline ends with one",
        todo: "A\nx 2026-09-28 B",
        done: Some("x 2026-09-01 Z"),
        want_todo: "A\n",
        want_done: Some("x 2026-09-01 Z\nx 2026-09-28 B\n"),
        msgs: &["archived 1 task to done.txt"],
        ..BASE
    },
    Case {
        name: "auto-archive onto files without a final newline",
        todo: "A\nB",
        done: Some("x 2026-09-01 Z"),
        op: Op::Do(Toggle::Config),
        auto: true,
        refs: "2",
        want_todo: "A\n",
        want_done: Some("x 2026-09-01 Z\nx 2026-09-29 B\n"),
        msgs: &["2 done: B", "archived to done.txt as done:2"],
        ..BASE
    },
    Case {
        name: "done file created",
        todo: "x 2026-09-28 B\n",
        want_todo: "",
        want_done: Some("x 2026-09-28 B\n"),
        msgs: &["archived 1 task to done.txt"],
        ..BASE
    },
    Case {
        name: "a record of another day is kept",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-27 B id:k\nx 2026-09-01 Z\n"),
        want_todo: "",
        want_done: Some(
            "x 2026-09-27 B id:k\nx 2026-09-01 Z\nx 2026-09-28 B id:k\n",
        ),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "a line that only shares the id is kept",
        todo: "x 2026-09-28 B id:k\n",
        done: Some("x 2026-09-01 Old id:k\nx 2026-09-01 Z\n"),
        want_todo: "",
        want_done: Some(
            "x 2026-09-01 Old id:k\nx 2026-09-01 Z\nx 2026-09-28 B id:k\n",
        ),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "an older record with a date word is kept",
        todo: "x 2026-09-29 2026-09-01 2026-08-01 Fix id:k\n",
        done: Some("x 2026-09-28 Fix id:k\n"),
        want_todo: "",
        want_done: Some(
            "x 2026-09-28 Fix id:k\n\
             x 2026-09-29 2026-09-01 2026-08-01 Fix id:k\n",
        ),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "a line with other projects and contexts is kept",
        todo: "x 2026-09-28 +proj id:k\n",
        done: Some("x 2026-09-01 @other +x id:k\n"),
        want_todo: "",
        want_done: Some(
            "x 2026-09-01 @other +x id:k\nx 2026-09-28 +proj id:k\n",
        ),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "auto-archive keeps a line that only shares the id",
        todo: "A id:k\n",
        done: Some("x 2026-09-01 Old id:k\n"),
        op: Op::Do(Toggle::Config),
        auto: true,
        refs: "1",
        want_todo: "\n",
        want_done: Some("x 2026-09-01 Old id:k\nx 2026-09-29 A id:k\n"),
        msgs: &[
            "1 done: A",
            "archived to done.txt as done:2",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Case {
        name: "a done task whose id a line that stays has is left",
        todo: "x 2026-09-28 B id:k\nB id:k\nx 2026-09-27 C\n",
        want_todo: "x 2026-09-28 B id:k\nB id:k\n",
        want_done: Some("x 2026-09-27 C\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines; left in todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "named: a twin is left and the others move",
        todo: "x 2026-09-28 B id:k\nB id:k\nx 2026-09-27 C\n",
        op: Op::ArchiveNamed,
        refs: "1,3",
        want_todo: "x 2026-09-28 B id:k\nB id:k\n\n",
        want_done: Some("x 2026-09-27 C\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines; left in todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "named: a done twin whose twin is not named is left",
        todo: "x 2026-09-28 B id:k\nx 2026-09-28 B id:k\nx 2026-09-27 C\n",
        op: Op::ArchiveNamed,
        refs: "1,3",
        want_todo: "x 2026-09-28 B id:k\nx 2026-09-28 B id:k\n\n",
        want_done: Some("x 2026-09-27 C\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines; left in todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "named: only a twin is refused",
        todo: "x 2026-09-28 B id:old/key\nB id:old/key\nx 2026-09-27 C\n",
        op: Op::ArchiveNamed,
        refs: "1",
        err: Some((
            Code::Ambiguous,
            "id:old/key is on 2 lines, also on 2",
            TWIN_HINT,
        )),
        ..BASE
    },
    Case {
        name: "named: the hint quotes the line for the shell",
        todo: "x 2026-09-28 B it's id:k\nA id:k\n",
        op: Op::ArchiveNamed,
        refs: "1",
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on 2",
            "use lsty id 1 --expect 'B it'\\''s' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "named: over the copy of an interrupted move, the same bytes",
        todo: "x 2026-09-28 B id:k\nB id:k\n",
        done: Some("x 2026-09-28 B id:k\n"),
        op: Op::ArchiveNamed,
        refs: "1",
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on 2",
            "use lsty id 2 --expect 'B' to give one a new id",
        )),
        want_todo: "\nB\n",
        want_done: Some("x 2026-09-28 B id:k\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "finished an interrupted move of id:k",
        ],
        ..BASE
    },
    Case {
        name: "named: the first of two ids is told, whichever has a copy",
        todo: "x 2026-09-28 J id:j\nJ id:j\nx 2026-09-28 B id:k\nB id:k\n",
        done: Some("x 2026-09-27 B id:k\n"),
        op: Op::ArchiveNamed,
        refs: "1,3",
        err: Some((
            Code::Ambiguous,
            "id:j is on 2 lines, also on 2",
            "use lsty id 1 --expect 'J' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "a twin is left beside the copy of an interrupted move",
        todo: "x 2026-09-28 B id:k\nB id:k\nx 2026-09-27 C\n",
        done: Some("x 2026-09-28 B id:k\n"),
        want_todo: "x 2026-09-28 B id:k\nB id:k\n",
        want_done: Some("x 2026-09-28 B id:k\nx 2026-09-27 C\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "id:k is on 2 lines; left in todo.txt",
        ],
        ..BASE
    },
    Case {
        name: "named: the hint spells the line as --expect reads it",
        todo: "x 2026-09-28 B\u{85}c\u{b}\u{a0}d id:k\nA id:k\n",
        op: Op::ArchiveNamed,
        refs: "1",
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on 2",
            "use lsty id 1 --expect 'B\u{fffd}c d' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "named: a twin only in the done file is spelled done:N",
        todo: "A\n",
        done: Some("x 2026-09-01 B id:k\nx 2026-09-02 C id:k\n"),
        op: Op::ArchiveNamed,
        refs: "id:k",
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "dependent kept",
        todo: "A id:a\nx 2026-09-28 B dep:a\n",
        want_todo: "A id:a\n",
        want_done: Some("x 2026-09-28 B dep:a\n"),
        msgs: &["archived 1 task to done.txt"],
        ..BASE
    },
    Case {
        name: "named: the done ones move, blank lines stay",
        todo: "A\nx 2026-09-28 B\n\nx 2026-09-27 C\nD\n",
        done: Some("x 2026-09-01 Z\n"),
        op: Op::ArchiveNamed,
        refs: "1,2,4,5,2",
        want_todo: "A\n\n\n\nD\n",
        want_done: Some("x 2026-09-01 Z\nx 2026-09-28 B\nx 2026-09-27 C\n"),
        msgs: &["archived 2 tasks to done.txt", "2 tasks not done"],
        ..BASE
    },
    Case {
        name: "named: an archived one is passed over",
        todo: "x 2026-09-28 B\nC\n",
        done: Some("x 2026-09-01 Z\n"),
        op: Op::ArchiveNamed,
        refs: "1,2,done:1",
        want_todo: "\nC\n",
        want_done: Some("x 2026-09-01 Z\nx 2026-09-28 B\n"),
        msgs: &[
            "archived 1 task to done.txt",
            "1 task not done",
            "1 task already archived",
        ],
        ..BASE
    },
    Case {
        name: "named: none done moves nothing",
        todo: "A\n",
        done: Some("x 2026-09-01 Z\n"),
        op: Op::ArchiveNamed,
        refs: "1",
        want_todo: "A\n",
        want_done: Some("x 2026-09-01 Z\n"),
        msgs: &["nothing to archive", "1 task not done"],
        no_op: true,
        ..BASE
    },
    Case {
        name: "blocker archived",
        todo: "x 2026-09-28 A id:a\nB dep:a\n",
        want_todo: "B dep:a\n",
        want_done: Some("x 2026-09-28 A id:a\n"),
        msgs: &["archived 1 task to done.txt"],
        renumbered: true,
        ..BASE
    },
];

#[test]
fn archive_rows() {
    for case in ARCHIVE_ROWS.iter().chain(copy_rows::ARCHIVE) {
        check(case);
    }
}

#[test]
fn archive_tasks_and_before() {
    let dir = folder(lines(&["A", B, "", C, "D"]), Some(&lines(&[Z])));
    let out = archive(&dir.env()).unwrap();
    let after: Vec<_> = out
        .tasks_after()
        .map(|i| (i.source(), i.nr().get()))
        .collect();
    assert_eq!(after, [(Source::Done, 2), (Source::Done, 3)]);
    let before: Vec<_> = out
        .tasks_before()
        .map(|i| (i.source(), i.nr().get()))
        .collect();
    assert_eq!(before, [(Source::Todo, 2), (Source::Todo, 4)]);
}

/// Counts the renames.
#[derive(Default)]
struct Renames(Cell<usize>);

impl Hooks for Renames {
    fn before_rename(&self, _: &FsPath) -> io::Result<()> {
        self.0.set(self.0.get() + 1);
        Ok(())
    }
}

#[test]
fn archive_with_nothing_to_do_writes_nothing() {
    let dir = folder("A\n", Some(&lines(&[Z])));
    let hooks = Renames::default();
    let mut env = dir.env();
    env.hooks = &hooks;
    let out = archive(&env).unwrap();
    assert!(out.no_op() && out.undo().is_none());
    assert_eq!(hooks.0.get(), 0);
    assert_eq!(out.messages(), said(&["nothing to archive"]));
}

const TWIN_HINT: &str = "use lsty id 1 --expect 'B' to give one a new id";
const TWIN_DONE_HINT: &str =
    "use lsty id done:1 --expect 'B' to give one a new id";

const DO_ROWS: &[Case] = &[
    Case {
        name: "auto-archive refuses to leave a line with the id behind",
        todo: "B id:k\nB id:k\n",
        op: Op::Do(Toggle::Config),
        auto: true,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on 2",
            TWIN_HINT,
        )),
        ..BASE
    },
    Case {
        name: "auto-archive over the copy of an interrupted move, same bytes",
        todo: "B id:k\nB id:k\n",
        done: Some("x 2026-09-29 B id:k\n"),
        op: Op::Do(Toggle::Config),
        refs: "2",
        auto: true,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on 1",
            TWIN_HINT,
        )),
        want_todo: "B id:2gx1\n\n",
        want_done: Some("x 2026-09-29 B id:k\n"),
        msgs: &[
            "2 done: B",
            "archived to done.txt as done:1",
            "finished an interrupted move of id:k",
        ],
        ..BASE
    },
    Case {
        name: "auto-archive over the copy of an interrupted move, other bytes",
        todo: "B id:k\nB id:k\n",
        done: Some("x 2026-09-28 B id:k\n"),
        op: Op::Do(Toggle::Config),
        refs: "2",
        auto: true,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on 1",
            "use lsty id 2 --expect 'B' to give one a new id",
        )),
        want_todo: "B id:k\n\n",
        want_done: Some("x 2026-09-28 B id:k\nx 2026-09-29 B id:aaaa\n"),
        msgs: &["2 done: B", "archived to done.txt as done:2"],
        ..BASE
    },
    Case {
        name: "auto archive",
        todo: "A\nB\nC\n",
        auto: true,
        refs: "2",
        want_todo: "A\n\nC\n",
        want_done: Some("x 2026-09-29 B\n"),
        msgs: &["2 done: B", "archived to done.txt as done:1"],
        op: Op::Do(Toggle::Config),
        ..BASE
    },
    Case {
        name: "do again",
        todo: "A\nB\nC\n",
        auto: true,
        refs: "2",
        times: 2,
        want_todo: "A\n\nC\n",
        want_done: Some("x 2026-09-29 B\n"),
        msgs: &["2 already gone"],
        no_op: true,
        op: Op::Do(Toggle::Config),
        ..BASE
    },
    Case {
        name: "by id again",
        todo: "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        auto: true,
        agent: "agent1",
        refs: "id:a",
        times: 2,
        want_todo: "\n",
        want_done: Some(
            "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
             ended:2026-09-29T0900Z id:a\n",
        ),
        msgs: &["a is already done"],
        no_op: true,
        op: Op::Do(Toggle::Config),
        ..BASE
    },
    Case {
        name: "no-archive wins",
        todo: "A\n",
        auto: true,
        want_todo: "x 2026-09-29 A\n",
        msgs: &["1 done: A"],
        op: Op::Do(Toggle::Off),
        ..BASE
    },
    Case {
        name: "archive flag wins",
        todo: "A\n",
        want_todo: "\n",
        want_done: Some("x 2026-09-29 A\n"),
        msgs: &["1 done: A", "archived to done.txt as done:1"],
        op: Op::Do(Toggle::On),
        ..BASE
    },
    Case {
        name: "spawn below the blank",
        todo: "A rec:1w\nB\n",
        auto: true,
        want_todo: "\n2026-09-29 A rec:1w due:2026-10-06\nB\n",
        want_done: Some("x 2026-09-29 A rec:1w\n"),
        msgs: &[
            "1 done: A",
            "archived to done.txt as done:1",
            "2 next: A (due 2026-10-06)",
        ],
        renumbered: true,
        op: Op::Do(Toggle::Config),
        ..BASE
    },
    Case {
        name: "a rec: line of the done file turns archiving off",
        todo: "A\n",
        done: Some("x 2026-09-01 Z\nOther rec:1w\n"),
        auto: true,
        refs: "1,done:2",
        want_todo: "x 2026-09-29 A\n2026-09-29 Other rec:1w due:2026-10-06\n",
        want_done: Some("x 2026-09-01 Z\nx 2026-09-29 Other rec:1w\n"),
        msgs: &[
            "1 done: A",
            "done:2 done: Other",
            "2 next: Other (due 2026-10-06)",
        ],
        op: Op::Do(Toggle::Config),
        ..BASE
    },
    Case {
        name: "old done stays",
        todo: "x 2026-09-28 Old\nA\n",
        auto: true,
        refs: "2",
        want_todo: "x 2026-09-28 Old\n\n",
        want_done: Some("x 2026-09-29 A\n"),
        msgs: &["2 done: A", "archived to done.txt as done:1"],
        op: Op::Do(Toggle::Config),
        ..BASE
    },
];

#[test]
fn do_with_archive_rows() {
    for case in DO_ROWS.iter().chain(copy_rows::DO) {
        check(case);
    }
}

#[test]
fn do_with_archive_tasks_and_before() {
    let mut dir = folder("A\nB\n", Some(&lines(&[Z])));
    dir.config.auto_archive = true;
    let out = finish(&dir.env(), &parse_refs("2").unwrap(), DoOpts::default())
        .unwrap();
    let after: Vec<_> = out
        .tasks_after()
        .map(|i| (i.source(), i.nr().get()))
        .collect();
    assert_eq!(after, [(Source::Done, 2)]);
    let before: Vec<_> = out
        .tasks_before()
        .map(|i| (i.source(), i.nr().get()))
        .collect();
    assert_eq!(before, [(Source::Todo, 2)]);
    // A done copy named with its open twin is passed over, and the twin
    // archived over the copy's line: both are still what they were.
    let mut dir = folder("A id:a\n", Some("x 2026-09-28 A id:a\n"));
    dir.config.auto_archive = true;
    let refs = parse_refs("done:1,1").unwrap();
    let out = finish(&dir.env(), &refs, DoOpts::default()).unwrap();
    let before: Vec<_> = out
        .tasks_before()
        .map(|i| (i.source(), out.read().line(i).raw().to_vec()))
        .collect();
    let want = [
        (Source::Done, "x 2026-09-28 A id:a"),
        (Source::Todo, "A id:a"),
    ];
    assert_eq!(
        before,
        want.map(|(source, raw)| (source, raw.as_bytes().to_vec()))
    );
}

const RESTORE_ROWS: &[Case] = &[
    Case {
        name: "restore refuses to leave a line with the id behind",
        todo: "A\n",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        refs: "done:1",
        op: Op::Restore(false),
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:2",
            TWIN_DONE_HINT,
        )),
        ..BASE
    },
    Case {
        name: "reopen refuses to leave a line with the id behind, and \
               its hint renames the line reopened, not a todo copy",
        todo: "A id:k\nZ dep:k\n",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        refs: "done:2",
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:1",
            "use lsty id done:2 --expect 'B' to give one a new id",
        )),
        want_todo: "A id:k\nZ dep:k\nB\n",
        want_done: Some("x 2026-09-28 B id:k\n\n"),
        msgs: &["done:2 reopened as 3"],
        ..BASE
    },
    Case {
        name: "restore to the copy of an interrupted move, by its place",
        todo: "A\nB id:k\n",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        refs: "done:2",
        op: Op::Restore(false),
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:1",
            TWIN_DONE_HINT,
        )),
        want_todo: "A\nB id:k\n",
        want_done: Some("x 2026-09-28 B id:aaaa\n\n"),
        msgs: &["finished an interrupted move of id:k"],
        ..BASE
    },
    Case {
        name: "reopen to the copy of an interrupted move, by its place",
        todo: "A\nB id:k\n",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        refs: "done:1",
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:2",
            "use lsty id done:2 --expect 'B' to give one a new id",
        )),
        want_todo: "A\nB id:k\n",
        want_done: Some("\nx 2026-09-27 B id:aaaa\n"),
        msgs: &["finished an interrupted move of id:k"],
        ..BASE
    },
    Case {
        name: "reopen of the copy of an interrupted move",
        todo: "A\nB id:k\n",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        refs: "2",
        op: Op::Reopen,
        want_todo: "A\nB id:k\n",
        want_done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        msgs: &[
            "2 is already open",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of done.txt",
        ],
        no_op: true,
        ..BASE
    },
    Case {
        name: "reopen of the copy of an interrupted move, then of a twin",
        todo: "A\nB id:k\n",
        done: Some("x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n"),
        refs: "2,done:2",
        op: Op::Reopen,
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:1",
            "use lsty id done:1 --expect 'B' to give one a new id",
        )),
        want_todo: "A\nB id:k\n",
        msgs: &["2 is already open", "finished an interrupted move of id:k"],
        want_done: Some("x 2026-09-28 B id:aaaa\n\n"),
        ..BASE
    },
    Case {
        name: "restore one task",
        todo: "A\n",
        done: Some("x 2026-09-01 Z\nx 2026-09-28 2026-09-20 Fix pri:B\n"),
        refs: "done:2",
        want_todo: "A\n(B) 2026-09-20 Fix\n",
        want_done: Some("x 2026-09-01 Z\n\n"),
        msgs: &["done:2 reopened as 2"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "restore again",
        todo: "A\n",
        done: Some("x 2026-09-01 Z\nx 2026-09-28 2026-09-20 Fix pri:B\n"),
        refs: "done:2",
        times: 2,
        want_todo: "A\n(B) 2026-09-20 Fix\n",
        want_done: Some("x 2026-09-01 Z\n\n"),
        msgs: &["done:2 already gone"],
        no_op: true,
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "del again",
        done: Some("x 2026-09-01 Z\nx 2026-09-28 pri:A\n"),
        refs: "done:2",
        times: 2,
        want_todo: "",
        want_done: Some("x 2026-09-01 Z\n\n"),
        msgs: &["done:2 already gone"],
        no_op: true,
        op: Op::Del,
        ..BASE
    },
    Case {
        name: "back to the finisher",
        done: Some(
            "x 2026-09-28 Fix started:2026-09-29T0800Z owner:agent1 id:k\n",
        ),
        agent: "agent2",
        refs: "id:k",
        want_todo: "Fix started:2026-09-29T0800Z owner:agent1 id:k\n",
        want_done: Some("\n"),
        msgs: &["k reopened as 1; back to agent1"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "takeover",
        done: Some(
            "x 2026-09-28 Fix started:2026-09-29T0800Z owner:agent1 id:k\n",
        ),
        agent: "agent2",
        refs: "id:k",
        want_todo: "Fix started:2026-09-29T0900Z owner:agent2 id:k\n",
        want_done: Some("\n"),
        msgs: &["k reopened as 1; now yours"],
        op: Op::Restore(true),
        ..BASE
    },
    Case {
        name: "already in todo",
        todo: "Fix id:k\n",
        refs: "id:k",
        want_todo: "Fix id:k\n",
        msgs: &["k is already in todo.txt"],
        no_op: true,
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "in both files",
        todo: "Fix id:k\n",
        done: Some("x 2026-09-28 Fix id:k\n"),
        refs: "id:k",
        want_todo: "Fix id:k\n",
        want_done: Some("x 2026-09-28 Fix id:k\n"),
        msgs: &[
            "k is already in todo.txt",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        no_op: true,
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "a done line with its own priority is no copy of the word",
        todo: "(B) Fix id:k\n",
        done: Some("x (A) 2026-09-28 (B) Fix id:k\n"),
        refs: "done:1",
        want_todo: "(B) Fix id:k\n(A) (B) Fix id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 2", "id:k is on 2 lines of todo.txt"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "a done line that only shares the id is kept",
        todo: "Fix id:k\n",
        done: Some("x 2026-09-28 Old id:k\n"),
        refs: "id:k",
        want_todo: "Fix id:k\n",
        want_done: Some("x 2026-09-28 Old id:k\n"),
        msgs: &[
            "k is already in todo.txt",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        no_op: true,
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "a done line with a date and a stamp-like word is kept",
        todo: "Fix id:k\n",
        done: Some("x 2026-09-28 2026-09-01 (B) Fix id:k\n"),
        refs: "id:k",
        want_todo: "Fix id:k\n",
        want_done: Some("x 2026-09-28 2026-09-01 (B) Fix id:k\n"),
        msgs: &[
            "k is already in todo.txt",
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        no_op: true,
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "two in order",
        todo: "A\n",
        done: Some("x 2026-09-28 B\nx 2026-09-27 C\n"),
        refs: "done:1,done:2",
        want_todo: "A\nB\nC\n",
        want_done: Some("\n\n"),
        msgs: &["done:1 reopened as 2", "done:2 reopened as 3"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "restore to a copy refuses to leave another task with the id",
        todo: "A\nFix id:k\n",
        done: Some("x 2026-09-28 Fix id:k\nx 2026-09-28 Other id:k\n"),
        refs: "done:1",
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines, also on done:2",
            "use lsty id done:2 --expect 'Other' to give one a new id",
        )),
        op: Op::Restore(false),
        want_todo: "A\nFix id:k\n",
        want_done: Some("\nx 2026-09-28 Other id:aaaa\n"),
        msgs: &["finished an interrupted move of id:k"],
        ..BASE
    },
    Case {
        name: "two in order that end on one id name neither by it",
        todo: "A\nFix id:k\n",
        done: Some("x 2026-09-28 Fix id:k\nx 2026-09-28 Other id:k\n"),
        refs: "done:1,done:2",
        want_todo: "A\nFix id:k\nOther id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "finished an interrupted move of 2",
            "done:2 reopened as 3",
            "id:k is on 2 lines of todo.txt",
        ],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "two that start as the done mark and end on one id, by an agent",
        done: Some("x 2026-09-28 x Fix id:k\nx 2026-09-28 Other id:k\n"),
        agent: "agent1",
        refs: "done:1,done:2",
        want_todo: "2026-09-29 x Fix id:k\nOther id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "done:1 reopened as 1",
            "done:2 reopened as 2",
            "id:k is on 2 lines of todo.txt",
            "use lsty id 1 --expect 'x Fix' to give one a new id",
        ],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "the same, named the other way round",
        done: Some("x 2026-09-28 x Fix id:k\nx 2026-09-28 Other id:k\n"),
        agent: "agent1",
        refs: "done:2,done:1",
        want_todo: "Other id:k\n2026-09-29 x Fix id:k\n",
        want_done: Some("\n\n"),
        msgs: &[
            "done:2 reopened as 1",
            "done:1 reopened as 2",
            "id:k is on 2 lines of todo.txt",
            "use lsty id 1 --expect 'Other' to give one a new id",
        ],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "an id lsty may not write, by an agent",
        done: Some("x 2026-09-28 Fix id:old/key\n"),
        agent: "agent1",
        refs: "done:1",
        want_todo: "Fix id:old/key\n",
        want_done: Some("\n"),
        msgs: &[
            "done:1 reopened as 1",
            "use lsty id 1 --expect 'Fix' to give it a new id",
        ],
        op: Op::Reopen,
        ..BASE
    },
    Case {
        name: "restore by id of a text that starts as the done mark, with a done twin",
        done: Some("x 2026-09-28 x Fix id:k\nx 2026-09-27 Old id:k\n"),
        refs: "id:k",
        op: Op::Restore(false),
        err: Some((
            Code::Ambiguous,
            "id:k is on 2 lines",
            "use lsty id done:1 --expect 'x Fix' to give one a new id",
        )),
        ..BASE
    },
    Case {
        name: "restore of a text that starts as the done mark keeps the claim",
        done: Some(
            "x 2026-09-28 x Fix started:2026-09-29T0800Z owner:agent1 id:k\n",
        ),
        agent: "agent2",
        refs: "done:1",
        want_todo: "2026-09-29 x Fix started:2026-09-29T0800Z owner:agent1 id:k\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 1; back to agent1"],
        op: Op::Restore(false),
        ..BASE
    },
    Case {
        name: "restore of a text that starts as the done mark takes over",
        done: Some(
            "x 2026-09-28 x Fix started:2026-09-29T0800Z owner:agent1 id:k\n",
        ),
        agent: "agent2",
        refs: "id:k",
        want_todo: "2026-09-29 x Fix started:2026-09-29T0900Z owner:agent2 id:k\n",
        want_done: Some("\n"),
        msgs: &["k reopened as 1; now yours"],
        op: Op::Restore(true),
        ..BASE
    },
    Case {
        name: "a line that is not done",
        todo: "A\n",
        done: Some("Other id:o\n"),
        refs: "done:1",
        want_todo: "A\nOther id:o\n",
        want_done: Some("\n"),
        msgs: &["done:1 reopened as 2"],
        op: Op::Restore(false),
        ..BASE
    },
];

#[test]
fn restore_rows() {
    for case in RESTORE_ROWS
        .iter()
        .chain(copy_rows::RESTORE)
        .chain(loop_rows::ROWS)
    {
        check(case);
    }
    // The line a restore gives, of whatever day, is the half that a later
    // one of the same done line finds beside a line with a token more; and
    // so is the one a takeover gives, whoever tries again and how.
    for (done, given) in copy_rows::STAMP_TEXTS {
        let dir = folder("", Some(&lines(&[done])));
        repeat(&dir.env(), Op::Restore(false), "done:1", 1);
        assert_eq!(dir.plain_todo(), lines(&[given]), "{done}");
        let dir = folder("", Some(&lines(&[done])));
        let mut env = dir.env();
        env.actor = Actor::named("bob").expect("actor");
        repeat(&env, Op::Restore(true), "done:1", 1);
        let taken = dir.plain_todo();
        let claim = " started:2026-09-29T0900Z owner:bob";
        assert!(taken.contains(claim), "{done}: {taken}");
        for given in [given, taken.trim_end()] {
            finds_half(done, given);
        }
    }
    // The line as it is, when a done line lost its mark.
    finds_half("Fix pri:B id:k", "Fix pri:B id:k");
    // The line a move once gave, its first word as the priority.
    finds_half("x 2026-09-28 (B) Fix id:k", "(B) Fix id:k");
    // The line a takeover gave, whose claim is another one.
    finds_half(
        "x 2026-09-28 Fix started:2026-09-27T0800Z owner:al id:k",
        "Fix started:2026-09-29T0900Z owner:bob id:k",
    );
}

/// Whatever takes `done` back finds `given`, written today or the day
/// before, not the line with a token more, however many share the id.
fn finds_half(done: &str, given: &str) {
    for (day, actor, takeover, others) in [
        ("2026-09-29", "bob", true, 0),
        ("2026-09-28", "al", true, 20),
        ("2026-09-28", "al", false, 0),
        ("2026-09-29", "", false, 20),
    ] {
        let given = &given.replace("2026-09-29", day);
        let more = format!("{given} t:1\n").repeat(1 + others);
        // Twice, so that no line is the only copy.
        let todo = more + &lines(&[given, given]);
        for op in [restore, reopen] {
            let dir = folder(&todo, Some(&lines(&[done])));
            let mut env = dir.env();
            env.actor = Actor::named(actor).expect("actor");
            let refs = parse_refs("done:1").unwrap();
            op(&env, &refs, ClaimOpts { takeover }).expect("operation");
            let name = format!("{done}: {given}: {actor} {takeover}");
            assert_eq!(dir.plain_todo(), todo, "{name}");
            assert_eq!(read_done(&dir).as_deref(), Some("\n"), "{name}");
        }
    }
}

#[test]
fn restore_tasks() {
    let dir = folder("A\n", Some(&lines(&[B])));
    let out = restore(
        &dir.env(),
        &parse_refs("done:1").unwrap(),
        ClaimOpts::default(),
    )
    .unwrap();
    let tasks: Vec<_> = out
        .tasks_after()
        .map(|i| (i.source(), i.nr().get()))
        .collect();
    assert_eq!(tasks, [(Source::Todo, 2)]);
    assert!(!out.renumbered());
    let before: Vec<_> = out
        .tasks_before()
        .map(|i| (i.source(), i.nr().get()))
        .collect();
    assert_eq!(before, [(Source::Done, 1)]);
}

#[test]
fn restore_of_a_todo_number_is_refused() {
    let dir = folder("A\nx 2026-09-28 B\nC\n", Some(&lines(&[B])));
    for (nr, hint) in [("2", "use lsty reopen 2"), ("3", "")] {
        let refs = parse_refs(nr).unwrap();
        let err = restore(&dir.env(), &refs, ClaimOpts::default());
        let said = format!("{nr} is not archived");
        assert_eq!(
            parts(&err.unwrap_err()),
            (Code::WrongState, said.as_str(), hint),
        );
    }
}

struct OrderRow {
    name: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    auto: bool,
    op: Op,
    refs: &'static str,
    want: [&'static str; 2],
}

const ORDER_ROWS: &[OrderRow] = &[
    OrderRow {
        name: "archive writes done first",
        todo: "x 2026-09-28 B\n",
        done: None,
        auto: false,
        op: Op::Archive,
        refs: "1",
        want: ["done.txt", "todo.txt"],
    },
    OrderRow {
        name: "do with auto-archive",
        todo: "A\n",
        done: None,
        auto: true,
        op: Op::Do(Toggle::Config),
        refs: "1",
        want: ["done.txt", "todo.txt"],
    },
    OrderRow {
        name: "restore writes todo first",
        todo: "A\n",
        done: Some("x 2026-09-28 B\n"),
        auto: false,
        op: Op::Restore(false),
        refs: "done:1",
        want: ["todo.txt", "done.txt"],
    },
    OrderRow {
        name: "two restored, one write per file",
        todo: "A\n",
        done: Some("x 2026-09-28 B\nx 2026-09-27 C\n"),
        auto: false,
        op: Op::Restore(false),
        refs: "done:1,done:2",
        want: ["todo.txt", "done.txt"],
    },
];

#[test]
fn write_orders() {
    for row in ORDER_ROWS {
        let mut dir = folder(row.todo, row.done);
        dir.config.auto_archive = row.auto;
        let hooks = Order::default();
        let mut env = dir.env();
        env.hooks = &hooks;
        apply(&env, row.op, row.refs).expect(row.name);
        assert_eq!(*hooks.seen.borrow(), row.want, "{}", row.name);
    }
}

#[test]
fn a_move_locks_both_folders() {
    let mut dir = folder(lines(&[B]), None);
    let (_other, other_dir) = fsio::test_util::dir();
    dir.found.done = other_dir.join("done.txt");
    let mut env = dir.env();
    env.timeout = Duration::from_millis(50);
    let mut held = held_lock(&dir.found.done, Mode::Exclusive);
    let err = archive(&env).unwrap_err();
    assert_eq!(err.code(), Code::LockTimeout);
    held.release().unwrap();
    archive(&env).unwrap();
    assert_eq!(dir.done(), lines(&[B]));
    // `lsty id` locks the done file for writing, as a repair a done task
    // waits on writes it.
    fs::write(&dir.found.todo, "C id:old/key\n").unwrap();
    fs::write(&dir.found.done, "x 2026-09-28 E dep:old/key\n").unwrap();
    let mut held = held_lock(&dir.found.done, Mode::Shared);
    let err = apply(&env, Op::Id(None), "1").unwrap_err();
    assert_eq!(err.code(), Code::LockTimeout);
    held.release().unwrap();
    apply(&env, Op::Id(None), "1").unwrap();
    assert_eq!(dir.done(), "x 2026-09-28 E dep:h8wz\n");
    // So does any write after one that stopped between the files, which it
    // finishes first.
    fs::write(&dir.found.todo, "C id:old/key\n").unwrap();
    fs::write(&dir.found.done, "x 2026-09-28 E dep:old/key\n").unwrap();
    let hooks = Crashing::new(Crash::AfterFirst);
    let stopping = Env {
        hooks: &hooks,
        ..env.clone()
    };
    apply(&stopping, Op::Id(None), "1").unwrap_err();
    let add_one = AddParams {
        texts: vec!["Y".into()],
        ..AddParams::default()
    };
    let mut held = held_lock(&dir.found.done, Mode::Shared);
    let err = add(&env, &add_one).unwrap_err();
    assert_eq!(err.code(), Code::LockTimeout);
    held.release().unwrap();
    let out = add(&env, &add_one).unwrap();
    let note = "finished the write that stopped: todo.txt";
    assert_eq!(out.messages()[0], note.as_bytes());
}

#[test]
fn do_without_archive_cleans_done_orphans() {
    let dir = folder("A\n", Some(&lines(&[Z, "Other"])));
    let orphan = dir.dir().join(".done.txt.lsty-99.tmp");
    fs::write(&orphan, "junk").unwrap();
    let env = dir.env();
    // A run that only reads the done file leaves them.
    let params = AddParams {
        texts: vec!["Y".into()],
        ..AddParams::default()
    };
    add(&env, &params).unwrap();
    assert!(orphan.exists());
    finish(&env, &parse_refs("done:2").unwrap(), DoOpts::default()).unwrap();
    assert!(!orphan.exists());
}

#[test]
fn restore_refuses_an_emptied_line() {
    for takeover in [false, true] {
        let done = "x 2026-09-29 pri:A\nx 2026-09-28 Old\n";
        let dir = folder("A\n", Some(done));
        let err = restore(
            &dir.env(),
            &parse_refs("done:1").unwrap(),
            ClaimOpts { takeover },
        )
        .unwrap_err();
        // the call it repeats had the option, so the hint has it too
        let hint = if takeover {
            "use lsty del done:1 --takeover"
        } else {
            "use lsty del done:1"
        };
        assert_eq!(
            parts(&err),
            (Code::WrongState, "done:1 would be empty", hint),
            "takeover {takeover}"
        );
        assert_eq!(dir.todo(), "A\n");
        assert_eq!(dir.done(), done);
        // The hint works; a line that can be reopened is still refused.
        let del = |refs| {
            del(&dir.env(), &parse_refs(refs).unwrap(), ClaimOpts::default())
        };
        let old = del("done:2").unwrap_err();
        assert_eq!(
            old.hint(&Lsty::CLI).as_deref(),
            Some("use lsty reopen done:2 first")
        );
        let deleted = del("done:1").unwrap().messages();
        assert_eq!(deleted, said(&["done:1 deleted"]));
        assert_eq!(dir.done(), "\nx 2026-09-28 Old\n");
    }
}

#[test]
fn moved_lines_sharing_an_id_are_all_kept() {
    let dir = folder(
        lines(&["x 2026-09-28 B id:k", "x 2026-09-27 C id:k"]),
        Some(&lines(&[Z, "x 2026-09-01 old id:k"])),
    );
    archive(&dir.env()).unwrap();
    let want = lines(&[
        Z,
        "x 2026-09-01 old id:k",
        "x 2026-09-28 B id:k",
        "x 2026-09-27 C id:k",
    ]);
    assert_eq!(dir.done(), want);
    assert_eq!(dir.todo(), "");

    let dir = folder(
        lines(&["Fix id:k"]),
        Some(&lines(&["x 2026-09-28 B id:k", "x 2026-09-27 C id:k"])),
    );
    let targets = parse_refs("done:1,done:2").unwrap();
    restore(&dir.env(), &targets, ClaimOpts::default()).unwrap();
    assert_eq!(dir.todo(), lines(&["Fix id:k", "B id:k", "C id:k"]));
    assert_eq!(dir.done(), "\n\n");

    // Each of many goes over its own copy: the first line it gives, or else
    // the only one with its words.
    let line = |head: &str, nr: usize, tag: &str| {
        let words = match nr {
            39 => "(A) (B) N39",
            37 if head.is_empty() => "2026-01-01 (A) N37",
            37 => return "x (A) 2026-09-28 N37 id:k t:1\n".into(),
            _ => &format!("N{nr}"),
        };
        format!("{head}{words} id:k{}\n", if nr % 2 == 1 { tag } else { "" })
    };
    let todo: String = (2..=40).rev().map(|nr| line("", nr, "")).collect();
    let todo = todo + "N2  id:k\n" + &line("", 1, "");
    let done: String = (1..=40)
        .map(|nr| line("x 2026-09-28 ", nr, " t:1"))
        .collect();
    let dir = folder(&todo, Some(&done));
    let out = restore_forty(&dir);
    let mut want: Vec<_> = [41]
        .into_iter()
        .chain((1..=39).rev())
        .map(|nr| format!("finished an interrupted move of {nr}"))
        .collect();
    want.push("id:k is on 41 lines of todo.txt".into());
    let want: Vec<_> = want.iter().map(String::as_str).collect();
    assert_eq!(out.messages(), said(&want));
    assert_eq!(dir.todo(), todo);
    assert_eq!(dir.done(), "\n".repeat(40));
}

/// Restores the first forty lines of the done file.
fn restore_forty(dir: &Dir) -> Outcome {
    let targets: Vec<_> = (1..=40).map(|nr| format!("done:{nr}")).collect();
    let targets = parse_refs(&targets.join(",")).unwrap();
    restore(&dir.env(), &targets, ClaimOpts::default()).unwrap()
}

#[test]
fn many_lines_of_an_id_beyond_their_halves_are_all_kept() {
    // Whether the halves are the first lines, taken out of order, or stand
    // behind others.
    let open = |head: &str, nr| format!("{head} id:k\n").repeat(nr);
    let shut = |head: &str, nr| open(&format!("x 2026-09-28 {head}"), nr);
    let (a, e) = ("2026-09-01 A", "2026-09-02 E");
    for (todo, done, more) in [
        (
            open("B", 1) + &open("A", 37),
            shut("A", 1) + &shut("B", 1) + &shut("A", 37) + &shut("B", 1),
            open("A", 1) + &open("B", 1),
        ),
        (
            open("C", 1)
                + &open("2026-09-01 D", 1)
                + &open(a, 18)
                + &open(e, 19),
            shut(a, 20) + &shut(e, 20),
            open(a, 2) + &open(e, 1),
        ),
    ] {
        let dir = folder(&todo, Some(&done));
        restore_forty(&dir);
        assert_eq!(dir.todo(), todo + &more);
        assert_eq!(dir.done(), "\n".repeat(40));
    }

    // All lines of one id are done, but one of each other's is not: the
    // last, or the first past those read for each line.
    let gone = shut("A", 20);
    let few = shut("A", super::moves::FEW) + &open("A", 1) + &shut("A", 3);
    let kept = (gone.clone() + &open("A", 1)).replace("id:k", "id:j")
        + &few.replace("id:k", "id:i");
    let dir = folder(&(gone.clone() + &kept), None);
    archive(&dir.env()).unwrap();
    assert_eq!((dir.todo(), dir.done()), (kept, gone));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Crash {
    BeforeFirst,
    AfterFirst,
    AfterSecond,
}

/// Fails with a simulated crash at the named point of the first or
/// second write.
struct Crashing {
    at: Crash,
    writes: Cell<usize>,
}

impl Crashing {
    const fn new(at: Crash) -> Self {
        Self {
            at,
            writes: Cell::new(0),
        }
    }
}

impl Hooks for Crashing {
    fn before_rename(&self, _: &FsPath) -> io::Result<()> {
        self.writes.set(self.writes.get() + 1);
        if self.at == Crash::BeforeFirst && self.writes.get() == 1 {
            return Err(fsio::crash());
        }
        Ok(())
    }

    fn after_rename(&self, _: &FsPath) -> io::Result<()> {
        let writes = self.writes.get();
        let first = self.at == Crash::AfterFirst && writes == 1;
        let second = self.at == Crash::AfterSecond && writes == 2;
        if first || second {
            return Err(fsio::crash());
        }
        Ok(())
    }
}

struct CrashRow {
    name: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    /// The report file, when there is one before the run.
    report: Option<&'static str>,
    auto: bool,
    drop_priority: bool,
    agent: &'static str,
    op: Op,
    refs: &'static str,
    at: Crash,
    after: (&'static str, Option<&'static str>),
    /// A call of the same op by another between the crash and the retry:
    /// its references and messages.
    between: Option<(&'static str, &'static [&'static str])>,
    /// The references of the retry, when they differ.
    retry_refs: Option<&'static str>,
    /// What the first call after the stop says of the finish when it is
    /// refused, as the list changed: it names a line by number of the file
    /// the finish renamed.
    look_again: Option<&'static str>,
    retry: (&'static str, Option<&'static str>),
    msgs: &'static [&'static str],
}

const AGENT_A: &str = "A started:2026-09-29T0800Z owner:agent1 id:a\n";
const DONE_A: &str = "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
     ended:2026-09-29T0900Z id:a\n";
const ARCH_IN: &str = "x 2026-09-28 B id:k\nx 2026-09-27 C\n";
const FIX_DONE: &str = "x 2026-09-28 Fix id:k\n";

const CRASH_BASE: CrashRow = CrashRow {
    name: "",
    todo: "",
    done: None,
    report: None,
    auto: false,
    drop_priority: false,
    agent: "",
    op: Op::Archive,
    refs: "1",
    at: Crash::AfterFirst,
    after: ("", None),
    between: None,
    retry_refs: None,
    look_again: None,
    retry: ("", None),
    msgs: &[],
};

const CRASH_ROWS: &[CrashRow] = &[
    CrashRow {
        name: "report, crash before its log",
        todo: "x 2026-09-28 B\n",
        report: Some("2026-09-28T09:00:00 1 0\n"),
        op: Op::Report,
        at: Crash::AfterSecond,
        after: ("", Some("x 2026-09-28 B\n")),
        retry: ("", Some("x 2026-09-28 B\n")),
        msgs: &[
            "finished the write that stopped: report.txt",
            "nothing to archive",
            "2026-09-29T09:00:00 0 1",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "next --start renews the id a done task waits on",
        todo: "A id:t\nB id:t\n",
        done: Some("x 2026-09-28 E dep:t\n"),
        op: Op::Next,
        agent: "agent1",
        after: ("A id:t\nB id:t\n", Some("x 2026-09-28 E dep:33ey\n")),
        retry: (
            "A started:2026-09-29T0900Z owner:agent1 id:33ey\nB id:t\n",
            Some("x 2026-09-28 E dep:33ey\n"),
        ),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "33ey resumed: A",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "id repair of a line a done task waits on, chosen",
        todo: "A id:old/key\n",
        done: Some("x 2026-09-28 E dep:old/key\n"),
        op: Op::Id(Some("fixed")),
        after: ("A id:old/key\n", Some("x 2026-09-28 E dep:fixed\n")),
        retry: ("A id:fixed\n", Some("x 2026-09-28 E dep:fixed\n")),
        msgs: &["1 is id:fixed (unchanged)"],
        look_again: Some("finished the write that stopped: todo.txt"),
        ..CRASH_BASE
    },
    CrashRow {
        name: "id repair of a line a done task waits on, drawn",
        todo: "A id:old/key\n",
        done: Some("x 2026-09-28 E dep:old/key\n"),
        op: Op::Id(None),
        after: ("A id:old/key\n", Some("x 2026-09-28 E dep:h8wz\n")),
        retry: ("A id:h8wz\n", Some("x 2026-09-28 E dep:h8wz\n")),
        msgs: &["1 is id:h8wz (unchanged)"],
        look_again: Some("finished the write that stopped: todo.txt"),
        ..CRASH_BASE
    },
    // A call may repair lines whose dependents make it write the same
    // file first.
    CrashRow {
        name: "id repair of two lines, one a done task waits on",
        todo: "A id:old/key\nB id:bad/x\nC dep:bad/x\n",
        done: Some("x 2026-09-28 E dep:old/key\n"),
        op: Op::Id(None),
        refs: "1,2",
        after: (
            "A id:old/key\nB id:bad/x\nC dep:bad/x\n",
            Some("x 2026-09-28 E dep:h8wz\n"),
        ),
        retry: (
            "A id:h8wz\nB id:c215\nC dep:c215\n",
            Some("x 2026-09-28 E dep:h8wz\n"),
        ),
        msgs: &["1 is id:h8wz (unchanged)", "2 is id:c215 (unchanged)"],
        look_again: Some("finished the write that stopped: todo.txt"),
        ..CRASH_BASE
    },
    // Only the line a `dep:` finds draws from the old id: a line repaired
    // in between, or first, never takes the id its dependents now name.
    CrashRow {
        name: "id repair of the line a done task waits on, its twin in between",
        todo: "A id:old/key\nB\nC id:old/key\n",
        done: Some("x 2026-09-28 E dep:old/key\n"),
        op: Op::Id(None),
        after: (
            "A id:old/key\nB\nC id:old/key\n",
            Some("x 2026-09-28 E dep:h8wz\n"),
        ),
        between: Some(("3", &["3 is now id:vpa1 (was id:old/key)"])),
        retry: (
            "A id:h8wz\nB\nC id:vpa1\n",
            Some("x 2026-09-28 E dep:h8wz\n"),
        ),
        msgs: &["1 is id:h8wz (unchanged)"],
        look_again: Some("finished the write that stopped: todo.txt"),
        ..CRASH_BASE
    },
    CrashRow {
        name: "id repair of a twin first, retried for the line a done task waits on",
        todo: "A id:old/key\nB\nC id:old/key\n",
        done: Some("x 2026-09-28 E dep:old/key\n"),
        op: Op::Id(None),
        refs: "3,1",
        after: (
            "A id:old/key\nB\nC id:old/key\n",
            Some("x 2026-09-28 E dep:h8wz\n"),
        ),
        retry_refs: Some("1"),
        retry: ("A id:h8wz\nB\nC\n", Some("x 2026-09-28 E dep:h8wz\n")),
        msgs: &["1 is id:h8wz (unchanged)"],
        look_again: Some("finished the write that stopped: todo.txt"),
        ..CRASH_BASE
    },
    CrashRow {
        name: "archive of a text that starts as done, crash after the first",
        todo: "x 2026-09-28 x Fix id:k\n",
        after: (
            "x 2026-09-28 x Fix id:k\n",
            Some("x 2026-09-28 x Fix id:k\n"),
        ),
        retry: ("", Some("x 2026-09-28 x Fix id:k\n")),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "nothing to archive",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "archive of an id lsty may not write, crash after the first",
        todo: "x 2026-09-28 Fix id:old/key\n",
        after: (
            "x 2026-09-28 Fix id:old/key\n",
            Some("x 2026-09-28 Fix id:old/key\n"),
        ),
        retry: ("", Some("x 2026-09-28 Fix id:old/key\n")),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "nothing to archive",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "archive of an id lsty may not write, with a task after it",
        todo: "x 2026-09-28 Fix id:old/key\nB\n",
        after: (
            "x 2026-09-28 Fix id:old/key\nB\n",
            Some("x 2026-09-28 Fix id:old/key\n"),
        ),
        retry: ("B\n", Some("x 2026-09-28 Fix id:old/key\n")),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "nothing to archive",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "archive of an id another line carries",
        todo: "x 2026-09-28 Fix id:k\n",
        done: Some("x 2026-09-27 B id:k\n"),
        after: (
            "x 2026-09-28 Fix id:k\n",
            Some("x 2026-09-27 B id:k\nx 2026-09-28 Fix id:k\n"),
        ),
        retry: ("", Some("x 2026-09-27 B id:k\nx 2026-09-28 Fix id:k\n")),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "nothing to archive",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore of an id lsty may not write",
        todo: "A\n",
        done: Some("x 2026-09-28 Fix id:old/key\nx 2026-09-28 Two id:t\n"),
        op: Op::Restore(false),
        refs: "done:1",
        after: (
            "A\nFix id:old/key\n",
            Some("x 2026-09-28 Fix id:old/key\nx 2026-09-28 Two id:t\n"),
        ),
        retry: ("A\nFix id:old/key\n", Some("\nx 2026-09-28 Two id:t\n")),
        msgs: &["done:1 already gone"],
        look_again: Some("finished the write that stopped: done.txt"),
        ..CRASH_BASE
    },
    CrashRow {
        name: "archive, crash after the first",
        todo: ARCH_IN,
        after: (ARCH_IN, Some(ARCH_IN)),
        retry: ("", Some("x 2026-09-28 B id:k\nx 2026-09-27 C\n")),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "nothing to archive",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "archive, crash after the second",
        todo: ARCH_IN,
        at: Crash::AfterSecond,
        after: ("", Some(ARCH_IN)),
        retry: ("", Some(ARCH_IN)),
        msgs: &["nothing to archive"],
        ..CRASH_BASE
    },
    CrashRow {
        name: "do, crash after the first",
        todo: AGENT_A,
        auto: true,
        agent: "agent1",
        op: Op::Do(Toggle::Config),
        refs: "id:a",
        after: (AGENT_A, Some(DONE_A)),
        retry: ("\n", Some(DONE_A)),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "a is already done",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "do, crash after the second",
        todo: AGENT_A,
        auto: true,
        agent: "agent1",
        op: Op::Do(Toggle::Config),
        refs: "id:a",
        at: Crash::AfterSecond,
        after: ("\n", Some(DONE_A)),
        retry: ("\n", Some(DONE_A)),
        msgs: &["a is already done"],
        ..CRASH_BASE
    },
    CrashRow {
        name: "do of a priority word, dropping the priority, crash after the first",
        todo: "(A) (B) Fix id:k\n",
        auto: true,
        drop_priority: true,
        op: Op::Do(Toggle::Config),
        refs: "id:k",
        after: ("(A) (B) Fix id:k\n", Some("x 2026-09-29 (B) Fix id:k\n")),
        retry: ("\n", Some("x 2026-09-29 (B) Fix id:k\n")),
        msgs: &[
            "finished the write that stopped: todo.txt",
            "k is already done",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "do of a todo task and an open done-file line with rec:",
        todo: "A\n",
        done: Some("x 2026-09-01 Z\nOther rec:1w\n"),
        auto: true,
        op: Op::Do(Toggle::Config),
        refs: "1,done:2",
        after: (
            "x 2026-09-29 A\n2026-09-29 Other rec:1w due:2026-10-06\n",
            Some("x 2026-09-01 Z\nOther rec:1w\n"),
        ),
        retry: (
            "x 2026-09-29 A\n2026-09-29 Other rec:1w due:2026-10-06\n",
            Some("x 2026-09-01 Z\nx 2026-09-29 Other rec:1w\n"),
        ),
        msgs: &["1 is already done", "done:2 is already done"],
        look_again: Some("finished the write that stopped: done.txt"),
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore, crash after the first",
        todo: "A\n",
        done: Some(FIX_DONE),
        op: Op::Restore(false),
        refs: "id:k",
        after: ("A\nFix id:k\n", Some(FIX_DONE)),
        retry: ("A\nFix id:k\n", Some("\n")),
        msgs: &[
            "finished the write that stopped: done.txt",
            "k is already in todo.txt",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore of a priority word, by its id",
        todo: "A\n",
        done: Some("x 2026-09-28 (B) Fix id:k\n"),
        op: Op::Restore(false),
        refs: "id:k",
        after: (
            "A\n2026-09-29 (B) Fix id:k\n",
            Some("x 2026-09-28 (B) Fix id:k\n"),
        ),
        retry: ("A\n2026-09-29 (B) Fix id:k\n", Some("\n")),
        msgs: &[
            "finished the write that stopped: done.txt",
            "k is already in todo.txt",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore of a priority word, by its place",
        todo: "A\n",
        done: Some("x 2026-09-28 (B) Fix id:k\n"),
        op: Op::Restore(false),
        refs: "done:1",
        after: (
            "A\n2026-09-29 (B) Fix id:k\n",
            Some("x 2026-09-28 (B) Fix id:k\n"),
        ),
        retry: ("A\n2026-09-29 (B) Fix id:k\n", Some("\n")),
        msgs: &["done:1 already gone"],
        look_again: Some("finished the write that stopped: done.txt"),
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore of a priority tag over a word, by its id",
        todo: "A\n",
        done: Some("x 2026-09-28 pri:C (B) Fix id:k\n"),
        op: Op::Restore(false),
        refs: "id:k",
        after: (
            "A\n(C) (B) Fix id:k\n",
            Some("x 2026-09-28 pri:C (B) Fix id:k\n"),
        ),
        retry: ("A\n(C) (B) Fix id:k\n", Some("\n")),
        msgs: &[
            "finished the write that stopped: done.txt",
            "k is already in todo.txt",
        ],
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore of a priority tag over a word, by its place",
        todo: "A\n",
        done: Some("x 2026-09-28 pri:C (B) Fix id:k\n"),
        op: Op::Restore(false),
        refs: "done:1",
        after: (
            "A\n(C) (B) Fix id:k\n",
            Some("x 2026-09-28 pri:C (B) Fix id:k\n"),
        ),
        retry: ("A\n(C) (B) Fix id:k\n", Some("\n")),
        msgs: &["done:1 already gone"],
        look_again: Some("finished the write that stopped: done.txt"),
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore, crash after the second",
        todo: "A\n",
        done: Some(FIX_DONE),
        op: Op::Restore(false),
        refs: "id:k",
        at: Crash::AfterSecond,
        after: ("A\nFix id:k\n", Some("\n")),
        retry: ("A\nFix id:k\n", Some("\n")),
        msgs: &["k is already in todo.txt"],
        ..CRASH_BASE
    },
];

fn crash_dir(row: &CrashRow) -> Dir {
    let mut dir = folder(row.todo, row.done);
    if let Some(report) = row.report {
        fs::write(dir.found.todo.with_file_name("report.txt"), report)
            .unwrap();
    }
    dir.config.auto_archive = row.auto;
    dir.config.keep_priority = !row.drop_priority;
    dir
}

fn files_of(dir: &Dir) -> (String, Option<String>) {
    (dir.plain_todo(), read_done(dir))
}

fn expect_files(dir: &Dir, want: (&str, Option<&str>), name: &str) {
    let (todo, done) = files_of(dir);
    assert_eq!(todo, want.0, "{name}: todo");
    assert_eq!(done.as_deref(), want.1, "{name}: done");
}

/// The first call after the stop, of a row that names a line of a file the
/// finish renamed: refused, as the list changed.
fn look_again(env: &Env<'_>, row: &CrashRow, refs: &str) {
    if let Some(note) = row.look_again {
        let first = row.between.map_or(refs, |(refs, _)| refs);
        let err = apply(env, row.op, first).unwrap_err();
        let want = (Some(note), LIST_CHANGED);
        let note = err.note().map(Msg::text);
        assert_eq!((note.as_deref(), err.message()), want, "{}", row.name);
    }
}

/// The retry finds the files whole, with nothing left to do: it renumbers
/// only when it finished the write of a list.
fn quiet_retry(row: &CrashRow, out: &Outcome) {
    assert!(out.no_op(), "{}: retry no-op", row.name);
    let finished = (row.msgs.first())
        .and_then(|m| m.strip_prefix("finished the write that stopped: "));
    let list = finished.is_some_and(|f| f != "report.txt");
    assert_eq!(out.renumbered(), list, "{}: renumbered", row.name);
}

/// The hint is there when the crash left some files written and some not:
/// the retry of the row finishes them.
fn says_the_next_write_finishes(row: &CrashRow, err: &Error) {
    let renamed = match row.at {
        Crash::BeforeFirst => 0,
        Crash::AfterFirst => 1,
        Crash::AfterSecond => 2,
    };
    let count = 2 + usize::from(row.report.is_some());
    let hint = err.hint(&Lsty::CLI);
    let want = (0 < renamed && renamed < count)
        .then_some("the next write finishes it");
    assert_eq!(hint.as_deref(), want, "{}: hint", row.name);
}

/// `done`, what stands of the write that stopped, is given once a file was
/// renamed, with the list not renamed; its undo lands only where the lists
/// are as it leaves them. Gives its record.
fn leaves_its_step(
    env: &Env<'_>,
    row: &CrashRow,
    done: Option<Outcome>,
) -> Option<UndoRecord> {
    let renamed = row.at != Crash::BeforeFirst;
    assert_eq!(done.is_some(), renamed, "{}", row.name);
    let mut rec = done.and_then(|mut done| done.take_undo());
    if let Some(rec) = &mut rec {
        let whole = matches!(row.at, Crash::AfterSecond);
        let now = env.load().unwrap();
        assert_eq!(lands(rec, &now), whole, "{}", row.name);
        let mut files = rec.files.iter();
        let left = files.find(|f| !same(f.post(), &now.file(f.source).lines));
        assert_eq!(rec.unwritten, left.map(|f| f.source), "{}", row.name);
        // No reading so far is the first to show it whole.
        assert!(!rec.seen(&now), "{}", row.name);
    }
    rec
}

/// `read`, the lists a write that stopped gives back, is what the files hold
/// now.
fn gives_what_stands(env: &Env<'_>, row: &CrashRow, read: Option<Snapshot>) {
    if let Some(read) = read {
        let now = env.load().unwrap();
        assert_eq!(read.todo(), now.todo(), "{}: read", row.name);
        assert_eq!(read.done(), now.done(), "{}: read", row.name);
        assert_eq!(read.found().state, FileState::Exists, "{}", row.name);
    }
}

#[test]
fn a_crash_after_a_rename_then_a_retry() {
    for row in CRASH_ROWS {
        let dir = crash_dir(row);
        let hooks = Crashing::new(row.at);
        let mut env = dir.env();
        env.actor = Actor::named(row.agent).unwrap();
        env.hooks = &hooks;
        let (stopped, read) = (Cell::new(None), Cell::new(None));
        (env.stopped, env.read_back) = (Some(&stopped), Some(&read));
        // The todo file came since the list was found.
        let mut found = dir.found.clone();
        found.state = FileState::Missing;
        env.found = &found;
        let err = apply(&env, row.op, row.refs).unwrap_err();
        env.found = &dir.found;
        gives_what_stands(&env, row, read.take());
        assert!(fsio::is_crash(&err), "{}: {err}", row.name);
        says_the_next_write_finishes(row, &err);
        let left = leaves_its_step(&env, row, stopped.take());
        env.stopped = None;
        expect_files(&dir, row.after, row.name);
        env.hooks = &fsio::OsHooks;
        // A dry run takes no part in it.
        env.dry = true;
        drop(apply(&env, row.op, row.refs));
        env.dry = false;
        expect_files(&dir, row.after, row.name);
        let record = dir.found.todo.with_file_name(".todo.txt.lsty-pending");
        assert!(record.is_file(), "{}", row.name);
        let refs = row.retry_refs.unwrap_or(row.refs);
        look_again(&env, row, refs);
        if let Some((refs, msgs)) = row.between {
            let out = apply(&env, row.op, refs).expect(row.name);
            assert_eq!(out.messages(), said(msgs), "{}: between", row.name);
        }
        let out = apply(&env, row.op, refs).expect(row.name);
        expect_files(&dir, row.retry, row.name);
        assert_eq!(out.messages(), said(row.msgs), "{}: retry", row.name);
        quiet_retry(row, &out);
        if row.between.is_none() && row.retry_refs.is_none() {
            let clean = crash_dir(row);
            let mut env = clean.env();
            env.actor = Actor::named(row.agent).unwrap();
            apply(&env, row.op, row.refs).expect(row.name);
            assert_eq!(files_of(&dir), files_of(&clean), "{}", row.name);
            // It lands once the write is finished.
            let now = clean.env().load().unwrap();
            assert!(left.is_none_or(|r| lands(&r, &now)), "{}", row.name);
        }
    }
}

/// The row of an archive that stopped between its files.
fn stopped_archive() -> &'static CrashRow {
    let name = "archive, crash after the first";
    CRASH_ROWS.iter().find(|r| r.name == name).unwrap()
}

/// The list of `stop` after its write stopped, with the todo file then
/// written as `edit` when given.
fn stopped(stop: &CrashRow, edit: Option<&str>) -> Dir {
    stopped_in(crash_dir(stop), stop, edit)
}

/// [`stopped`] of the list `dir`.
fn stopped_in(dir: Dir, stop: &CrashRow, edit: Option<&str>) -> Dir {
    let hooks = Crashing::new(stop.at);
    let mut env = dir.env();
    env.hooks = &hooks;
    apply(&env, stop.op, stop.refs).unwrap_err();
    if let Some(text) = edit {
        fs::write(&dir.found.todo, text).unwrap();
    }
    dir
}

/// Runs `fault` on the list once the finish renamed its file, and fails
/// the sync of every new temp.
struct Failing<'a> {
    found: &'a Found,
    fault: fn(&Found) -> io::Result<()>,
}

impl Hooks for Failing<'_> {
    fn after_dir_sync(&self, _: &FsPath) -> io::Result<()> {
        (self.fault)(self.found)
    }

    fn sync_file(&self, _: &fs::File) -> io::Result<()> {
        Err(io::Error::other("no sync"))
    }
}

fn folder_at(path: &FsPath) -> io::Result<()> {
    fs::remove_file(path)?;
    fs::create_dir(path)
}

/// A write that finishes a stopped one and then fails, in the last step of
/// the finish or at each later call that can: its error says the finish,
/// or that the stopped one was given up, apart from why it failed, and
/// the next write does not.
#[test]
fn a_write_that_fails_after_a_finish_says_the_finish() {
    type Row = (&'static str, fn(&Found) -> io::Result<()>);
    let rows: [Row; 7] = [
        ("the finish", |_| Err(io::Error::other("no sync"))),
        ("read todo.txt", |f| folder_at(&f.todo)),
        ("read done.txt", |f| folder_at(&f.done)),
        ("the folder of done.txt", |f| {
            fs::remove_dir_all(f.done.parent().unwrap())
        }),
        ("the folder of todo.txt", |f| {
            fs::remove_dir_all(f.todo.parent().unwrap())
        }),
        ("the write", |_| Ok(())),
        ("the write after one given up", |_| Ok(())),
    ];
    let finished = "finished the write that stopped: todo.txt";
    let given_up =
        "did not finish the write that stopped: todo.txt changed since";
    let stop = stopped_archive();
    let params = AddParams {
        texts: vec!["Y".into()],
        date: Toggle::Off,
        ..AddParams::default()
    };
    for (name, fault) in rows {
        let mut dir = crash_dir(stop);
        dir.found.done = dir.dir().join("sub/done.txt");
        fs::create_dir(dir.dir().join("sub")).unwrap();
        let (edit, note, next) = match name {
            "the finish" => (None, finished, Some("aaaa")),
            "the write" => (None, finished, Some("bbbb")),
            "the write after one given up" => {
                (Some(""), given_up, Some("bbbb"))
            }
            _ => (None, finished, None),
        };
        let dir = stopped_in(dir, stop, edit);
        let found = &dir.found;
        let hooks = Failing { found, fault };
        let mut env = dir.env();
        env.hooks = &hooks;
        let err = add(&env, &params).unwrap_err();
        assert_eq!(err.code(), Code::Io, "{name}: {err}");
        let first = err.note().map(Msg::text);
        assert_eq!(first.as_deref(), Some(note), "{name}: {err}");
        assert!(!err.message().contains(note), "{name}: {err}");
        if let Some(id) = next {
            env.hooks = &fsio::OsHooks;
            let out = add(&env, &params).unwrap();
            let want = said(&[&format!("1 added as id:{id}: Y")]);
            assert_eq!(out.messages(), want, "{name}: said once");
        }
    }
}

/// The report file of the list cannot be told: for want of a descriptor
/// the finish waits for the next write, else it goes on without that file.
#[test]
fn a_finish_waits_when_the_report_file_cannot_be_told_for_now() {
    for (errno, waits) in [(Errno::MFILE, true), (Errno::ACCESS, false)] {
        let dir = stopped(stopped_archive(), None);
        let at = dir.found.todo.with_file_name("report.txt");
        let report = errs::io(errs::Op::Read, &at, errno.into());
        let got = run::finish(&dir.env(), Err(report));
        assert_eq!(got.is_err(), waits, "{errno:?}");
        let record = dir.found.todo.with_file_name(".todo.txt.lsty-pending");
        assert_eq!(record.is_file(), waits, "{errno:?}");
        assert_eq!(dir.todo().is_empty(), !waits, "{errno:?}");
    }
}

/// An archive that stopped between its files, then another command's
/// write, with or without an edit of the file still to rename: it finishes
/// the stop first, or drops it when that file changed since, and then
/// removes the stale temps the record kept.
#[test]
fn a_stopped_archive_then_an_add() {
    let stop = stopped_archive();
    let edited = "x 2026-09-28 B id:k\nx 2026-09-27 C\nE\n";
    let rows = [
        (None, "Y\n", "finished the write that stopped: todo.txt"),
        (
            Some(edited),
            "x 2026-09-28 B id:k\nx 2026-09-27 C\nE\nY\n",
            "did not finish the write that stopped: todo.txt changed since",
        ),
    ];
    for (edit, todo, note) in rows {
        // A write with nothing to say says the finish alone.
        let dir = stopped(stop, edit);
        let out = run(&dir.env(), "x", false, |_: &mut Tx| Ok(())).unwrap();
        assert_eq!(out.messages(), said(&[note]), "{note}");
        // Every refusal says one given up; only one of what the person read
        // says a finish. No later write says either.
        let refusals = [(list_changed(), true), (gone(), edit.is_some())];
        for (refusal, says) in refusals {
            let dir = stopped(stop, edit);
            let mut refusal = Some(refusal);
            let refuse = |_: &mut Tx| Err(refusal.take().expect("one plan"));
            let err = run(&dir.env(), "x", false, refuse).unwrap_err();
            let want = says.then(|| note.to_owned());
            assert_eq!(err.note().map(Msg::text), want, "{note}: {err}");
            let out = run(&dir.env(), "x", false, |_: &mut Tx| Ok(()));
            assert_eq!(
                out.unwrap().messages(),
                said(&["nothing changed"]),
                "{note}: {err}"
            );
        }
        let dir = stopped(stop, edit);
        let env = dir.env();
        // A stale temp of another process, which the record keeps.
        let stale = dir.found.todo.with_file_name(".todo.txt.lsty-99.tmp");
        fs::write(&stale, "stale").unwrap();
        let params = AddParams {
            texts: vec!["Y".into()],
            date: Toggle::Off,
            ..AddParams::default()
        };
        let out = add(&env, &params).expect(note);
        expect_files(&dir, (todo, Some(ARCH_IN)), note);
        // Only a finish renames the file the person read.
        assert_eq!(out.renumbered(), edit.is_none(), "{note}");
        let y = if edit.is_some() { "4" } else { "1" };
        assert_eq!(
            out.messages(),
            said(&[note, &format!("{y} added as id:aaaa: Y")]),
            "{note}"
        );
        let folder = dir.found.todo.parent().unwrap();
        assert_eq!(
            fsio::test_util::temps(folder),
            [] as [String; 0],
            "{note}"
        );
    }
}

const BEFORE_FIRST_ROWS: &[CrashRow] = &[
    CrashRow {
        name: "archive of two lines",
        todo: ARCH_IN,
        ..CRASH_BASE
    },
    CrashRow {
        name: "archive of one line",
        todo: "x 2026-09-28 B id:k\n",
        ..CRASH_BASE
    },
    CrashRow {
        name: "do with auto-archive",
        todo: AGENT_A,
        auto: true,
        agent: "agent1",
        op: Op::Do(Toggle::Config),
        refs: "id:a",
        ..CRASH_BASE
    },
    CrashRow {
        name: "restore of one line",
        todo: "A\n",
        done: Some(FIX_DONE),
        op: Op::Restore(false),
        refs: "id:k",
        ..CRASH_BASE
    },
];

#[test]
fn a_crash_before_the_first_rename_then_a_retry() {
    for row in BEFORE_FIRST_ROWS {
        let clean = crash_dir(row);
        let mut clean_env = clean.env();
        clean_env.actor = Actor::named(row.agent).unwrap();
        let want = apply(&clean_env, row.op, row.refs).expect(row.name);

        let dir = crash_dir(row);
        let hooks = Crashing::new(Crash::BeforeFirst);
        let mut env = dir.env();
        env.actor = Actor::named(row.agent).unwrap();
        env.hooks = &hooks;
        let err = apply(&env, row.op, row.refs).unwrap_err();
        assert!(fsio::is_crash(&err), "{}: {err}", row.name);
        expect_files(&dir, (row.todo, row.done), row.name);
        env.hooks = &fsio::OsHooks;
        let out = apply(&env, row.op, row.refs).expect(row.name);
        assert_eq!(out.messages(), want.messages(), "{}", row.name);
        assert_eq!(files_of(&dir), files_of(&clean), "{}", row.name);
    }
}

struct RecRow {
    name: &'static str,
    auto: bool,
    want_todo: &'static str,
}

const REC_ROWS: &[RecRow] = &[
    RecRow {
        name: "rec line spawns into todo",
        auto: false,
        want_todo: "A\n2026-09-29 Other rec:1w due:2026-10-06\n",
    },
    RecRow {
        name: "rec line spawns into todo with auto-archive",
        auto: true,
        want_todo: "A\n2026-09-29 Other rec:1w due:2026-10-06\n",
    },
];

#[test]
fn a_rec_line_of_the_done_file_writes_todo_first() {
    for row in REC_ROWS {
        let mut dir = folder("A\n", Some("x 2026-09-01 Z\nOther rec:1w\n"));
        dir.config.auto_archive = row.auto;
        let hooks = Order::default();
        let mut env = dir.env();
        env.hooks = &hooks;
        let out =
            apply(&env, Op::Do(Toggle::Config), "done:2").expect(row.name);
        assert_eq!(
            *hooks.seen.borrow(),
            ["todo.txt", "done.txt"],
            "{}",
            row.name
        );
        assert!(!out.renumbered(), "{}", row.name);
        assert_eq!(dir.plain_todo(), row.want_todo, "{}", row.name);
        let done = "x 2026-09-01 Z\nx 2026-09-29 Other rec:1w\n";
        assert_eq!(dir.done(), done, "{}", row.name);
        let msgs = ["done:2 done: Other", "2 next: Other (due 2026-10-06)"];
        assert_eq!(out.messages(), said(&msgs), "{}", row.name);
    }
}

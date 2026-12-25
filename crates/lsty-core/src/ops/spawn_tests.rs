use super::{
    Actor, ClaimOpts, DoOpts, Env, Outcome, finish, parse_refs, reopen,
    spawn::spawn,
    test_util::{folder, said},
};
use crate::{
    errs::{Code, Msg, Place, Result, Source},
    todotxt::{Line, Nr, Priority},
};

const BEGAN: &str = "started:2026-09-29T0800Z";

#[derive(Clone, Copy)]
enum Op {
    Do,
    Wontdo,
    Reopen,
}

struct Case {
    name: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    refs: &'static str,
    agent: &'static str,
    creation: bool,
    priority: Option<char>,
    archive: bool,
    ops: &'static [Op],
    want: &'static str,
    msgs: &'static [&'static str],
    renumbered: bool,
    spawned: &'static [u32],
}

const BASE: Case = Case {
    name: "",
    todo: "",
    done: None,
    refs: "1",
    agent: "",
    creation: true,
    priority: None,
    archive: false,
    ops: &[Op::Do],
    want: "",
    msgs: &[],
    renumbered: false,
    spawned: &[2],
};

const DATES: &[Case] = &[
    Case {
        name: "a spawn onto a file without a final newline",
        todo: "Water due:2026-10-10 rec:1w",
        want: "x 2026-09-29 Water due:2026-10-10 rec:1w\n\
2026-09-29 Water due:2026-10-06 rec:1w\n",
        msgs: &["1 done: Water", "2 next: Water (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "a text that starts like a stamp still completes the do",
        todo: "2026-09-01 2026-01-01 Fix rec:1w\n",
        creation: false,
        want: "x 2026-09-29 2026-09-01 2026-01-01 Fix rec:1w\n\
               2026-09-01 2026-01-01 Fix rec:1w due:2026-10-06\n",
        msgs: &[
            "1 done: 2026-01-01 Fix",
            "2 next: 2026-01-01 Fix (due 2026-10-06)",
        ],
        spawned: &[2],
        ..BASE
    },
    Case {
        name: "monthly",
        todo: "(B) 2026-09-01 Pay rent +home due:2026-09-30 rec:1m\n",
        want: "x 2026-09-29 2026-09-01 Pay rent +home due:2026-09-30 \
               rec:1m pri:B\n\
               (B) 2026-09-29 Pay rent +home due:2026-10-29 rec:1m\n",
        msgs: &["1 done: Pay rent", "2 next: Pay rent (due 2026-10-29)"],
        ..BASE
    },
    Case {
        name: "strict monthly",
        todo: "(B) 2026-09-01 Pay rent +home due:2026-09-30 rec:+1m\n",
        want: "x 2026-09-29 2026-09-01 Pay rent +home due:2026-09-30 \
               rec:+1m pri:B\n\
               (B) 2026-09-29 Pay rent +home due:2026-10-30 rec:+1m\n",
        msgs: &["1 done: Pay rent", "2 next: Pay rent (due 2026-10-30)"],
        ..BASE
    },
    Case {
        name: "strict with threshold",
        todo: "Water due:2026-10-10 t:2026-10-08 rec:+1w\n",
        want: "x 2026-09-29 Water due:2026-10-10 t:2026-10-08 rec:+1w\n\
               2026-09-29 Water due:2026-10-17 t:2026-10-15 rec:+1w\n",
        msgs: &["1 done: Water", "2 next: Water (due 2026-10-17)"],
        ..BASE
    },
    Case {
        name: "loose with threshold",
        todo: "Water due:2026-10-10 t:2026-10-08 rec:1w\n",
        want: "x 2026-09-29 Water due:2026-10-10 t:2026-10-08 rec:1w\n\
               2026-09-29 Water due:2026-10-06 t:2026-10-04 rec:1w\n",
        msgs: &["1 done: Water", "2 next: Water (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "threshold only",
        todo: "Water t:2026-09-25 rec:2w\n",
        want: "x 2026-09-29 Water t:2026-09-25 rec:2w\n\
               2026-09-29 Water t:2026-10-13 rec:2w\n",
        msgs: &["1 done: Water", "2 next: Water (from 2026-10-13)"],
        ..BASE
    },
    Case {
        name: "threshold only strict",
        todo: "Water t:2026-09-25 rec:+2w\n",
        want: "x 2026-09-29 Water t:2026-09-25 rec:+2w\n\
               2026-09-29 Water t:2026-10-09 rec:+2w\n",
        msgs: &["1 done: Water", "2 next: Water (from 2026-10-09)"],
        ..BASE
    },
    Case {
        name: "neither date",
        todo: "Stretch rec:1d\n",
        want: "x 2026-09-29 Stretch rec:1d\n\
               2026-09-29 Stretch rec:1d due:2026-09-30\n",
        msgs: &["1 done: Stretch", "2 next: Stretch (due 2026-09-30)"],
        ..BASE
    },
    Case {
        name: "month clamps",
        todo: "Report due:2026-01-31 rec:+1m\n",
        want: "x 2026-09-29 Report due:2026-01-31 rec:+1m\n\
               2026-09-29 Report due:2026-02-28 rec:+1m\n",
        msgs: &["1 done: Report", "2 next: Report (due 2026-02-28)"],
        ..BASE
    },
    Case {
        name: "business days",
        todo: "Standup due:2026-10-02 rec:+1b\n",
        want: "x 2026-09-29 Standup due:2026-10-02 rec:+1b\n\
               2026-09-29 Standup due:2026-10-05 rec:+1b\n",
        msgs: &["1 done: Standup", "2 next: Standup (due 2026-10-05)"],
        ..BASE
    },
    Case {
        name: "strict in the past",
        todo: "Old due:2026-08-01 rec:+1w\n",
        want: "x 2026-09-29 Old due:2026-08-01 rec:+1w\n\
               2026-09-29 Old due:2026-08-08 rec:+1w\n",
        msgs: &["1 done: Old", "2 next: Old (due 2026-08-08)"],
        ..BASE
    },
    Case {
        name: "bad due is overwritten",
        todo: "A due:soon rec:1w\n",
        want: "x 2026-09-29 A due:soon rec:1w\n\
               2026-09-29 A due:2026-10-06 rec:1w\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "lead time is kept",
        todo: "Report due:2026-01-31 t:2026-01-29 rec:+1m\n",
        want: "x 2026-09-29 Report due:2026-01-31 t:2026-01-29 rec:+1m\n\
               2026-09-29 Report due:2026-02-28 t:2026-02-26 rec:+1m\n",
        msgs: &["1 done: Report", "2 next: Report (due 2026-02-28)"],
        ..BASE
    },
];

const SHAPE: &[Case] = &[
    Case {
        name: "bad rec",
        todo: "A rec:often\n",
        want: "x 2026-09-29 A rec:often\n",
        msgs: &["1 done: A", "1 has a bad rec: value; no next occurrence"],
        spawned: &[],
        ..BASE
    },
    Case {
        name: "bad rec of an archived task names its done line",
        todo: "A rec:often\nB\n",
        done: Some("x 2026-09-01 Old\n"),
        archive: true,
        want: "\nB\n",
        msgs: &[
            "1 done: A",
            "archived to done.txt as done:2",
            "1 has a bad rec: value; no next occurrence",
        ],
        spawned: &[],
        ..BASE
    },
    Case {
        name: "a bad rec of a done line after an archive names its own line",
        todo: "A\nB\n",
        done: Some("x 2026-09-01 Old\nC rec:zz\n"),
        refs: "1,done:2",
        archive: true,
        want: "\nB\n",
        msgs: &[
            "1 done: A",
            "archived to done.txt as done:3",
            "done:2 done: C",
            "done:2 has a bad rec: value; no next occurrence",
        ],
        spawned: &[],
        ..BASE
    },
    Case {
        name: "a series ended of an archived task names its done line",
        todo: "A rec:1w\nB\n",
        done: Some("x 2026-09-01 Old\n"),
        archive: true,
        ops: &[Op::Wontdo],
        want: "\nB\n",
        msgs: &[
            "1 won't do: A",
            "archived to done.txt as done:2",
            "1 has rec:; the series ended",
        ],
        spawned: &[],
        ..BASE
    },
    Case {
        name: "a claim note of an archived task names its done line",
        todo: "A id:k3f9 started:2026-09-29T0800Z owner:agent1\nB\n",
        done: Some("x 2026-09-01 Old\n"),
        archive: true,
        want: "\nB\n",
        msgs: &[
            "1 done: A",
            "archived to done.txt as done:2",
            "1 was claimed by agent1",
        ],
        spawned: &[],
        ..BASE
    },
    Case {
        name: "first rec counts",
        todo: "A rec:1w rec:1d\n",
        want: "x 2026-09-29 A rec:1w rec:1d\n\
               2026-09-29 A rec:1w rec:1d due:2026-10-06\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "no creation date",
        todo: "2026-09-01 A rec:1w\n",
        creation: false,
        want: "x 2026-09-29 2026-09-01 A rec:1w\nA rec:1w due:2026-10-06\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "next whose text starts as a priority is dated",
        todo: "2026-09-01 (B) Fix rec:1w\n",
        creation: false,
        want: "x 2026-09-29 2026-09-01 (B) Fix rec:1w\n\
               2026-09-01 (B) Fix rec:1w due:2026-10-06\n",
        msgs: &["1 done: (B) Fix", "2 next: (B) Fix (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "next whose text starts as the done mark is dated",
        todo: "2026-09-01 x Fix rec:1w\n",
        creation: false,
        want: "x 2026-09-29 2026-09-01 x Fix rec:1w\n\
               2026-09-01 x Fix rec:1w due:2026-10-06\n",
        msgs: &["1 done: x Fix", "2 next: x Fix (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "default priority is not applied",
        todo: "A rec:1w\n",
        priority: Some('C'),
        want: "x 2026-09-29 A rec:1w\n\
               2026-09-29 A rec:1w due:2026-10-06\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        ..BASE
    },
    Case {
        name: "spawn goes below",
        todo: "A rec:1w\nB\nC\n",
        want: "x 2026-09-29 A rec:1w\n\
               2026-09-29 A rec:1w due:2026-10-06\nB\nC\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        renumbered: true,
        ..BASE
    },
    Case {
        name: "spawn at the end",
        todo: "B\nA rec:1w\n",
        refs: "2",
        want: "B\nx 2026-09-29 A rec:1w\n\
               2026-09-29 A rec:1w due:2026-10-06\n",
        msgs: &["2 done: A", "3 next: A (due 2026-10-06)"],
        spawned: &[3],
        ..BASE
    },
    Case {
        name: "retry is a no-op",
        todo: "A rec:1w\nB\nC\n",
        ops: &[Op::Do, Op::Do],
        want: "x 2026-09-29 A rec:1w\n\
               2026-09-29 A rec:1w due:2026-10-06\nB\nC\n",
        msgs: &["1 is already done"],
        spawned: &[],
        ..BASE
    },
    Case {
        name: "several spawn",
        todo: "A rec:1w\nB rec:1d\n",
        refs: "1,2",
        want: "x 2026-09-29 A rec:1w\n\
               2026-09-29 A rec:1w due:2026-10-06\n\
               x 2026-09-29 B rec:1d\n\
               2026-09-29 B rec:1d due:2026-09-30\n",
        msgs: &[
            "1 done: A",
            "2 next: A (due 2026-10-06)",
            "2 done: B",
            "4 next: B (due 2026-09-30)",
        ],
        spawned: &[2, 4],
        ..BASE
    },
    Case {
        name: "spawn has no id",
        todo: "A id:a rec:1w\nB dep:a\n",
        want: "x 2026-09-29 A id:a rec:1w\n\
               2026-09-29 A rec:1w due:2026-10-06\nB dep:a\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        renumbered: true,
        ..BASE
    },
    Case {
        name: "done task makes no spawn",
        todo: "x 2026-09-28 A rec:1w\n",
        want: "x 2026-09-28 A rec:1w\n",
        msgs: &["1 is already done"],
        spawned: &[],
        ..BASE
    },
    Case {
        name: "crlf",
        todo: "A rec:1w\r\nB\r\n",
        want: "x 2026-09-29 A rec:1w\r\n\
               2026-09-29 A rec:1w due:2026-10-06\r\nB\r\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        renumbered: true,
        ..BASE
    },
    Case {
        name: "reopen leaves the spawn",
        todo: "(B) 2026-09-01 Pay rent due:2026-09-30 rec:1m\n",
        ops: &[Op::Do, Op::Reopen],
        want: "(B) 2026-09-01 Pay rent due:2026-09-30 rec:1m\n\
               (B) 2026-09-29 Pay rent due:2026-10-29 rec:1m\n",
        msgs: &["1 reopened"],
        spawned: &[],
        ..BASE
    },
];

fn apply(env: &Env<'_>, op: Op, refs: &str) -> Result<Outcome> {
    let targets = parse_refs(refs)?;
    match op {
        Op::Do => finish(env, &targets, DoOpts::default()),
        Op::Wontdo => finish(
            env,
            &targets,
            DoOpts {
                wontdo: true,
                ..DoOpts::default()
            },
        ),
        Op::Reopen => reopen(env, &targets, ClaimOpts::default()),
    }
}

/// The CLI says what it said; the line is the one the task is on.
fn named_in_done(case: &Case, out: &Outcome) {
    if !case.archive {
        return;
    }
    let said = out.said().last().and_then(Msg::first_name).expect("name");
    assert_eq!(said.place, Some(Place::Written(Nr::new(2).expect("nr"))));
    assert_eq!(said.source, Source::Done, "{}", case.name);
    // the id the task was read with is the one the note names it by
    let id = case.todo.contains("id:k3f9");
    assert_eq!(said.id.is_some(), id, "{}", case.name);
}

fn check(case: &Case) {
    let dir = folder(case.todo, case.done);
    let mut config = dir.config.clone();
    config.include_creation = case.creation;
    config.auto_archive = case.archive;
    config.default_priority =
        case.priority.and_then(|c| Priority::new(c as u8));
    let mut env = Env::new(&dir.found, &config, &dir.clock);
    env.record_undo = true;
    env.ids = &dir.ids;
    env.actor = Actor::named(case.agent).expect("actor");
    let mut last = None;
    for &op in case.ops {
        last = Some(apply(&env, op, case.refs).expect(case.name));
    }
    let out = last.expect("an operation");
    assert_eq!(dir.plain_todo(), case.want, "{}", case.name);
    assert_eq!(out.messages(), said(case.msgs), "{}", case.name);
    assert_eq!(out.renumbered(), case.renumbered, "{}", case.name);
    let spawned: Vec<u32> = out
        .spawned()
        .iter()
        .filter_map(|id| out.after().task(*id))
        .map(|task| task.nr().get())
        .collect();
    assert_eq!(spawned, case.spawned, "{}", case.name);
    named_in_done(case, &out);
    if case.name == "several spawn" {
        assert_eq!(out.undo().map(|u| u.files.len()), Some(1));
    }
}

#[test]
fn dates_of_the_spawn() {
    DATES.iter().for_each(check);
}

#[test]
fn shape_of_the_spawn() {
    SHAPE.iter().for_each(check);
}

#[test]
fn claim_and_id_are_dropped() {
    let todo = format!(
        "A id:k3f9 {BEGAN} owner:agent1 dep:zz file:a.md rec:1w \
         ended:2026-09-28T0800Z\n"
    );
    let dir = folder(&todo, None);
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let out = finish(&env, &parse_refs("id:k3f9").expect("refs"), {
        DoOpts::default()
    })
    .expect("do");
    let want = format!(
        "x 2026-09-29 A id:k3f9 {BEGAN} owner:agent1 dep:zz file:a.md \
         rec:1w ended:2026-09-29T0900Z\n\
         2026-09-29 A dep:zz file:a.md rec:1w due:2026-10-06\n"
    );
    assert_eq!(dir.plain_todo(), want);
    assert_eq!(
        out.messages(),
        said(&["k3f9 done: A", "2 next: A (due 2026-10-06)"])
    );
}

#[test]
fn dependents_are_satisfied_by_the_completed_task() {
    let dir = folder("A id:a rec:1w\nB dep:a\n", None);
    let env = dir.env();
    apply(&env, Op::Do, "1").expect("do");
    let out = apply(&env, Op::Do, "3").expect("do B");
    assert_eq!(out.messages(), said(&["3 done: B"]));
}

#[test]
fn spawn_keeps_dependencies_and_may_be_blocked() {
    let dir = folder("B id:b\nA dep:b rec:1w\n", None);
    let env = dir.env();
    let targets = parse_refs("2").expect("refs");
    let opts = DoOpts {
        ignore_blocked: true,
        ..DoOpts::default()
    };
    let out = finish(&env, &targets, opts).expect("do");
    let spawned = out.spawned().first().and_then(|i| out.after().task(*i));
    assert!(spawned.is_some_and(crate::list::Task::blocked));
}

#[test]
fn done_file_line_spawns_at_the_end_of_the_todo_file() {
    let dir = folder("A rec:1d\nB\n", Some("x 2026-09-01 Z\nOther rec:1w\n"));
    let out = apply(&dir.env(), Op::Do, "done:2,1").expect("do");
    assert_eq!(
        dir.plain_todo(),
        "x 2026-09-29 A rec:1d\n2026-09-29 A rec:1d due:2026-09-30\nB\n\
         2026-09-29 Other rec:1w due:2026-10-06\n"
    );
    assert_eq!(dir.done(), "x 2026-09-01 Z\nx 2026-09-29 Other rec:1w\n");
    assert_eq!(
        out.messages(),
        said(&[
            "done:2 done: Other",
            "4 next: Other (due 2026-10-06)",
            "1 done: A",
            "2 next: A (due 2026-09-30)",
        ])
    );
}

const COPY: &str = "x 2026-09-28 2026-09-20 Fix +w id:a \
                    started:2026-09-29T0800Z ended:2026-09-29T0900Z \
                    owner:agent1 due:2026-10-01 pri:B wontdo:true";

#[test]
#[expect(clippy::too_many_lines, reason = "a table of rows")]
fn copy_of_a_line() {
    for (name, line, creation, want) in [
        (
            "done line with a creation date",
            COPY,
            true,
            "(B) 2026-09-29 Fix +w due:2026-10-01",
        ),
        (
            "done line without one",
            COPY,
            false,
            "(B) Fix +w due:2026-10-01",
        ),
        (
            "text that starts like a stamp, creation on",
            "2026-09-01 2026-01-01 Fix",
            true,
            "2026-09-29 2026-01-01 Fix",
        ),
        (
            "a second date",
            "2026-09-01 2026-01-01 Fix",
            false,
            "2026-09-01 2026-01-01 Fix",
        ),
        (
            "a priority word",
            "2026-09-01 (B) Fix",
            false,
            "2026-09-01 (B) Fix",
        ),
        (
            "a done mark word of a done line",
            "x 2026-09-28 x Fix",
            false,
            "2026-09-29 x Fix",
        ),
        (
            "a done mark word a claim stood before",
            "owner:z x 2026-09-01 foo rec:1w",
            false,
            "2026-09-29 x 2026-09-01 foo rec:1w",
        ),
        (
            "a done mark word an id stood before",
            "id:a x Fix rec:1d",
            false,
            "2026-09-29 x Fix rec:1d",
        ),
        (
            "a date word an id stood before",
            "id:a 2026-01-01 rec:1d",
            false,
            "2026-09-29 2026-01-01 rec:1d",
        ),
        (
            "a priority word an id stood before",
            "id:a (B) Fix rec:1d",
            false,
            "2026-09-29 (B) Fix rec:1d",
        ),
        (
            "a done line whose first wontdo: is not true",
            "x 2026-09-28 Fix wontdo:false wontdo:true",
            false,
            "Fix wontdo:false wontdo:true",
        ),
    ] {
        let dir = folder("", None);
        let mut config = dir.config.clone();
        config.include_creation = creation;
        let env = Env::new(&dir.found, &config, &dir.clock);
        let got = spawn(&env, &Line::parse(line));
        assert_eq!(got.raw(), want.as_bytes(), "{name}");
    }
}

#[test]
fn spawn_past_the_last_year_is_refused() {
    let dir = folder("A due:9999-12-01 rec:+1y\n", None);
    let err = apply(&dir.env(), Op::Do, "1").expect_err("refused");
    assert_eq!(err.code(), Code::InvalidValue);
    assert_eq!(
        err.message(),
        "the next occurrence is outside the years 0000 to 9999"
    );
    assert_eq!(err.text("field"), Some("rec"));
    assert_eq!(err.text("value"), Some("+1y"));
    assert_eq!(err.task().map(|r| r.nr.get()), Some(1));
    assert_eq!(dir.todo(), "A due:9999-12-01 rec:+1y\n");
}

#[test]
fn each_next_occurrence_gets_its_own_id_at_the_end() {
    let dir = folder("A rec:1w\nB id:b rec:1d +p\n", None);
    apply(&dir.env(), Op::Do, "1,2").expect("do");
    assert_eq!(
        dir.todo(),
        "x 2026-09-29 A rec:1w\n2026-09-29 A rec:1w due:2026-10-06 id:aaaa\n\
         x 2026-09-29 B id:b rec:1d +p\n\
         2026-09-29 B rec:1d +p due:2026-09-30 id:bbbb\n"
    );
}

use super::{
    Actor, ClaimOpts, DoOpts, Env, Outcome, Toggle, finish, parse_refs,
    reopen, start, stop,
    test_util::{folder, parts, said},
};
use crate::{
    errs::{self, Code, Field, Result, Source},
    list::{State, Task},
};

#[derive(Clone, Copy)]
enum Op {
    Start,
    Stop,
    Do,
    DoIgnoring,
    DoArchived,
    Reopen,
}

fn apply(env: &Env<'_>, op: Op, refs: &str) -> Result<Outcome> {
    let targets = parse_refs(refs)?;
    let claim = ClaimOpts::default();
    match op {
        Op::Start => start(env, &targets, claim),
        Op::Stop => stop(env, &targets, claim),
        Op::Do => finish(env, &targets, DoOpts::default()),
        Op::DoIgnoring => finish(
            env,
            &targets,
            DoOpts {
                ignore_blocked: true,
                ..DoOpts::default()
            },
        ),
        Op::DoArchived => finish(
            env,
            &targets,
            DoOpts {
                archive: Toggle::On,
                ..DoOpts::default()
            },
        ),
        Op::Reopen => reopen(env, &targets, claim),
    }
}

struct Case {
    name: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    refs: &'static str,
    keep: bool,
    ops: &'static [Op],
    want: &'static str,
    msgs: &'static [&'static str],
    state: Option<State>,
    no_op: bool,
    blocked: bool,
}

const BASE: Case = Case {
    name: "",
    todo: "",
    done: None,
    refs: "1",
    keep: true,
    ops: &[],
    want: "",
    msgs: &[],
    state: None,
    no_op: false,
    blocked: false,
};

const CASES_A: &[Case] = &[
    Case {
        name: "start",
        todo: "(A) Call client +work\n",
        ops: &[Op::Start],
        want: "(A) Call client +work started:2026-09-29T0900Z\n",
        msgs: &["1 started"],
        state: Some(State::Doing),
        ..BASE
    },
    Case {
        name: "start again",
        todo: "(A) Call client +work\n",
        ops: &[Op::Start, Op::Start],
        want: "(A) Call client +work started:2026-09-29T0900Z\n",
        msgs: &["1 is already underway"],
        state: Some(State::Doing),
        no_op: true,
        ..BASE
    },
    Case {
        name: "dangling dep does not block",
        todo: "B dep:zz\n",
        ops: &[Op::Start],
        want: "B dep:zz started:2026-09-29T0900Z\n",
        msgs: &["1 started"],
        state: Some(State::Doing),
        ..BASE
    },
    Case {
        name: "reopen of a prerequisite stops what waits for it",
        todo: "x 2026-09-28 A id:a\nB dep:a started:2026-09-29T0800Z\n",
        ops: &[Op::Reopen],
        want: "A id:a\nB dep:a\n",
        msgs: &["1 reopened", "2 stopped: waits for 1"],
        ..BASE
    },
    Case {
        name: "reopen of a prerequisite keeps the text of what waits for it",
        todo: "x 2026-09-28 A id:a\nstarted:2026-09-29T0800Z 2026-01-01 B dep:a\n",
        ops: &[Op::Reopen],
        want: "A id:a\n2026-09-29 2026-01-01 B dep:a\n",
        msgs: &["1 reopened", "2 stopped: waits for 1"],
        ..BASE
    },
    // no open loop: one task on it is done
    Case {
        name: "do of a blocked task on a cycle, its other task open",
        todo: "A id:a dep:b\nB id:b dep:a\n",
        ops: &[Op::DoIgnoring],
        want: "x 2026-09-29 A id:a dep:b\nB id:b dep:a\n",
        msgs: &["1 done: A"],
        ..BASE
    },
    Case {
        name: "reopen of one of two done tasks that wait for each other",
        todo: "x 2026-09-28 A id:a dep:b\nx 2026-09-28 B id:b dep:a\n",
        ops: &[Op::Reopen],
        want: "A id:a dep:b\nx 2026-09-28 B id:b dep:a\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "reopen of a done line that is its mark alone",
        todo: "x \nB\n",
        ops: &[Op::Reopen],
        want: "\nB\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "a claimed line of tags is named without its claim",
        todo: "+proj started:2026-09-29T0800Z owner:a1 id:k\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 +proj started:2026-09-29T0800Z ended:2026-09-29T0900Z id:k\n",
        msgs: &["1 done: +proj id:k", "1 was claimed by a1"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "a finish keeps another's owner: a line of tags is named by them",
        todo: "owner:bob\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 owner:bob\n",
        msgs: &["1 done: owner:bob"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "a finish drops another's owner: a unicode space names the line",
        todo: "\u{a0} owner:bob\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 \u{a0}\n",
        msgs: &["1 done: \u{a0}"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "stop leaves a unicode space alone",
        todo: "\u{a0}\n",
        ops: &[Op::Start, Op::Stop],
        want: "\u{a0}\n",
        msgs: &["1 stopped"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "stop",
        todo: "A started:2026-09-29T0800Z owner:agent1 +w\n",
        ops: &[Op::Stop],
        want: "A +w\n",
        msgs: &["1 stopped", "1 was claimed by agent1"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "stop a task",
        todo: "A\n",
        ops: &[Op::Stop],
        want: "A\n",
        msgs: &["1 is not underway"],
        state: Some(State::Todo),
        no_op: true,
        ..BASE
    },
    Case {
        name: "a finish drops another's owner: before a date and a space",
        todo: "owner:bob 2026-09-01 \n",
        ops: &[Op::Do],
        want: "x 2026-09-29 2026-09-29 2026-09-01 \n",
        msgs: &["1 done: 2026-09-01"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "a start that dates a date word keeps the space after it",
        todo: "owner:bob 2026-09-01 \n",
        ops: &[Op::Start],
        want: "2026-09-29 2026-09-01  started:2026-09-29T0900Z\n",
        msgs: &["1 started"],
        state: Some(State::Doing),
        ..BASE
    },
    Case {
        name: "a reopen gives a lone x no date",
        todo: "x 2026-09-28 x wontdo:true\n",
        ops: &[Op::Reopen],
        want: "x\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "a reopen gives a lone (A) no date",
        todo: "x 2026-09-28 (A) wontdo:true\n",
        ops: &[Op::Reopen],
        want: "(A)\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "a reopen of a task without text leaves no blank line",
        todo: "x 2026-09-28  \n",
        ops: &[Op::Reopen],
        want: "2026-09-29  \n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "a finish gives a date word that a tab follows no date",
        todo: "(A) owner:me 2026-09-01 pri:B\t+p\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 2026-09-01\t+p pri:A\n",
        msgs: &["1 done: 2026-09-01"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "stop a done",
        todo: "x 2026-09-28 A started:2026-09-29T0800Z\n",
        ops: &[Op::Stop],
        want: "x 2026-09-28 A started:2026-09-29T0800Z\n",
        msgs: &["1 is not underway"],
        state: Some(State::Done),
        no_op: true,
        ..BASE
    },
    Case {
        name: "stop a blocked",
        todo: "A id:a\nB dep:a started:2026-09-29T0800Z\n",
        refs: "2",
        ops: &[Op::Stop],
        want: "A id:a\nB dep:a\n",
        msgs: &["2 stopped"],
        state: Some(State::Todo),
        ..BASE
    },
];

const CASES_B: &[Case] = &[
    Case {
        name: "do",
        todo: "(A) 2026-09-20 Call client +work started:2026-09-29T0900Z\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 2026-09-20 Call client +work \
               started:2026-09-29T0900Z ended:2026-09-29T0900Z pri:A\n",
        msgs: &["1 done: Call client"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do replaces an ended: it finds on a task that is underway",
        todo: "A started:2026-09-29T0800Z ended:2026-09-28T0800Z \
               ended:2026-09-28T0900Z\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 A started:2026-09-29T0800Z \
               ended:2026-09-29T0900Z\n",
        msgs: &["1 done: A"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do a task with ended: stamps nothing",
        todo: "A ended:2026-09-28T0800Z\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 A ended:2026-09-28T0800Z\n",
        msgs: &["1 done: A"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do, reopen and do again stamps the new end",
        todo: "A started:2026-09-29T0800Z\n",
        ops: &[Op::Do, Op::Reopen, Op::Do],
        want: "x 2026-09-29 A started:2026-09-29T0800Z \
               ended:2026-09-29T0900Z\n",
        msgs: &["1 done: A"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do plain",
        todo: "Buy milk\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 Buy milk\n",
        msgs: &["1 done: Buy milk"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do without keep_priority",
        todo: "(A) Call\n",
        keep: false,
        ops: &[Op::Do],
        want: "x 2026-09-29 Call\n",
        msgs: &["1 done: Call"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do replaces pri tags",
        todo: "(A) Call pri:C\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 Call pri:A\n",
        msgs: &["1 done: Call"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do again",
        todo: "Buy\n",
        ops: &[Op::Do, Op::Do],
        want: "x 2026-09-29 Buy\n",
        msgs: &["1 is already done"],
        state: Some(State::Done),
        no_op: true,
        ..BASE
    },
    Case {
        name: "do blocked with ignore",
        todo: "A id:a\nB dep:a\n",
        refs: "2",
        ops: &[Op::DoIgnoring],
        want: "A id:a\nx 2026-09-29 B dep:a\n",
        msgs: &["2 done: B"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do mixed",
        todo: "A\nx 2026-09-28 B\n",
        refs: "1,2",
        ops: &[Op::Do],
        want: "x 2026-09-29 A\nx 2026-09-28 B\n",
        msgs: &["1 done: A", "2 is already done"],
        ..BASE
    },
    Case {
        name: "do two",
        todo: "A\nB\n",
        refs: "1,2",
        ops: &[Op::Do],
        want: "x 2026-09-29 A\nx 2026-09-29 B\n",
        msgs: &["1 done: A", "2 done: B"],
        ..BASE
    },
    Case {
        name: "do archived",
        todo: "A\n",
        done: Some("x 2026-09-28 B\n"),
        refs: "done:1",
        ops: &[Op::Do],
        want: "A\n",
        msgs: &["done:1 is already done"],
        state: Some(State::Done),
        no_op: true,
        ..BASE
    },
    Case {
        name: "crlf",
        todo: "A\r\nB\r\nC",
        ops: &[Op::Do],
        want: "x 2026-09-29 A\r\nB\r\nC",
        msgs: &["1 done: A"],
        state: Some(State::Done),
        ..BASE
    },
];

const CASES_C: &[Case] = &[
    Case {
        name: "reopen",
        todo: "x 2026-09-29 2026-09-20 Call +work started:2026-09-29T0900Z \
               ended:2026-09-29T1000Z pri:A\n",
        ops: &[Op::Reopen],
        want: "(A) 2026-09-20 Call +work started:2026-09-29T0900Z\n",
        msgs: &["1 reopened; yours again"],
        state: Some(State::Doing),
        ..BASE
    },
    Case {
        name: "reopen never started",
        todo: "x 2026-09-29 Buy\n",
        ops: &[Op::Reopen],
        want: "Buy\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "reopen first valid pri",
        todo: "x 2026-09-29 Buy pri:b pri:C\n",
        ops: &[Op::Reopen],
        want: "(C) Buy\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "reopen ignores other tags with a letter value",
        todo: "x 2026-09-29 Buy proj:B\n",
        ops: &[Op::Reopen],
        want: "Buy proj:B\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "reopen keeps a left priority",
        todo: "x (A) 2026-09-28 Fix pri:B\n",
        ops: &[Op::Reopen],
        want: "(A) Fix\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "reopen without date",
        todo: "x Fix\n",
        ops: &[Op::Reopen],
        want: "Fix\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "reopen of a text that starts as the done mark dates it",
        todo: "x 2026-09-28 x Fix id:k\n",
        ops: &[Op::Reopen],
        want: "2026-09-29 x Fix id:k\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "reopen open",
        todo: "Buy\n",
        ops: &[Op::Reopen],
        want: "Buy\n",
        msgs: &["1 is already open"],
        state: Some(State::Todo),
        no_op: true,
        ..BASE
    },
    Case {
        name: "reopen blocked",
        todo: "A id:a\nx 2026-09-29 B dep:a\n",
        refs: "2",
        ops: &[Op::Reopen],
        want: "A id:a\nB dep:a\n",
        msgs: &["2 reopened"],
        state: Some(State::Todo),
        blocked: true,
        ..BASE
    },
    Case {
        name: "do then reopen",
        todo: "(B) 2026-09-20 Call +w @p due:2026-10-01\n",
        ops: &[Op::Do, Op::Reopen],
        want: "(B) 2026-09-20 Call +w @p due:2026-10-01\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "stop dates a text that a claim stood before as a done mark word",
        todo: "started:2026-09-29T0900Z x marks spot\n",
        ops: &[Op::Stop],
        want: "2026-09-29 x marks spot\n",
        msgs: &["1 stopped"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "do with keep priority dates a text that a pri tag stood before",
        todo: "(A) pri:B 2026-09-01 foo\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 2026-09-29 2026-09-01 foo pri:A\n",
        msgs: &["1 done: 2026-09-01 foo"],
        keep: true,
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "do with keep priority dates a text that is one date word",
        todo: "(A) 2026-01-01\n",
        ops: &[Op::Do],
        want: "x 2026-09-29 2026-09-29 2026-01-01 pri:A\n",
        msgs: &["1 done: 2026-01-01"],
        state: Some(State::Done),
        ..BASE
    },
    Case {
        name: "reopen takes pri tags off and dates a text that would start with a stamp",
        todo: "x 2026-09-29 pri:A 2026-09-20 Buy\n",
        ops: &[Op::Reopen],
        want: "(A) 2026-09-29 2026-09-20 Buy\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
    Case {
        name: "reopen a line from another tool keeps its priority",
        todo: "x (A) 2026-09-29 2026-09-20 Fix\n",
        ops: &[Op::Reopen],
        want: "(A) 2026-09-20 Fix\n",
        msgs: &["1 reopened"],
        state: Some(State::Todo),
        ..BASE
    },
];

const BLANK: &[(&str, Op)] = &[
    ("start blank", Op::Start),
    ("stop blank", Op::Stop),
    ("do blank", Op::Do),
    ("reopen blank", Op::Reopen),
];

fn check(case: &Case) -> Outcome {
    let dir = folder(case.todo, case.done);
    let mut config = dir.config.clone();
    config.keep_priority = case.keep;
    let env = Env::new(&dir.found, &config, &dir.clock);
    let mut last = None;
    for &op in case.ops {
        last = Some(apply(&env, op, case.refs).expect(case.name));
    }
    let out = last.expect("an operation");
    assert_eq!(dir.todo(), case.want, "{}", case.name);
    assert_eq!(out.messages(), said(case.msgs), "{}", case.name);
    assert_eq!(out.no_op(), case.no_op, "{}", case.name);
    let task = out.tasks_after().next();
    if let (Some(want), Some(task)) = (case.state, task) {
        assert_eq!(task.state(), want, "{}", case.name);
    }
    if case.blocked {
        assert!(task.is_some_and(Task::blocked), "{}", case.name);
    }
    out
}

/// A count in place of the messages reports the change as they did: one
/// report, the count, when they had any.
fn counts_as_one_report(mut out: Outcome, name: &str) {
    let had = !out.reports().is_empty();
    out.count(errs::Count::Tasks(2, errs::Tasks::Changed(true)));
    let want: &[usize] = if had { &[0] } else { &[] };
    assert_eq!(out.reports(), want, "{name}: reports");
}

#[test]
fn lifecycle_rows() {
    for case in CASES_A.iter().chain(CASES_B).chain(CASES_C) {
        counts_as_one_report(check(case), case.name);
    }
}

#[test]
fn blank_lines_are_already_deleted() {
    for &(name, op) in BLANK {
        let dir = folder("A\n\nB\n", None);
        let out = apply(&dir.env(), op, "2").expect(name);
        assert_eq!(out.messages(), said(&["2 already gone"]), "{name}");
        assert!(out.no_op(), "{name}");
        assert_eq!(dir.todo(), "A\n\nB\n", "{name}");
    }
}

#[test]
fn start_and_do_follow_the_zone() {
    let dir = folder("A\n", None);
    let tz = jiff::tz::TimeZone::get("Australia/Sydney").expect("zone");
    let now = "2026-09-29T22:30Z".parse().expect("instant");
    let clock = crate::dates::Clock::new(&|_| None, now, tz).expect("clock");
    let env = Env::new(&dir.found, &dir.config, &clock);
    apply(&env, Op::Start, "1").expect("start");
    apply(&env, Op::Do, "1").expect("do");
    assert_eq!(
        dir.todo(),
        "x 2026-09-30 A started:2026-09-29T2230Z ended:2026-09-29T2230Z\n"
    );
}

/// Name, file, refs, op, code, message, hint, state field.
type ErrRow = (
    &'static str,
    &'static str,
    &'static str,
    Op,
    Code,
    &'static str,
    &'static str,
    &'static str,
);

const ERRORS: &[ErrRow] = &[
    (
        "start done",
        "x 2026-09-28 Fix\n",
        "1",
        Op::Start,
        Code::WrongState,
        "1 is done",
        "use lsty reopen 1 first",
        "done",
    ),
    (
        "start done, the call over one that reopening empties",
        "x 2026-09-28 Fix\nx 2026-09-29 pri:A\n",
        "1,2",
        Op::Start,
        Code::WrongState,
        "1 is done",
        "use lsty reopen 1 first",
        "done",
    ),
    (
        "start blocked",
        "A id:a\nB dep:a\n",
        "2",
        Op::Start,
        Code::Blocked,
        "task 2 is blocked by 1 (A)",
        "finish what it waits for first",
        "",
    ),
    (
        "start blocked by a line of tags, named by them",
        "+proj started:2026-09-29T0800Z id:k\nB dep:k\n",
        "2",
        Op::Start,
        Code::Blocked,
        "task 2 is blocked by 1 (+proj id:k)",
        "finish what it waits for first",
        "",
    ),
    (
        "start of another's claim on a blocked task",
        "A id:a\nB dep:a started:2026-09-29T0800Z owner:agent2\n",
        "2",
        Op::Start,
        Code::Blocked,
        "task 2 is blocked by 1 (A)",
        "finish what it waits for first",
        "",
    ),
    (
        "start in a cycle",
        "A id:a dep:b\nB id:b dep:a\n",
        "1",
        Op::Start,
        Code::Blocked,
        "task 1 is blocked by 2 (B) (dependency cycle)",
        "use lsty undep 1 on 2 first",
        "",
    ),
    (
        "cycle names every link back, and prerequisites outside it",
        "A id:a dep:c dep:b dep:d\nB id:b dep:a\nC id:c\nD id:d dep:b\n",
        "1",
        Op::Start,
        Code::Blocked,
        "task 1 is blocked by 3 (C), 2 (B), 4 (D) (dependency cycle)",
        "use lsty undep 1 on 2 4 first",
        "",
    ),
    (
        "start in a cycle on a twin, off which no undep takes a dep",
        "A id:a dep:w\nB id:w dep:a\nC id:a\n",
        "2",
        Op::Start,
        Code::Blocked,
        "task 2 is blocked by 1 (A) (dependency cycle)",
        "use lsty id 1 --expect 'A' to give one a new id",
        "",
    ),
    (
        "start of a twin in a cycle, which an undep opens",
        "A id:a dep:w\nB id:w dep:a\nC id:a\n",
        "1",
        Op::Start,
        Code::Blocked,
        "task 1 is blocked by 2 (B) (dependency cycle)",
        "use lsty undep 1 on 2 first",
        "",
    ),
    (
        "cycle through a twin beside another link back",
        "B id:w dep:c dep:a\nC id:c dep:w\nA id:a dep:w\nD id:a\n",
        "1",
        Op::Start,
        Code::Blocked,
        "task 1 is blocked by 2 (C), 3 (A) (dependency cycle)",
        "use lsty id 3 --expect 'A' to give one a new id",
        "",
    ),
    (
        "a reopen that would bring a loop on a twin back",
        "A id:a dep:h\nx 2026-09-28 H id:h dep:a\nC id:a\n",
        "2",
        Op::Reopen,
        Code::Cycle,
        "2 → 1 → 2 is a dependency cycle",
        "use lsty id 1 --expect 'A' to give one a new id",
        "",
    ),
    (
        "a reopen that would bring a loop back",
        "B id:b dep:h\nx 2026-09-28 H id:h dep:b\n",
        "2",
        Op::Reopen,
        Code::Cycle,
        "2 → 1 → 2 is a dependency cycle",
        "use lsty undep 2 on 1 first",
        "",
    ),
    (
        "a reopen that would bring two loops back names the first",
        "x 2026-09-28 A id:a dep:b\nx 2026-09-28 B id:b dep:a\n\
         x 2026-09-28 C id:c dep:d\nx 2026-09-28 D id:d dep:c\n",
        "3,4,1,2",
        Op::Reopen,
        Code::Cycle,
        "1 → 2 → 1 is a dependency cycle",
        "use lsty undep 1 on 2 first",
        "",
    ),
    (
        "a reopen that would bring two loops back names the shorter",
        "x 2026-09-28 P id:p dep:z\nZ id:z dep:a dep:p\nA id:a dep:p\n",
        "1",
        Op::Reopen,
        Code::Cycle,
        "1 → 2 → 1 is a dependency cycle",
        "use lsty undep 1 on 2 first",
        "",
    ),
    (
        "stop that would empty",
        "started:2026-09-29T0800Z\nB\n",
        "1",
        Op::Stop,
        Code::WrongState,
        "1 would be empty",
        "use lsty del 1",
        "doing",
    ),
    (
        "stop that would leave a bare priority",
        "(A) started:2026-09-29T0800Z owner:x\n",
        "1",
        Op::Stop,
        Code::WrongState,
        "1 would be empty",
        "use lsty del 1",
        "doing",
    ),
    (
        "reopen that would leave a bare priority",
        "x 2026-09-29 pri:A\n",
        "1",
        Op::Reopen,
        Code::WrongState,
        "1 would be empty",
        "use lsty del 1",
        "done",
    ),
    (
        "do blocked",
        "A id:a\nB dep:a\n",
        "2",
        Op::Do,
        Code::Blocked,
        "task 2 is blocked by 1 (A)",
        "finish what it waits for first, or use lsty do 2 --ignore-blocked",
        "",
    ),
    (
        "do several with a blocked one",
        "A id:a\nB dep:a\nC\n",
        "3,2",
        Op::Do,
        Code::Blocked,
        "task 2 is blocked by 1 (A)",
        "finish what it waits for first, or use lsty do 3 2 --ignore-blocked",
        "",
    ),
    (
        "do the second of two blocked twins",
        "B id:b dep:a\nB id:b dep:a\nA id:a\n",
        "2",
        Op::Do,
        Code::Blocked,
        "task 2 is blocked by 3 (A)",
        "finish what it waits for first, or use lsty do 2 --ignore-blocked",
        "",
    ),
    (
        "do that would archive a blocked twin alone",
        "B id:b\nA id:a dep:b\nC id:a\n",
        "2",
        Op::DoArchived,
        Code::Blocked,
        "task 2 is blocked by 1 (B)",
        "use lsty id 2 --expect 'A' to give one a new id",
        "",
    ),
    (
        "do that would archive blocked twins together",
        "B id:b\nA id:a dep:b\nC id:a\n",
        "2,3",
        Op::DoArchived,
        Code::Blocked,
        "task 2 is blocked by 1 (B)",
        "finish what it waits for first, \
         or use lsty do 2 3 --archive --ignore-blocked",
        "",
    ),
    (
        "do that would pass over the done twin of a blocked one",
        "B id:b\nA id:a dep:b\nx 2026-09-28 C id:a\n",
        "2,3",
        Op::DoArchived,
        Code::Blocked,
        "task 2 is blocked by 1 (B)",
        "use lsty id 2 --expect 'A' to give one a new id",
        "",
    ),
    (
        "do that would archive two twins of three",
        "B id:b\nA id:a dep:b\nC id:a\nD id:a\n",
        "2,3",
        Op::DoArchived,
        Code::Blocked,
        "task 2 is blocked by 1 (B)",
        "use lsty id 2 --expect 'A' to give one a new id",
        "",
    ),
    (
        "do that would archive a twin beside a blocked task",
        "B id:b\nA id:a dep:b\nC id:c\nD id:c\n",
        "2,3",
        Op::DoArchived,
        Code::Blocked,
        "task 2 is blocked by 1 (B)",
        "use lsty id 3 --expect 'C' to give one a new id",
        "",
    ),
];

#[test]
fn lifecycle_errors() {
    for &(name, todo, refs, op, code, msg, hint, state) in ERRORS {
        let dir = folder(todo, None);
        let err = apply(&dir.env(), op, refs).expect_err(name);
        let (got_code, got_msg, got_hint) = parts(&err);
        assert_eq!((got_code, got_msg), (code, msg), "{name}");
        if !hint.is_empty() {
            assert_eq!(got_hint, hint, "{name}");
        }
        if !state.is_empty() {
            assert_eq!(err.text("state"), Some(state), "{name}");
        }
        assert_eq!(dir.todo(), todo, "{name}: the file changed");
    }
}

const FINISH: &str = "finish what it waits for first";
const UNDEP: &str = "use lsty undep id:w on id:a first";
const RENEW: &str = "use lsty id 1 --expect 'A' to give it a new id";
const RENEW_ONE: &str = "use lsty id 1 --expect 'A' to give one a new id";

/// The files, the change an agent asks of `id:w`, and how the refusal names
/// the blocker and ends. It reads a blocker by the id that finds that very
/// task (the todo line before its done copies) and that lsty takes, else by
/// its line. On a cycle the hint takes a `dep:` off, by id, or first gives a
/// task no id finds a new one.
type Wait = (&'static [u8], &'static str, Op, &'static str, &'static str);

const WAITS: [Wait; 13] = [
    (b"A id:a\nB id:w dep:a\n", "", Op::Start, "id:a", FINISH),
    (
        b"A id:a\nB id:w dep:a\n",
        "x 2026-09-28 A id:a\n",
        Op::Start,
        "id:a",
        FINISH,
    ),
    (
        b"A id:a\nB id:w dep:a started:2026-09-29T0800Z owner:agent1\n",
        "",
        Op::Do,
        "id:a",
        "finish what it waits for first, \
     or use lsty do id:w --ignore-blocked",
    ),
    (
        b"A id:a\nB id:w dep:a\nA id:a\n",
        "",
        Op::Start,
        "1",
        FINISH,
    ),
    (
        b"A id:a\nB id:w dep:a\n",
        "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\n",
        Op::Start,
        "id:a",
        FINISH,
    ),
    (
        b"A id:old/key\nB id:w dep:old/key\n",
        "",
        Op::Start,
        "1",
        FINISH,
    ),
    (b"A id:a+b\nB id:w dep:a+b\n", "", Op::Start, "1", FINISH),
    (
        b"A id:a\xff\nB id:w dep:a\xff\n",
        "",
        Op::Start,
        "1",
        FINISH,
    ),
    (
        b"A id:a dep:w\nB id:w dep:a\n",
        "",
        Op::Start,
        "id:a",
        UNDEP,
    ),
    (b"A id:a+b dep:w\nB id:w dep:a+b\n", "", Op::Do, "1", RENEW),
    (
        b"A id:a dep:w\nB id:w dep:a\nC id:a\n",
        "",
        Op::Start,
        "1",
        RENEW_ONE,
    ),
    (
        b"A id:a+b dep:w\nB id:w dep:a+b\n",
        "x 2026-09-28 A id:a+b\n",
        Op::Start,
        "1",
        RENEW,
    ),
    // none where the id it would draw closes a loop
    (
        b"A id:a/k dep:w dep:nazm\nB id:w dep:a/k\n",
        "",
        Op::Start,
        "1",
        "",
    ),
];

#[test]
fn blocked_error_names_the_blockers() {
    let dir = folder("A id:a\nB dep:a\n", None);
    let err = apply(&dir.env(), Op::Start, "2").expect_err("blocked");
    let Some(Field::Refs(blockers)) = err.field("blockers") else {
        panic!("no blockers");
    };
    assert_eq!(blockers.len(), 1);
    assert_eq!(blockers[0].nr.to_string(), "1");
    assert_eq!(blockers[0].id.as_deref(), Some("a"));
    assert_eq!(blockers[0].source, Source::Todo);
    for (todo, done, op, name, hint) in WAITS {
        let done = (!done.is_empty()).then_some(done);
        let dir = folder(todo, done);
        let mut env = dir.env();
        env.actor = Actor::named("agent1").expect("actor");
        let err = apply(&env, op, "id:w").expect_err(name);
        let todo = todo.escape_ascii();
        let (_, said, hinted) = parts(&err);
        let on_cycle = !hint.starts_with(FINISH);
        let mark = if on_cycle { " (dependency cycle)" } else { "" };
        let want = format!("task w is blocked by {name} (A){mark}");
        assert_eq!((said, hinted), (want.as_str(), hint), "{todo}");
        // Its reference carries that id too, and no id that misses it.
        let Some(Field::Refs(blockers)) = err.field("blockers") else {
            panic!("no blockers");
        };
        let id = name.strip_prefix("id:");
        assert_eq!(blockers[0].id.as_deref(), id, "{todo}");
    }
}

#[test]
fn a_change_to_an_archived_task_is_refused() {
    let dir = folder("A\n", Some("x 2026-09-28 B\n"));
    let err = apply(&dir.env(), Op::Stop, "done:1").expect_err("archived");
    let (code, _, hint) = parts(&err);
    assert_eq!(code, Code::WrongState);
    assert_eq!(hint, "use lsty reopen done:1 first");
}

#[test]
fn done_line_with_invalid_utf8_is_echoed_raw() {
    let dir = folder(b"caf\xe9\n", None);
    let out = apply(&dir.env(), Op::Do, "1").expect("do");
    assert_eq!(out.messages(), vec![b"1 done: caf\xe9".to_vec()]);
}

#[test]
fn do_completes_an_open_done_file_line_in_place() {
    let dir = folder("A\n", Some("B\n"));
    let out = apply(&dir.env(), Op::Do, "done:1").expect("do");
    assert_eq!(out.messages(), said(&["done:1 done: B"]));
    assert_eq!(dir.done(), "x 2026-09-29 B\n");
    assert_eq!(dir.todo(), "A\n");
}

#[test]
fn an_agent_completes_its_own_open_done_file_line() {
    let line = "B started:2026-09-29T0800Z owner:agent1\n";
    let dir = folder("A\n", Some(line));
    let mut env = dir.env();
    env.actor = Actor::named("agent2").expect("actor");
    let err = apply(&env, Op::Do, "done:1").expect_err("another's claim");
    assert_eq!(err.code(), Code::Claimed);
    env.actor = Actor::named("agent1").expect("actor");
    apply(&env, Op::Do, "done:1").expect("own claim");
    assert!(dir.done().starts_with("x 2026-09-29 B "), "{}", dir.done());
}

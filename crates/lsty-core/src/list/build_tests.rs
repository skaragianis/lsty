use std::{fs, time::Duration};

use allocation_counter::measure;
use jiff::Timestamp;

use super::{
    Alone, Claim, ENTERED, REACHED, Snapshot, State, Task, TaskId, Walk,
    cycle, load,
    test_util::{clock, found, params, snapshot},
};
use crate::{
    errs::{Code, Nr, Ref, Source},
    fsio::test_util::dir,
    lock::{Cancel, Mode, tests::held_lock},
};

fn nr(n: u32) -> Nr {
    Nr::new(n).expect("nr")
}

fn nrs(snap: &Snapshot, ids: &[TaskId]) -> Vec<u32> {
    ids.iter()
        .map(|&id| snap.task(id).expect("task").nr.get())
        .collect()
}

struct TasksRow {
    name: &'static str,
    todo: &'static [&'static str],
    nrs: &'static [u32],
    states: &'static [State],
}

const TASKS: &[TasksRow] = &[
    TasksRow {
        name: "numbers and states",
        todo: &[
            "Buy",
            "",
            "x 2026-09-28 Fix",
            "Add started:2026-09-29T0800Z",
        ],
        nrs: &[1, 3, 4],
        states: &[State::Todo, State::Done, State::Doing],
    },
    TasksRow {
        name: "bad started is still doing",
        todo: &["Add started:yes"],
        nrs: &[1],
        states: &[State::Doing],
    },
];

#[test]
fn numbers_and_states() {
    for row in TASKS {
        let snap = snapshot(row.todo, &[]);
        let got: Vec<u32> =
            snap.tasks().iter().map(|i| i.nr().get()).collect();
        assert_eq!(got, row.nrs, "{}", row.name);
        let states: Vec<State> =
            snap.tasks().iter().map(Task::state).collect();
        assert_eq!(states, row.states, "{}", row.name);
    }
}

#[test]
fn order_and_at() {
    let snap = snapshot(&["A", "B"], &["x 2026-09-28 C", "x D"]);
    let got: Vec<(Source, u32)> = snap
        .tasks()
        .iter()
        .map(|i| (i.source, i.nr().get()))
        .collect();
    let want = [
        (Source::Todo, 1),
        (Source::Todo, 2),
        (Source::Done, 1),
        (Source::Done, 2),
    ];
    assert_eq!(got, want);
    assert_eq!(snap.at(Source::Done, nr(2)), snap.tasks().get(3));
    assert_eq!(snap.at(Source::Todo, nr(3)), None);
    let task = snap.tasks().get(2).expect("task");
    assert_eq!(snap.line(task).raw(), b"x 2026-09-28 C");
}

#[test]
fn at_skips_blank_lines() {
    let snap = snapshot(&["A", "", "B"], &[]);
    assert!(snap.at(Source::Todo, nr(2)).is_none());
    assert_eq!(snap.at(Source::Todo, nr(3)), snap.tasks().get(1));
    // A blank line before shifts each task after it from its line's place.
    let snap = snapshot(&["", "A", "", "B", "C"], &[]);
    let tasks = snap.tasks();
    let want = [None, tasks.first(), None, tasks.get(1), tasks.get(2), None];
    for (n, want) in (1..).zip(want) {
        assert_eq!(snap.at(Source::Todo, nr(n)), want, "{n}");
    }
}

struct BlockRow {
    name: &'static str,
    todo: &'static [&'static str],
    done: &'static [&'static str],
    blocked: &'static [bool],
    blockers: &'static [&'static [u32]],
    dangling: &'static [&'static [&'static str]],
}

const BLOCKING: &[BlockRow] = &[
    BlockRow {
        name: "open prerequisite",
        todo: &["A id:a", "B dep:a"],
        done: &[],
        blocked: &[false, true],
        blockers: &[&[], &[1]],
        dangling: &[],
    },
    BlockRow {
        name: "done prerequisite",
        todo: &["x 2026-09-28 A id:a", "B dep:a"],
        done: &[],
        blocked: &[false, false],
        blockers: &[],
        dangling: &[],
    },
    BlockRow {
        name: "prerequisite done in the done file",
        todo: &["B dep:a"],
        done: &["x 2026-09-28 A id:a"],
        blocked: &[false],
        blockers: &[],
        dangling: &[&[]],
    },
    BlockRow {
        name: "prerequisite in the done file without its mark",
        todo: &["B dep:a"],
        done: &["A id:a"],
        blocked: &[false],
        blockers: &[],
        dangling: &[&[]],
    },
    BlockRow {
        name: "dangling",
        todo: &["B dep:zz"],
        done: &[],
        blocked: &[false],
        blockers: &[],
        dangling: &[&["zz"]],
    },
    BlockRow {
        name: "ids are case sensitive",
        todo: &["B dep:PARSER", "A id:parser", "C dep:parser"],
        done: &[],
        blocked: &[false, false, true],
        blockers: &[&[], &[], &[2]],
        dangling: &[&["PARSER"], &[], &[]],
    },
    BlockRow {
        name: "mixed deps",
        todo: &["A id:a", "x 2026-09-28 C id:c", "B dep:c dep:a dep:zz"],
        done: &[],
        blocked: &[false, false, true],
        blockers: &[&[], &[], &[1]],
        dangling: &[&[], &[], &["zz"]],
    },
    BlockRow {
        name: "done tasks are never blocked",
        todo: &["x 2026-09-28 B dep:a", "A id:a"],
        done: &[],
        blocked: &[false, false],
        blockers: &[],
        dangling: &[],
    },
    BlockRow {
        name: "first line with the id decides",
        todo: &["x 2026-09-28 A id:k", "B id:k", "C dep:k"],
        done: &[],
        blocked: &[false, false, false],
        blockers: &[],
        dangling: &[],
    },
    BlockRow {
        name: "blockers keep dep order and are listed once",
        todo: &["A id:a", "B id:b", "C dep:b dep:a dep:b"],
        done: &[],
        blocked: &[false, false, true],
        blockers: &[&[], &[], &[2, 1]],
        dangling: &[],
    },
    BlockRow {
        name: "many blockers are listed once",
        todo: &[
            "A id:a",
            "B id:b",
            "C id:c",
            "D id:d",
            "E id:e",
            "F id:f",
            "G id:g",
            "H id:h",
            "I id:i",
            "J dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:a",
            "K dep:b dep:a dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:b",
        ],
        done: &[],
        blocked: &[
            false, false, false, false, false, false, false, false, false,
            true, true,
        ],
        blockers: &[
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[1, 2, 3, 4, 5, 6, 7, 8, 9],
            &[2, 1, 3, 4, 5, 6, 7, 8, 9],
        ],
        dangling: &[],
    },
];

#[test]
fn every_line_of_the_done_file_is_done() {
    let done = ["A started:2026-09-28T0900Z", "x 2026-09-28 B"];
    let snap = snapshot(&["C"], &done);
    let states: Vec<State> = snap.tasks().iter().map(Task::state).collect();
    assert_eq!(states, [State::Todo, State::Done, State::Done]);
}

#[test]
fn blocking() {
    for row in BLOCKING {
        let snap = snapshot(row.todo, row.done);
        assert!(snap.tasks().len() >= row.blocked.len(), "{}", row.name);
        for (i, task) in
            snap.tasks().iter().take(row.blocked.len()).enumerate()
        {
            let at = format!("{} task {}", row.name, i + 1);
            assert_eq!(Some(&task.blocked()), row.blocked.get(i), "{at}");
            let want = row.blockers.get(i).copied().unwrap_or_default();
            assert_eq!(nrs(&snap, snap.blockers(task)), want, "{at}");
            let want = row.dangling.get(i).copied().unwrap_or_default();
            let want: Vec<&[u8]> = want.iter().map(|d| d.as_bytes()).collect();
            assert_eq!(snap.dangling(task).collect::<Vec<_>>(), want, "{at}");
        }
    }
}

struct CycleRow {
    name: &'static str,
    todo: &'static [&'static str],
    blocked: &'static [bool],
    cycle: &'static [bool],
    first_path: Option<&'static [u32]>,
}

const CYCLES: &[CycleRow] = &[
    CycleRow {
        name: "two tasks",
        todo: &["A id:a dep:b", "B id:b dep:a"],
        blocked: &[true, true],
        cycle: &[true, true],
        first_path: Some(&[1, 2]),
    },
    CycleRow {
        name: "self dependency",
        todo: &["A id:a dep:a"],
        blocked: &[true],
        cycle: &[true],
        first_path: Some(&[1]),
    },
    CycleRow {
        name: "waiting on a cycle",
        todo: &["A id:a dep:b", "B id:b dep:a", "C dep:a"],
        blocked: &[true, true, true],
        cycle: &[true, true, false],
        first_path: Some(&[1, 2]),
    },
    CycleRow {
        name: "done task breaks the cycle",
        todo: &["A id:a dep:b", "x 2026-09-28 B id:b dep:a"],
        blocked: &[false, false],
        cycle: &[false, false],
        first_path: None,
    },
    CycleRow {
        name: "three tasks",
        todo: &["A id:a dep:b", "B id:b dep:c", "C id:c dep:a"],
        blocked: &[true, true, true],
        cycle: &[true, true, true],
        first_path: Some(&[1, 2, 3]),
    },
    CycleRow {
        name: "two cycles joined by a bridge",
        todo: &[
            "A id:a dep:b",
            "B id:b dep:a dep:c",
            "C id:c dep:d",
            "D id:d dep:c",
        ],
        blocked: &[true, true, true, true],
        cycle: &[true, true, true, true],
        first_path: Some(&[1, 2]),
    },
    CycleRow {
        name: "a chain is no cycle",
        todo: &["A id:a dep:b", "B id:b dep:c", "C id:c"],
        blocked: &[true, true, false],
        cycle: &[false, false, false],
        first_path: None,
    },
];

#[test]
fn cycles() {
    for row in CYCLES {
        let snap = snapshot(row.todo, &[]);
        let blocked: Vec<bool> =
            snap.tasks().iter().map(Task::blocked).collect();
        let cycle: Vec<bool> = snap.tasks().iter().map(Task::cycle).collect();
        assert_eq!(blocked, row.blocked, "{}", row.name);
        assert_eq!(cycle, row.cycle, "{}", row.name);
        let path = snap.cycle_path(snap.id_for(0));
        let got = path.map(|p| nrs(&snap, &p));
        assert_eq!(got.as_deref(), row.first_path, "{}", row.name);
        for task in snap.tasks() {
            let has = snap.cycle_path(task.task_id()).is_some();
            assert_eq!(has, task.cycle, "{} {}", row.name, task.nr);
        }
    }
    // Lines that wait for nothing get no answer each: the search asks only
    // for its nodes.
    let plain = snapshot(&["A", "B"], &[]);
    let asked = measure(|| {
        assert_eq!(cycle::members(&plain).len(), 0);
    });
    assert_eq!(asked.count_total, 1);
}

/// Who waits for a task, and which of its blockers lead back to it, are what
/// the paths say, in each list of three open lines too.
#[test]
fn waiting_on_agrees_with_the_blocker_paths() {
    let rows = CYCLES.iter().map(|row| snapshot(row.todo, &[]));
    let open = (0..1 << 12).filter(|n| n & 0x888 == 0).map(three);
    for snap in rows.chain(open) {
        let leads = |from: TaskId, to| {
            let mut walk = Walk::new([from].into_iter(), Snapshot::blockers);
            walk.loop_to(&snap, to, |_| true).is_some()
        };
        for to in snap.tasks() {
            let me = to.task_id();
            let mut back = snap.blockers(to).to_vec();
            back.retain(|&b| leads(b, me));
            assert_eq!(snap.blockers_back(me).collect::<Vec<_>>(), back);
            let waiting = snap.waiting_on(to.task_id());
            for from in snap.tasks() {
                let (a, b) = (from.task_id(), to.task_id());
                let got = waiting.get(a.index()) == Some(&true);
                assert!(a == b || got == leads(a, b), "{a:?} to {b:?}");
            }
        }
    }
}

/// The `n`th list of three lines, each done or open and waiting for any of
/// the three: four bits a line, the highest for its mark.
fn three(n: usize) -> Snapshot {
    let lines = [0, 4, 8].map(|at| {
        let of = [" dep:0", " dep:1", " dep:2"].into_iter().enumerate();
        let of = of.filter(|(to, _)| n >> (at + to) & 1 == 1);
        let deps: String = of.map(|(_, dep)| dep).collect();
        let mark = ["", "x 2026-09-28 "][n >> (at + 3) & 1];
        format!("{mark}T id:{}{deps}", at / 4)
    });
    snapshot(&lines.each_ref().map(String::as_str), &[])
}

/// What is said of the done tasks of a list is what the list is once they
/// are open: of the first asked about exactly, of each after it, whose walk
/// leaves out what is seen, or of all together, never that one on a loop is
/// on none.
#[test]
fn a_reopen_closes_the_loops_it_is_said_to() {
    let lists: Vec<Snapshot> = (0..1 << 12).map(three).collect();
    for (n, snap) in lists.iter().enumerate() {
        let done = |i: usize| n >> (4 * i + 3) & 1 == 1;
        let closed = snap.tasks().iter().enumerate().filter(|&(i, _)| done(i));
        let mut shared = snap.opening();
        for (nth, (i, task)) in closed.clone().enumerate() {
            let looped = lists[n & !(8 << (4 * i))].tasks()[i].cycle();
            match shared.alone(task) {
                Alone::Free => assert!(!looped, "{n}: {i} is on a loop"),
                Alone::Loop(back) => {
                    assert!(looped, "{n}: {i} is on no loop");
                    let last = snap.task(back.last).expect("last");
                    assert!(snap.waits(task).contains(&back.first), "{n}");
                    assert!(snap.waits(last).contains(&task.task_id()), "{n}");
                }
                Alone::Unproven => assert!(nth > 0, "{n}: {i} is asked first"),
            }
        }
        let all = lists[n & !0x888].tasks();
        let free = !closed.clone().any(|(i, _)| all[i].cycle());
        let said = snap.opening().together(closed.map(|(_, task)| task));
        assert!(free || !said, "{n}: together on a loop");
    }
}

#[test]
fn cycle_path_from_the_middle() {
    let snap =
        snapshot(&["A id:a dep:b", "B id:b dep:c", "C id:c dep:a"], &[]);
    let path = snap.cycle_path(snap.id_for(1)).expect("cycle");
    assert_eq!(nrs(&snap, &path), [2, 3, 1]);
}

/// Each link asked about gives the loop a plain walk gives. From the
/// second ask on, a walk stays in its class: of the ring `a b c`, which
/// waits for a ring `d e` and two leaves, it reaches none of them, and a
/// link to another class closes no loop without a walk.
#[test]
fn a_loop_through_a_link_is_found_within_its_class() {
    let todo = [
        "A id:a dep:b dep:d dep:l",
        "B id:b dep:c",
        "C id:c dep:a dep:m",
        "D id:d dep:e",
        "E id:e dep:d",
        "L id:l",
        "M id:m",
        "P id:p dep:q",
        "x 2026-09-28 Q id:q dep:p",
    ];
    let snap = snapshot(&todo, &[]);
    let (a, c, d) = (snap.id_for(0), snap.id_for(2), snap.id_for(3));
    let loops = snap.loops(Snapshot::waits);
    ENTERED.set(0);
    let first = loops.through(a, [snap.id_for(1)].into_iter());
    assert_eq!(nrs(&snap, &first.expect("ring")), [1, 2, 3, 1]);
    // the first ask is a plain walk, and a leaf needs no search
    let leaf = loops.through(a, [snap.id_for(5)].into_iter());
    assert_eq!((leaf, ENTERED.get()), (None, 0));
    REACHED.set(0);
    let ring = loops.through(c, [a].into_iter());
    assert_eq!(nrs(&snap, &ring.expect("ring")), [3, 1, 2, 3]);
    assert_eq!(REACHED.get(), 3, "the ring");
    // from `a`: the ring, the second ring and both leaves
    assert_eq!(ENTERED.get(), 7, "what a reaches");
    REACHED.set(0);
    assert_eq!(loops.through(a, [d].into_iter()), None);
    assert_eq!(REACHED.get(), 0, "another class");
    assert_eq!(ENTERED.get(), 7, "searched already");
    // a loop over a done task is in a class of waits, not of blockers
    let (open_one, done_one) = (snap.id_for(7), snap.id_for(8));
    let done = loops.through(open_one, [done_one].into_iter());
    assert_eq!(nrs(&snap, &done.expect("loop over a done task")), [8, 9, 8]);
}

#[test]
fn long_chain_and_ring_are_linear() {
    let n = 5000;
    let mut lines: Vec<String> = (0..n)
        .map(|i| format!("T{i} id:i{i} dep:i{}", (i + 1) % n))
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let snap = snapshot(&refs, &[]);
    assert!(snap.tasks().iter().all(|i| i.cycle() && i.blocked()));
    let path = snap.cycle_path(snap.id_for(0)).expect("ring");
    assert_eq!(path.len(), n);
    lines.pop();
    lines.push(String::from("end id:i4999"));
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let snap = snapshot(&refs, &[]);
    assert!(snap.tasks().iter().all(|i| !i.cycle()));
}

struct FlagRow {
    name: &'static str,
    todo: &'static [&'static str],
    later: &'static [bool],
    overdue: &'static [bool],
    stale: &'static [bool],
    claim: &'static [Claim],
}

const FLAGS: &[FlagRow] = &[
    FlagRow {
        name: "threshold",
        todo: &["Pay t:2026-09-30", "Pay t:2026-09-29", "Pay t:soon"],
        later: &[true, false, false],
        overdue: &[],
        stale: &[],
        claim: &[],
    },
    FlagRow {
        name: "done and later",
        todo: &["x 2026-09-28 Pay t:2026-10-30"],
        later: &[true],
        overdue: &[],
        stale: &[],
        claim: &[],
    },
    FlagRow {
        name: "overdue",
        todo: &[
            "Pay due:2026-09-28",
            "Pay due:2026-09-29",
            "x 2026-09-29 Pay due:2026-09-01",
        ],
        later: &[],
        overdue: &[true, false, false],
        stale: &[],
        claim: &[],
    },
    FlagRow {
        name: "stale",
        todo: &["A started:2026-09-29T0459Z owner:agent1"],
        later: &[],
        overdue: &[],
        stale: &[true],
        claim: &[],
    },
    FlagRow {
        name: "exactly the limit",
        todo: &["A started:2026-09-29T0500Z owner:agent1"],
        later: &[],
        overdue: &[],
        stale: &[false],
        claim: &[],
    },
    FlagRow {
        name: "human claim",
        todo: &["A started:2026-09-28T0500Z"],
        later: &[],
        overdue: &[],
        stale: &[false],
        claim: &[Claim::Human],
    },
    FlagRow {
        name: "done keeps its claim",
        todo: &["x 2026-09-29 A started:2026-09-28T0500Z owner:agent1"],
        later: &[],
        overdue: &[],
        stale: &[false],
        claim: &[Claim::Agent],
    },
    FlagRow {
        name: "bad started is never stale",
        todo: &["A started:yes owner:agent1", "B"],
        later: &[],
        overdue: &[],
        stale: &[false, false],
        claim: &[Claim::Agent, Claim::None],
    },
];

fn check<T: PartialEq + std::fmt::Debug>(
    name: &str,
    want: &[T],
    get: impl Fn(usize) -> Option<T>,
) {
    for (i, want) in want.iter().enumerate() {
        assert_eq!(get(i).as_ref(), Some(want), "{name} task {}", i + 1);
    }
}

#[test]
fn later_overdue_stale_claim() {
    for row in FLAGS {
        let snap = snapshot(row.todo, &[]);
        let task = |i: usize| snap.tasks().get(i);
        check(row.name, row.later, |i| task(i).map(Task::later));
        check(row.name, row.overdue, |i| task(i).map(|i| i.overdue));
        check(row.name, row.stale, |i| task(i).map(Task::stale));
        check(row.name, row.claim, |i| task(i).map(Task::claim));
    }
}

/// `agents_in` holds the tasks from the first open one an agent claims
/// to the last, and none for a done line or a human claim.
#[test]
fn agents_in_spans_the_open_claims_of_agents() {
    let held = "started:2026-09-29T0800Z owner:agent2";
    let todo = [
        format!("A {held}"),
        "B".to_owned(),
        format!("C {held}"),
        format!("x 2026-09-29 D {held}"),
        "E started:2026-09-29T0800Z".to_owned(),
    ];
    let done = [format!("x 2026-09-01 F {held}")];
    // the todo lines and the done lines kept, and the lengths wanted
    let table = [
        (0..5, 0..1, 3),
        (1..2, 0..1, 0),
        (3..5, 0..1, 0),
        (0..1, 0..0, 1),
    ];
    for (todo_at, done_at, want) in table {
        let todo: Vec<&str> =
            todo[todo_at].iter().map(String::as_str).collect();
        let done: Vec<&str> =
            done[done_at].iter().map(String::as_str).collect();
        let snap = snapshot(&todo, &done);
        let got = snap.agents_in().len();
        assert_eq!(got, want, "{todo:?} {done:?}");
    }
}

struct ElapsedRow {
    name: &'static str,
    line: &'static str,
    want: Option<u64>,
}

const ELAPSED: &[ElapsedRow] = &[
    ElapsedRow {
        name: "half an hour",
        line: "A started:2026-09-29T0830Z owner:agent1",
        want: Some(30 * 60),
    },
    ElapsedRow {
        name: "future start",
        line: "A started:2026-09-29T1000Z",
        want: Some(0),
    },
    ElapsedRow {
        name: "not underway",
        line: "A",
        want: None,
    },
    ElapsedRow {
        name: "bad started",
        line: "A started:yes",
        want: None,
    },
    ElapsedRow {
        name: "done without an end",
        line: "x 2026-09-29 A started:2026-09-29T0830Z",
        want: None,
    },
    ElapsedRow {
        name: "done, started and ended",
        line: "x 2026-09-29 A started:2026-09-29T0730Z ended:2026-09-29T0815Z",
        want: Some(45 * 60),
    },
    ElapsedRow {
        name: "done, ended before it started",
        line: "x 2026-09-29 A started:2026-09-29T0830Z ended:2026-09-29T0815Z",
        want: Some(0),
    },
    ElapsedRow {
        name: "done, ended but never started",
        line: "x 2026-09-29 A ended:2026-09-29T0815Z",
        want: None,
    },
    ElapsedRow {
        name: "done, bad end",
        line: "x 2026-09-29 A started:2026-09-29T0830Z ended:soon",
        want: None,
    },
    ElapsedRow {
        name: "open with an end counts to now",
        line: "A started:2026-09-29T0830Z ended:2026-09-29T0835Z",
        want: Some(30 * 60),
    },
];

#[test]
fn elapsed() {
    let now: Timestamp = clock().now();
    for row in ELAPSED {
        let snap = snapshot(&[row.line], &[]);
        let got = snap.tasks().first().and_then(|i| i.elapsed(now));
        let want = row.want.map(Duration::from_secs);
        assert_eq!(got, want, "{}", row.name);
    }
}

#[test]
fn tags_and_line_of_an_task() {
    let snap = snapshot(&["A id:a dep:b due:2026-10-01"], &[]);
    let task = snap.tasks().first().expect("task");
    let tags = snap.tags(task);
    assert_eq!(tags.due, Some("2026-10-01"));
    assert_eq!(snap.id_text(task), Some(b"a".as_slice()));
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "task of another snapshot")]
fn a_task_of_another_snapshot_is_caught() {
    let one = snapshot(&["A"], &[]);
    let other = snapshot(&["B"], &[]);
    let task = other.tasks().first().expect("task");
    assert_eq!(one.line(task).raw(), b"A");
}

#[test]
fn files_and_refs_by_source() {
    let snap = snapshot(&["A id:a", "B"], &["x C id:c"]);
    let found = snap.found();
    assert_eq!(found.path(Source::Todo), found.todo);
    assert_eq!(found.path(Source::Done), found.done);
    assert_eq!(snap.file(Source::Todo).lines.len(), 2);
    assert_eq!(snap.file(Source::Done).lines.len(), 1);
    let tasks = snap.tasks();
    let got: Vec<_> = tasks.iter().map(|i| snap.ref_of(i)).collect();
    let r = |nr, source, id: Option<&str>| Ref {
        nr,
        source,
        id: id.map(Into::into),
    };
    assert_eq!(
        got,
        [
            r(nr(1), Source::Todo, Some("a")),
            r(nr(2), Source::Todo, None),
            r(nr(1), Source::Done, Some("c")),
        ]
    );
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "task of another snapshot")]
fn a_task_without_an_id_of_another_snapshot_is_caught() {
    let one = snapshot(&["A"], &[]);
    let other = snapshot(&["B"], &[]);
    let task = other.tasks().first().expect("task");
    assert_eq!(one.ref_of(task).id, None);
}

#[test]
fn a_task_is_named_by_its_line() {
    let snap = snapshot(&["a", "b"], &["x done"]);
    let handles: Vec<String> = snap.tasks().iter().map(Task::handle).collect();
    assert_eq!(handles, ["1", "2", "done:1"]);
}

#[test]
fn state_words() {
    assert_eq!(State::Todo.as_str(), "todo");
    assert_eq!(State::Doing.as_str(), "doing");
    assert_eq!(State::Done.as_str(), "done");
}

#[test]
fn claim_and_threshold_words() {
    let snap = snapshot(
        &[
            "A started:2026-09-29T0800Z",
            "B started:2026-09-29T0800Z owner:ag",
            "x 2026-09-28 C started:2026-09-29T0800Z",
            "x 2026-09-28 D owner:ag",
            "E",
            "F t:2026-09-30",
            "G t:2026-09-29",
        ],
        &[],
    );
    let words: Vec<_> = snap
        .tasks()
        .iter()
        .map(|task| {
            let owner = snap.tags(task).owner;
            task.claim_text(owner)
                .map(|t| String::from_utf8_lossy(&t).into_owned())
        })
        .collect();
    let want = [
        Some("claimed (by you)"),
        Some("claimed by ag"),
        Some("finished (by you)"),
        Some("finished by ag"),
        None,
        None,
        None,
    ];
    assert_eq!(words, want.map(|w| w.map(str::to_owned)));
    let tasks = snap.tasks();
    assert_eq!(tasks[5].threshold_text("2026-09-30"), "2026-09-30 (later)");
    assert_eq!(tasks[6].threshold_text("2026-09-29"), "2026-09-29");
}

/// Line 1 and `n` done lines that wait for it. It waits for them all
/// (`hub`), for the first alone (`far`), for none (`beside`), or for two done
/// lines that share them (`split`); in `far` and `beside` each of the `n`
/// waits for the next one too, round to the first.
fn ringed(shape: &str, n: usize) -> Snapshot {
    let dep = |i: usize| format!(" dep:t{i}");
    let deps = |odd: &[usize]| -> String {
        (0..n).filter(|i| odd.contains(&(i % 2))).map(dep).collect()
    };
    let round = matches!(shape, "far" | "beside");
    let mut lines = match shape {
        "hub" => vec![format!("A id:a{}", deps(&[0, 1]))],
        "far" => vec!["A id:a dep:t0".to_owned()],
        "beside" => vec!["A id:a".to_owned()],
        _ => vec![
            "A id:a dep:g dep:h".to_owned(),
            format!("x 2026-09-28 G id:g{}", deps(&[0])),
            format!("x 2026-09-28 H id:h{}", deps(&[1])),
        ],
    };
    lines.extend((0..n).map(|i| {
        let next = round.then(|| format!(" dep:t{}", (i + 1) % n));
        format!("x 2026-09-28 T id:t{i} dep:a{}", next.unwrap_or_default())
    }));
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    snapshot(&lines, &[])
}

/// The numbers below `n` in each order.
fn orders(n: usize) -> Vec<Vec<usize>> {
    let Some(last) = n.checked_sub(1) else {
        return vec![Vec::new()];
    };
    let put = |order: Vec<usize>| {
        (0..n).map(move |at| {
            let mut order = order.clone();
            order.insert(at, last);
            order
        })
    };
    orders(last).into_iter().flat_map(put).collect()
}

/// The numbers below `n` from each of them on, round, and each of those
/// backwards.
fn turns(n: usize) -> Vec<Vec<usize>> {
    let turn = |by| (0..n).map(move |i| (i + by) % n);
    let both = |by| [turn(by).collect(), turn(by).rev().collect()];
    (0..n).flat_map(both).collect()
}

/// What is said of each task, asked one after another and all again, is what
/// a walk from it says: in each list of three lines, in rings, and where a
/// line stands between two loops, however few tasks the walks may reach
/// before the classes are searched.
#[test]
fn a_task_is_said_to_be_on_a_loop_as_a_walk_from_it_says() {
    let rings = ["hub", "far", "beside", "split"]
        .into_iter()
        .flat_map(|shape| [2, 3, 5, 9].map(|n| ringed(shape, n)));
    let turned = (0..1 << 12).map(three).chain(rings).map(|snap| {
        let turns = turns(snap.tasks().len());
        (snap, turns)
    });
    // a walk from P goes over the other loop too: a class started there and
    // one started here are not one
    let apart = snapshot(
        &[
            "x 2026-09-28 P id:p dep:q dep:r dep:v dep:x",
            "x 2026-09-28 Q id:q dep:p",
            "x 2026-09-28 R id:r dep:p",
            "x 2026-09-28 V id:v dep:p",
            "x 2026-09-28 M id:m dep:m",
            "x 2026-09-28 X id:x dep:m",
        ],
        &[],
    );
    let mut said = [false; 2];
    let (mut reached, mut entered) = (0, 0);
    let lists = turned.chain([(apart, orders(6))]);
    for (nth, (snap, orders)) in lists.enumerate() {
        let walk = |t: &Task| t.cycle() || snap.leads_to(t, t.task_id());
        let walks: Vec<bool> = snap.tasks().iter().map(walk).collect();
        REACHED.set(0);
        ENTERED.set(0);
        let dears = [0, 1, 4, 12, usize::MAX];
        let each = orders.iter().flat_map(|o| dears.map(|dear| (o, dear)));
        for (order, dear) in each {
            let on = cycle::OnLoop::within(&snap, dear);
            for &i in order.iter().chain(order) {
                let has = on.has(&snap.tasks()[i]);
                assert_eq!(has, walks[i], "{nth}: {i} of {order:?}, {dear}");
                said[usize::from(has)] = true;
            }
        }
        reached += REACHED.get();
        entered += ENTERED.get();
    }
    assert_eq!(said, [true; 2], "both are said");
    // what a walk found and the next forgot moves no answer, only these
    assert_eq!((reached, entered), (260_003, 59_318), "walked, searched");
}

/// The line, then the text of its started and ended stamps.
type Stamps = (
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);

const STAMPS: &[Stamps] = &[
    (
        "done, started and ended: the time it took beside the end",
        "x 2026-09-29 A started:2026-09-29T0730Z ended:2026-09-29T0815Z",
        Some("2026-09-29 07:30"),
        Some("2026-09-29 08:15 (45m)"),
    ),
    (
        "done without an end: no time it took",
        "x 2026-09-29 A started:2026-09-29T0730Z",
        Some("2026-09-29 07:30"),
        None,
    ),
    (
        "done, ended but never started",
        "x 2026-09-29 A ended:2026-09-29T0815Z",
        None,
        Some("2026-09-29 08:15"),
    ),
    (
        "underway: the time it has taken beside the start",
        "A started:2026-09-29T0830Z owner:agent1",
        Some("2026-09-29 08:30 (30m)"),
        None,
    ),
    (
        "stale: the mark stays beside the start",
        "A started:2026-09-29T0400Z owner:agent1",
        Some("2026-09-29 04:00 (5h, stale)"),
        None,
    ),
    (
        "underway with an end: the end stays bare",
        "A started:2026-09-29T0830Z ended:2026-09-29T0835Z",
        Some("2026-09-29 08:30 (30m)"),
        Some("2026-09-29 08:35"),
    ),
    (
        "not started, with an end",
        "A ended:2026-09-29T0835Z",
        None,
        Some("2026-09-29 08:35"),
    ),
];

#[test]
fn the_time_a_done_task_took_is_beside_its_end() {
    let clock = clock();
    for (name, line, started, ended) in STAMPS {
        let snap = snapshot(&[line], &[]);
        let task = snap.tasks().first().expect("task");
        assert_eq!(
            task.started_text(&clock, true).as_deref(),
            *started,
            "{name}"
        );
        assert_eq!(task.ended_text(&clock).as_deref(), *ended, "{name}");
    }
}

/// The todo and the done file as a list was read from them, and as they are
/// now.
type Again = ([&'static [u8]; 2], [&'static [u8]; 2]);

const ODD: &[u8] = b"\xef\xbb\xbfA id:a\r\n\n\xff B\nTwin\nTwin";
const C_DONE: &[u8] = b"x 2026-09-28 C\n";

/// Files that read as before, to the byte.
const AS_BEFORE: &[[&[u8]; 2]] =
    &[[ODD, C_DONE], [C_DONE, ODD], [b"", b""], [b"\n", b"A"]];

/// Files with one byte or more that is new.
const NEW: &[Again] = &[
    ([b"A\nB", b""], [b"A\nB\n", b""]),
    ([b"A\nB\n", b""], [b"A\nB", b""]),
    ([b"A\n", C_DONE], [b"A\n", b"x 2026-09-28 C"]),
    ([b"A\n", C_DONE], [b"A\n", b""]),
    ([b"A\nB\n", b""], [b"A\r\nB\n", b""]),
    ([b"A\nB\n", b""], [b"A\n\nB\n", b""]),
    ([b"A\n\nB\n", b""], [b"A\nB\n", b""]),
    ([b"A\nB\n\n", b""], [b"A\nB\n", b""]),
    ([b"\xef\xbb\xbfA\n", b""], [b"A\n", b""]),
    ([b"A\n", b""], [b"\xef\xbb\xbfA\n", b""]),
    ([b"A \xff\n", b""], [b"A \xfe\n", b""]),
    ([b"Twin\nTwin\n", b""], [b"Twin\nTwin\nTwin\n", b""]),
    ([b"Twin\nTwin\n", b""], [b"Twin\n", b""]),
    ([b"A\n", C_DONE], [C_DONE, b"A\n"]),
];

// Files read again are a new list only when a byte of them is, and that is
// the list a first reading makes.
#[test]
fn files_read_again_are_new_by_their_bytes() {
    let same = AS_BEFORE.iter().map(|&files| (files, files));
    let (_tmp, dir) = dir();
    let (found, soon) = (found(dir), Duration::from_millis(50));
    let put = |[todo, done]: [&[u8]; 2]| {
        fs::write(&found.todo, todo).expect("todo");
        fs::write(&found.done, done).expect("done");
    };
    let read = || load(&found, soon, &Cancel::new(), &params());
    for (was, now) in same.chain(NEW.iter().copied()) {
        put(was);
        let shown = read().expect("shown");
        put(now);
        let again = shown.read_again(soon, &Cancel::new(), &params());
        let again = again.expect("read").map(Snapshot::into_files);
        let new = (was != now).then(|| read().expect("new").into_files());
        assert_eq!(again, new, "{was:?} {now:?}");
    }
    let shown = read().expect("shown");
    let busy = held_lock(&found.done, Mode::Exclusive);
    let again = || shown.read_again(soon, &Cancel::new(), &params());
    assert_eq!(again().expect_err("busy").code(), Code::LockTimeout);
    drop(busy);
    fs::remove_file(&found.done).expect("remove");
    fs::create_dir(&found.done).expect("folder");
    assert_eq!(again().expect_err("a folder").code(), Code::Io);
}

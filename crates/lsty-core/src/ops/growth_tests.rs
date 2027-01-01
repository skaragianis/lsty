//! What a write or a read costs, held as the lines grow.

use std::cell::Cell;

use super::{
    Actor, AddParams, ClaimOpts, DoOpts, Outcome, Placement, Target, Toggle,
    add, append, archive_named,
    claim::ByRow,
    del, dep,
    env::Env,
    expect::{COMPARED, is_part},
    finish, id, id_hint,
    ids::seeded,
    moves::{HASHED, UNFILED},
    moves_tests::held::{lit, refused_on_done},
    parse_refs, reopen, reorder, restore,
    staged::LineRef,
    start,
    test_util::{Counted, Dir, counted, folder, grows_linearly, snapshot},
    tx::Tx,
    undep,
    undo_apply_tests::{outside, target, undo_it},
    untag,
};
use crate::{
    errs::{Given, Msg, Of, Result, Source, Verb},
    todotxt::Line,
};

mod cuts;

/// What is counted when `n` lines of each kind
/// share one: `P id:p`, `n` tasks waiting for it, `n` todo lines of `id:t`
/// that wait for it too, and `n` done copies of `id:p`; and `n` ids each on
/// a todo line and a done one. The list is read as `ls --json` reads it,
/// with its warnings, then the `t` lines are deleted, another writer adds a
/// line, and they are put back, their ids checked.
fn looked_at(n: usize) -> Counted {
    let todo: Vec<String> = (0..n)
        .map(|i| format!("W{i} dep:p id:w{i}"))
        .chain((0..n).map(|i| format!("T{i} dep:p id:t")))
        .chain((0..n).map(|i| format!("S{i} id:s{i}")))
        .collect();
    let todo = format!("P id:p\n{}\n", todo.join("\n"));
    let done: Vec<String> = (0..n)
        .map(|i| format!("x 2026-09-01 D{i} id:p"))
        .chain((0..n).map(|i| format!("x 2026-09-01 S{i} id:s{i}")))
        .collect();
    let done = done.join("\n") + "\n";
    let dir = folder(&todo, Some(&done));
    counted(|| {
        let snap = snapshot(&dir, todo.as_bytes(), done.as_bytes());
        let tasks = snap.tasks().iter();
        let found =
            tasks.clone().filter(|t| snap.found_id(t).is_some()).count();
        let warned = snap.warnings_for(tasks.clone()).count();
        let blockers = tasks.flat_map(|t| snap.blockers_of(t));
        let named: Vec<_> = blockers.map(|b| snap.ref_of(b).id).collect();
        // P, each W and each todo S are found by their ids; each W and T waits
        // for P; p is in both files and on n done lines, t on n lines, each s
        // in both files.
        assert_eq!((found, warned, named.len()), (2 * n + 1, n + 3, 2 * n));
        assert!(named.iter().all(|id| id.as_deref() == Some("p")));
        let t: Vec<String> =
            (n + 2..2 * n + 2).map(|nr| nr.to_string()).collect();
        let opts = ClaimOpts::default();
        let mut gone =
            del(&dir.env(), &target(&t.join(",")), opts).expect("del");
        outside(&dir, &(dir.todo() + "Z\n"), "");
        undo_it(&dir.env(), &gone.take_undo().expect("record")).expect("undo");
        assert_eq!(dir.todo(), todo + "Z\n");
    })
}

/// A list of the `n` lines `todo` gives and the `n` that `done` does.
fn listed(
    n: usize,
    todo: impl Fn(usize) -> String,
    done: impl Fn(usize) -> String,
) -> Dir {
    let todo: String = (1..=n).map(todo).collect();
    folder(todo, Some(&(1..=n).map(done).collect::<String>()))
}

/// The open tasks `refs` reopened, in a list of the `n` lines `todo` gives
/// and the `n` that `done` does.
fn reopened(
    n: usize,
    todo: fn(usize) -> String,
    done: fn(usize) -> String,
    refs: &str,
) -> Counted {
    let dir = listed(n, todo, done);
    counted(|| {
        let opts = ClaimOpts::default();
        reopen(&dir.env(), &target(refs), opts).expect("reopen");
    })
}

/// What an agent's call for the last `n` of `2 * n` done lines looks at,
/// beside a line that waits for `on`. The first of them use up what the
/// hints of a call may walk. Each needs a new id: as lsty may not write its
/// own, once reopened, or passed over as on a loop once open, `looped`; or
/// passed over as a line that stays has it, `twinned`.
fn hinted_past_the_room(n: usize, on: &str) -> [usize; 3] {
    let looked = |n, looped: bool, twinned: bool| {
        let id = |i| {
            if twinned {
                format!("d{i}")
            } else {
                format!("d/{i}")
            }
        };
        let line = |i| {
            let dep = if looped { id(i) } else { "p".into() };
            format!("x 2026-09-01 D id:{} dep:{dep}\n", id(i))
        };
        let twin = |i| format!("x 2026-09-02 E id:{}\n", id(i));
        let twins = (1..=n).filter(|_| twinned).map(twin);
        let lines = (1..=n).map(line).chain(twins).collect::<String>();
        let rest = format!("P id:p\nK dep:{on}\n");
        // the way off a loop is said of a line of the todo file alone
        let (dir, refs) = if looped {
            (folder(lines + &rest, None), nrs(1..=n))
        } else {
            let refs = nrs(1..=n).replace(',', ",done:");
            (folder(rest, Some(&lines)), format!("done:{refs}"))
        };
        let refs = target(&refs);
        let actor = Actor::named("agent1").expect("actor");
        let env = Env { actor, ..dir.env() };
        let wontdo = DoOpts {
            wontdo: true,
            ..DoOpts::default()
        };
        let call = || {
            if looped || twinned {
                finish(&env, &refs, wontdo)
            } else {
                reopen(&env, &refs, ClaimOpts::default())
            }
        };
        counted(|| {
            call().expect("the call");
        })
        .looked
    };
    [(false, false), (true, false), (false, true)]
        .map(|(l, t)| looked(2 * n, l, t) - looked(n, l, t))
}

/// The first `named` tasks done and archived, in a list of `n` lines, of
/// which the first `open` share an id and their words with as many of `n`
/// records of another day.
fn archived(n: usize, open: usize, named: usize) -> Counted {
    let line = |i| match i {
        _ if i <= open => format!("A{i} id:k\n"),
        _ => "B\n".into(),
    };
    let done = |i| format!("x 2026-09-01 A{i} id:k\n");
    let dir = listed(n, line, done);
    let all = target(&nrs(1..=named));
    let opts = DoOpts {
        archive: Toggle::On,
        ..DoOpts::default()
    };
    counted(|| {
        finish(&dir.env(), &all, opts).expect("do");
    })
}

/// `n` lines archived by one command, in a list of the lines `todo` gives
/// for each and those that `done` does.
fn all_archived(
    n: usize,
    todo: impl Fn(usize) -> String,
    done: impl Fn(usize) -> String,
) -> Counted {
    let dir = listed(n, todo, done);
    counted(|| {
        archive_named(&dir.env(), &target(&nrs(1..=n))).expect("archive");
    })
}

/// The first `n` lines of `done` restored by one command.
fn restored(n: usize, todo: &str, done: &str) -> Counted {
    let dir = folder(todo, Some(done));
    let refs = nrs(1..=n).replace(',', ",done:");
    counted(|| {
        let opts = ClaimOpts::default();
        let refs = target(&format!("done:{refs}"));
        restore(&dir.env(), &refs, opts).expect("restore");
    })
}

/// `n` lines `done` of an id restored by one command, beside `n` lines
/// `open` of it that none of them is a half of.
fn strangers(n: usize, open: &str, done: &str) -> Counted {
    let lines = |line: &str| format!("{line} id:k\n").repeat(n);
    restored(n, &lines(open), &lines(done))
}

/// The start of `n` lines, each with other letters in front.
fn lettered(i: usize) -> String {
    let letter = |i| ('A'..='Z').cycle().nth(i).expect("a letter");
    format!("x 2026-09-28 ({}) ({}) A id:k\n", letter(i), letter(i / 26))
}

/// A chain of `n` tasks, each `dep` on the one before, all deleted and put
/// back by an undo: each link comes back, and each is asked whether it
/// closes a loop.
fn chain_undone(n: usize) -> Counted {
    let todo = chain(n);
    let dir = folder(&todo, None);
    let mut gone = del(&dir.env(), &target(&nrs(1..=n)), ClaimOpts::default())
        .expect("del");
    let rec = gone.take_undo().expect("record");
    counted(|| undo_it(&dir.env(), &rec).expect("undo"))
}

/// `n` tasks `dep` on the last of a chain of `n`.
fn chain_depended_on(n: usize) -> Counted {
    let dir = folder(chain(n) + &plain(n), None);
    let waiting = target(&nrs(n + 1..=2 * n));
    let prereq = target(&n.to_string());
    counted(|| {
        dep(&dir.env(), &waiting, &prereq, None).expect("dep");
    })
}

/// `n` tasks that wait for `X` made to wait for `X` and `Y`, where `Y`
/// waits for the end of a chain of `n`: one walk of the chain for all.
fn held_beside_a_chain(n: usize) -> Counted {
    let head = format!("X id:x\nY id:y dep:c{}\n", n - 1);
    let each = "T dep:x\n".repeat(n);
    let dir = folder(head + &chain(n) + &each, None);
    let (waiting, pres) = (target(&nrs(n + 3..=2 * n + 2)), target("1,2"));
    counted(|| {
        dep(&dir.env(), &waiting, &pres, None).expect("dep");
    })
}

/// `n` tasks that each hold `P1` and a set of eleven more for each two,
/// made to wait for all twelve; `P0` waits for the end of a chain of `n`:
/// a walk for each set would walk the chain for each.
fn spread_beside_a_chain(n: usize) -> Counted {
    let pres = (1..12).map(|j| format!("P{j} id:p{j}\n"));
    let waits = (0..n).map(|i| {
        let bits = [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11].into_iter();
        let held = bits.enumerate().filter(|&(k, _)| (i / 2) >> k & 1 == 1);
        let held: Vec<_> = held.map(|(_, j)| format!(" dep:p{j}")).collect();
        format!("T{i} id:t{i} dep:p1{}\n", held.concat())
    });
    let todo = [format!("P0 id:p0 dep:c{}\n", n - 1)]
        .into_iter()
        .chain(pres)
        .chain([chain(n)])
        .chain(waits);
    let dir = folder(todo.collect::<Vec<_>>().concat(), None);
    let (waiting, pres) = (nrs(n + 13..=2 * n + 12), nrs(1..=12));
    let counts = counted(|| {
        dep(&dir.env(), &target(&waiting), &target(&pres), None).expect("dep");
    });
    // The more tasks, the more links each has, and each is read.
    Counted { words: 0, ..counts }
}

/// `n` tasks that each hold `P0` and the half of `n` more by turns, made
/// to wait for the `n` and it, last, each of the `n` at the end of one
/// chain of `n`: a walk for each prerequisite, or for each run of tasks
/// holding the same, would walk the chain for each.
fn fan_beside_a_chain(n: usize) -> Counted {
    let pres = (1..=n).map(|j| format!("P{j} id:p{j} dep:c{}\n", n - 1));
    let waits = (0..n).map(|i| {
        let half = (1..=n).filter(|j| j % 2 == i % 2);
        let half: Vec<_> = half.map(|j| format!(" dep:p{j}")).collect();
        format!("T{i} id:t{i} dep:p0{}\n", half.concat())
    });
    let todo = ["P0 id:p0\n".to_owned()]
        .into_iter()
        .chain(pres)
        .chain([chain(n)])
        .chain(waits);
    let dir = folder(todo.collect::<Vec<_>>().concat(), None);
    let pres = nrs(2..=n + 1) + ",1";
    let waiting = nrs(2 * n + 2..=3 * n + 1);
    let counts = counted(|| {
        dep(&dir.env(), &target(&waiting), &target(&pres), None).expect("dep");
    });
    // The links written grow with both, and each is read and looked up.
    Counted {
        looked: 0,
        words: 0,
        ..counts
    }
}

/// A claim, one of `n`, on each odd line.
fn claim(i: usize, n: usize) -> String {
    let hour = i % n;
    let claim = format!(" started:2026-09-27T0{hour}00Z owner:o{hour}");
    if i % 2 == 1 { claim } else { String::new() }
}

/// `n` plain tasks, the first two `dep` on all the others: a write that asks
/// twice about links to tasks that wait for none.
fn plain_depended_on(n: usize) -> Counted {
    let dir = folder(plain(n), None);
    let (waiting, prereq) = (target("1,2"), target(&nrs(3..=n)));
    counted(|| {
        dep(&dir.env(), &waiting, &prereq, None).expect("dep");
    })
}

/// One plain task `dep` on the end of a chain of `n`: a write that asks
/// once, on a list where most tasks link.
fn chain_depended_on_once(n: usize) -> Counted {
    let dir = folder(chain(n) + &plain(1), None);
    let (waiting, prereq) =
        (target(&(n + 1).to_string()), target(&n.to_string()));
    counted(|| {
        dep(&dir.env(), &waiting, &prereq, None).expect("dep");
    })
}

/// A task that waits for a plain one and for the end of a chain of `n`,
/// refused a `dep` on the plain one: the walk stops at the loop it finds.
fn refused_on_a_fan(n: usize) -> Counted {
    let fan = format!("A id:a dep:b dep:c{}\nB id:b\n", n - 1);
    let dir = folder(fan + &chain(n), None);
    counted(|| {
        dep(&dir.env(), &target("2"), &target("1"), None).expect_err("a loop");
    })
}

/// An edit refused for each `step`th of `n` lines of the done file, halves of
/// moves of one id, of `days` days in turn: each of a day of its own has its
/// other half. As many lines of the todo file share an id that no line of the
/// done file has.
fn refused_on_halves(n: usize, step: usize, days: usize) -> Counted {
    let each = |i: usize| {
        let i = i % days;
        format!(
            "x 2026-{:02}-{:02} wontdo:true id:u\n",
            i / 28 + 1,
            i % 28 + 1
        )
    };
    // the todo file from the oldest on, the done file from the newest
    let todo = (0..n).map(each).collect::<String>();
    let done = (0..n).rev().map(each).collect::<String>();
    let dir = folder(todo + &"x 2026-09-01 T id:t\n".repeat(n), Some(&done));
    let some = (1..=n).step_by(step).map(|i| format!("done:{i}"));
    let some = target(&some.collect::<Vec<_>>().join(","));
    counted(|| {
        append(&dir.env(), &some, "x").expect_err("archived");
    })
}

/// What a start refused for a done line of the todo file reads of its id,
/// which `n` lines of the done file have, its half among them.
fn refused_beside_twins(n: usize) -> usize {
    let done = "x 2026-09-28 D id:u\n".repeat(n);
    let dir = folder("x 2026-09-28 D id:u\n", Some(&done));
    let read = counted(|| {
        let opts = ClaimOpts::default();
        start(&dir.env(), &target("1"), opts).expect_err("done");
    });
    read.looked + read.compared + read.words
}

/// What the last `n` of `2 * n` lines look at when a `wontdo` passes over
/// them, each the half of a stopped move with `records` of other days. The
/// first of them use up what the hints of a call may read.
fn passed_over_past_the_room(n: usize, records: usize) -> usize {
    let of = |day: usize| {
        let each = move |i| format!("x 2026-09-{day} D id:d{i}\n");
        (0..2 * n).map(each).collect::<String>()
    };
    let done = (28 - records..=28).map(of).collect::<String>();
    let dir = folder(of(28), Some(&done));
    let looked = |most: usize| {
        let all = target(&nrs(1..=most));
        let opts = DoOpts {
            wontdo: true,
            ..DoOpts::default()
        };
        counted(|| {
            finish(&dir.env(), &all, opts).expect("passed over");
        })
        .looked
    };
    looked(2 * n) - looked(n)
}

/// How many of `n` lines are asked for the step an agent's hint gives, done
/// ones with an id each that finds none or, for `id` alone, open ones with no
/// id: by `id`, which has it for each or for none, by `start`, which has it
/// for none, and by `reopen`, which has it for the first.
fn asked_for_a_step(n: usize) -> usize {
    let open = "A\n".repeat(n);
    let shut = "x 2026-09-01 A id:a/k\n".repeat(n);
    let dir = folder(&open, Some(&shut));
    let snap = snapshot(&dir, open.as_bytes(), shut.as_bytes());
    let refs = (1..=n).map(|i| format!("done:{i}")).collect::<Vec<_>>();
    let (open, shut) = (target(&nrs(1..=n)), target(&refs.join(",")));
    let asked = Cell::new(0);
    for (command, own, found, refs) in [
        ("id", Verb::Id, n, &shut),
        ("id", Verb::Id, 0, &shut),
        ("id", Verb::Id, n, &open),
        ("start", Verb::Start, 0, &shut),
        ("reopen", Verb::Reopen, 1, &shut),
    ] {
        let refs: Vec<&Target> = refs.iter().collect();
        let left = Cell::new(found);
        let step = |_: &Target, task| {
            asked.set(asked.get() + 1);
            let more = left.get().checked_sub(1)?;
            left.set(more);
            Some((own, task))
        };
        let call = (command, None, Given::default());
        id_hint(&snap, &refs, call, step).expect("a hint");
    }
    asked.get()
}

/// An edit refused for one line of the done file, with `n` ids on a line of
/// the todo file and two of the done file each.
fn refused_among_shared_ids(n: usize) -> Counted {
    let lines = |day: usize| {
        let each =
            (0..n).map(move |i| format!("x 2026-09-0{day} D id:d{i}\n"));
        each.collect::<String>()
    };
    let dir = folder(lines(1), Some(&(lines(1) + &lines(2))));
    counted(|| {
        append(&dir.env(), &target("done:1"), "x").expect_err("archived");
    })
}

/// `n` tasks that share `ids` in turn, all deleted, `recorded` for an undo
/// or not: the record of what an undo gives back asks which files held the
/// id of each.
fn shared_ids_deleted(n: usize, ids: &[&str], recorded: bool) -> Counted {
    let each = ids.iter().cycle().take(n).enumerate();
    let each = each.map(|(i, id)| format!("T{i} id:{id}\n"));
    let dir = folder(each.collect::<String>(), Some("x D id:d\n"));
    let mut env = dir.env();
    env.record_undo = recorded;
    let all = target(&nrs(1..=n));
    counted(|| {
        let gone = del(&env, &all, ClaimOpts::default());
        let rec = gone.expect("del").take_undo();
        let files = rec.iter().flat_map(|rec| &rec.files);
        let kept = files.map(|f| f.elsewhere.len()).sum::<usize>();
        assert_eq!(kept, 0, "lines of a file that held no such id");
    })
}

/// The allocation calls that a start refused for `n` blockers makes for an
/// agent, who reads each by its id, past those for a person, who reads its
/// number.
fn blockers_named_to_an_agent(n: usize) -> usize {
    let each = (1..=n).map(|i| format!("B{i} id:b{i}\n"));
    let deps = (1..=n).map(|i| format!(" dep:b{i}"));
    let todo = each.chain(["W".to_owned()]).chain(deps).collect::<String>();
    let dir = folder(todo + "\n", None);
    let calls = |actor| {
        let env = Env { actor, ..dir.env() };
        let waits = target(&(n + 1).to_string());
        let refused = || {
            start(&env, &waits, ClaimOpts::default()).expect_err("blocked");
        };
        counted(refused).calls
    };
    let agent = calls(Actor::named("agent1").expect("actor"));
    usize::try_from(agent.abs_diff(calls(Actor::Human))).expect("count")
}

/// The allocation calls made asking `n` rows whether a message says their
/// line, when one message says another line and one says none.
fn lines_no_message_says(n: usize) -> usize {
    let each = (0..=n).map(|i| format!("T{i} dep:r\n"));
    let todo = each.collect::<String>();
    let dir = folder(&todo, None);
    let mut tx = Tx::new(snapshot(&dir, todo.as_bytes(), b""), false);
    let at = |index| LineRef {
        source: Source::Todo,
        index,
    };
    let other = Of::Line(b"T0 dep:r".to_vec());
    tx.say(tx.row_name(at(0)).of(other));
    tx.messages.push(Msg::default());
    let said = ByRow::of(&tx.messages);
    let line = |text: String| Line::parse(text.as_bytes());
    let calls = (1..=n).map(|i| {
        let (line, now) = (line(format!("T{i} dep:r")), line(format!("T{i}")));
        counted(|| tx.restate((&said, at(i)), &line, &now)).calls
    });
    usize::try_from(calls.sum::<u64>()).expect("count")
}

/// The allocation calls made referring to `n` tasks by their ids, past one
/// for each.
fn tasks_referred_to(n: usize) -> usize {
    let todo = chain(n);
    let dir = folder(&todo, None);
    let snap = snapshot(&dir, todo.as_bytes(), b"");
    let refer = || {
        for task in snap.tasks() {
            assert!(snap.ref_of(task).id.is_some());
        }
    };
    refer(); // what the first look for an id builds is not each task's
    let calls = usize::try_from(counted(refer).calls).expect("count");
    calls.saturating_sub(n)
}

/// `n` tasks in a chain: each has an id and waits for the one before.
fn chain(n: usize) -> String {
    let each = |i: usize| match i {
        0 => "C0 id:c0\n".to_owned(),
        _ => format!("C{i} id:c{i} dep:c{}\n", i - 1),
    };
    (0..n).map(each).collect()
}

/// The line numbers `range`, as `refs` read them.
fn nrs(range: std::ops::RangeInclusive<usize>) -> String {
    range.map(|i| i.to_string()).collect::<Vec<_>>().join(",")
}

/// `n` tasks without links.
fn plain(n: usize) -> String {
    "P\n".repeat(n)
}

/// Every task an id, every tenth repeating the one before, three in five
/// waiting for the one before, the first claimed; read as `ls --json`
/// reads a list.
fn repeating(n: usize) -> Counted {
    let id = |i: usize| if i % 10 == 9 { i - 1 } else { i };
    let each = |i: usize| {
        let dep = (i % 5 < 3 && i > 0).then(|| format!(" dep:r{}", id(i - 1)));
        let dep = dep.unwrap_or_default();
        let claim = match i {
            0 => " started:2026-09-29T0800Z owner:agent2",
            _ => "",
        };
        format!("R{i} id:r{}{dep}{claim}\n", id(i))
    };
    let todo: String = (0..n).map(each).collect();
    let dir = folder(&todo, None);
    counted(|| {
        let snap = snapshot(&dir, todo.as_bytes(), b"");
        let tasks = snap.tasks().iter();
        let found = tasks.clone().filter(|t| snap.found_id(t).is_some());
        let warned = snap.warnings_for(tasks).count();
        assert!(found.count() > 0 && warned > 0);
    })
}

/// `n` lines added to a file of `n` plain tasks, with a done file of `4 * n`
/// lines (which the add fills too).
fn added(n: usize) -> Counted {
    let done = "x 2026-09-01 D\n".repeat(4 * n);
    let dir = folder(plain(n), Some(&done));
    let texts = (0..n).map(|i| format!("N{i}")).collect();
    let params = AddParams {
        texts,
        ..AddParams::default()
    };
    counted(|| {
        add(&dir.env(), &params).expect("add");
    })
}

/// The second half of `n` tasks moved to the top.
fn second_half_moved(n: usize) -> Counted {
    // each line its own: a move of twins leaves the same bytes
    let each = |i: usize| format!("T{i}\n");
    let dir = folder((0..2 * n).map(each).collect::<String>(), None);
    let half = parse_refs(&nrs(n + 1..=2 * n)).expect("refs");
    counted(|| {
        reorder(&dir.env(), &half, &Placement::Position(1)).expect("mv");
    })
}

/// `n` recurring tasks done, each spawning the next.
fn recurring_done(n: usize) -> Counted {
    let each = |i: usize| format!("R{i} due:2026-10-10 rec:1w\n");
    let dir = folder((0..n).map(each).collect::<String>(), None);
    let all = parse_refs(&nrs(1..=n)).expect("refs");
    counted(|| {
        finish(&dir.env(), &all, DoOpts::default()).expect("do");
    })
}

/// `P id:p` and `n` plain tasks each given a `dep:` on it by `append`.
fn deps_appended(n: usize) -> Counted {
    let dir = folder(format!("P id:p\n{}", plain(n)), None);
    let waiting = parse_refs(&nrs(2..=n + 1)).expect("refs");
    counted(|| {
        append(&dir.env(), &waiting, "dep:p").expect("append");
    })
}

/// `n` lines that wait for `P id:p` added.
fn deps_added(n: usize) -> Counted {
    let dir = folder("P id:p\n", None);
    let params = AddParams {
        texts: (0..n).map(|i| format!("N{i} dep:p")).collect(),
        ..AddParams::default()
    };
    counted(|| {
        add(&dir.env(), &params).expect("add");
    })
}

/// `n` lines keyed by an id added if absent to the `n` tasks that hold the
/// keys, each found by its key, the last first.
fn keyed_if_absent(n: usize) -> Counted {
    let each = |i: usize| format!("T{i} id:k{i}\n");
    let dir = folder((0..n).rev().map(each).collect::<String>(), None);
    let params = AddParams {
        texts: (0..n).map(|i| format!("K{i} id:k{i}")).collect(),
        if_absent: true,
        ..AddParams::default()
    };
    counted(|| {
        add(&dir.env(), &params).expect("add");
    })
}

/// `n` tasks that wait for `P id:p` no longer do.
fn undep_of_many(n: usize) -> Counted {
    let waiting = (0..n).map(|i| format!("W{i} dep:p\n"));
    let dir = folder(format!("P id:p\n{}", waiting.collect::<String>()), None);
    let waiting = parse_refs(&nrs(2..=n + 1)).expect("refs");
    counted(|| {
        undep(&dir.env(), &waiting, &target("1")).expect("undep");
    })
}

/// The `n` tasks of a file added again, each by its text, if absent.
fn texts_if_absent(n: usize) -> Counted {
    let each = |i: usize| format!("T{i}\n");
    let dir = folder((0..n).rev().map(each).collect::<String>(), None);
    let params = AddParams {
        texts: (0..n).map(|i| format!("T{i}")).collect(),
        if_absent: true,
        ..AddParams::default()
    };
    counted(|| {
        add(&dir.env(), &params).expect("add");
    })
}

/// The first of `n + 1` tasks made to wait for the `n` after it, which
/// have ids or are given them.
fn waiting_on_many(n: usize, ids: bool) -> Counted {
    let each = |i: usize| {
        let id = if ids {
            format!(" id:p{i}")
        } else {
            String::new()
        };
        format!("P{i}{id}\n")
    };
    let dir =
        folder(format!("W\n{}", (0..n).map(each).collect::<String>()), None);
    let pres = parse_refs(&nrs(2..=n + 1)).expect("refs");
    counted(|| {
        dep(&dir.env(), &target("1"), &pres, None).expect("dep");
    })
}

/// The first of `n + 1` tasks that waits for the `n` after it, changed by
/// `run` with the first and the `n` after it.
fn on_many(
    n: usize,
    run: impl Fn(&Env<'_>, &[Target], &[Target]) -> Result<Outcome>,
) -> Counted {
    let ids = |i: usize| format!("P{i} id:p{i}\n");
    let dep = |i: usize| format!(" dep:p{i}");
    let deps: String = (0..n).map(dep).collect();
    let todo = format!("W{deps}\n{}", (0..n).map(ids).collect::<String>());
    let dir = folder(todo, None);
    let pres = parse_refs(&nrs(2..=n + 1)).expect("refs");
    counted(|| {
        run(&dir.env(), &target("1"), &pres).expect("run");
    })
}

/// One task with `n` names, each ending in a mark, untagged.
fn untag_marked(n: usize) -> Counted {
    let dir = folder(format!("W{}\n", " w @x;".repeat(n)), None);
    counted(|| {
        untag(&dir.env(), &target("1"), &["@x".to_owned()]).expect("untag");
    })
}

/// The first of `n + 1` tasks that waits for the `n` after it, made to
/// wait for none.
fn undep_on_many(n: usize) -> Counted {
    on_many(n, undep)
}

/// The first of `n + 1` tasks that waits for the `n` after it, made to
/// wait for them again.
fn redep_on_many(n: usize) -> Counted {
    on_many(n, |env, task, pres| dep(env, task, pres, None))
}

/// `n` lines that all carry `id:t` each given an id of its own.
fn ids_of_twins(n: usize) -> Counted {
    let each = |i: usize| format!("T{i} id:t\n");
    let dir = folder((0..n).map(each).collect::<String>(), None);
    let all = parse_refs(&nrs(1..=n)).expect("refs");
    counted(|| {
        id(&dir.env(), &all, None).expect("id");
    })
}

/// `n` lines that share an id, each followed by a line without one, all
/// given ids by one write.
fn ids_between_twins(n: usize) -> Counted {
    let each = |i: usize| format!("A{i} id:t{i}\nB{i} id:t{i}\nP{i}\n");
    let dir = folder((0..n).map(each).collect::<String>(), None);
    let all = parse_refs(&nrs(1..=3 * n)).expect("refs");
    counted(|| {
        id(&dir.env(), &all, None).expect("id");
    })
}

/// `n` pairs of lines that share an id, each pair waiting for the one
/// before, the first line of each given an id of its own.
fn ids_of_chained_twins(n: usize) -> Counted {
    let each = |i: usize| {
        let dep = if i > 0 {
            format!(" dep:t{}", i - 1)
        } else {
            String::new()
        };
        format!("A{i} id:t{i}{dep}\nB{i} id:t{i}{dep}\n")
    };
    let dir = folder((0..n).map(each).collect::<String>(), None);
    let firsts: Vec<String> =
        (0..n).map(|i| (2 * i + 1).to_string()).collect();
    let firsts = target(&firsts.join(","));
    counted(|| {
        id(&dir.env(), &firsts, None).expect("id");
    })
}

/// The write `end` of the todo file `first` with `n` lines after it that
/// `rest` gives.
fn beside(
    first: &str,
    n: usize,
    rest: impl Fn(usize) -> String,
    end: impl Fn(&Env<'_>) -> Result<Outcome>,
) -> Counted {
    let rest: String = (0..n).map(rest).collect();
    let dir = folder(format!("{first}{rest}"), None);
    counted(|| {
        end(&dir.env()).expect("a write");
    })
}

/// The first line, `A id:a/k` with `deps`, given a new id beside `n` done
/// lines that `rest` gives.
fn renewed_beside(
    deps: &str,
    n: usize,
    rest: impl Fn(usize) -> String,
) -> Counted {
    let done = |i| format!("x 2026-09-01 {}\n", rest(i));
    let new = |env: &Env<'_>| id(env, &target("1"), None);
    beside(&format!("A id:a/k{deps}\n"), n, done, new)
}

/// `n` done lines X that wait for the first line, which gets a new id, and
/// for a chain of `n` done lines, whose last waits for a done line for each
/// X, which waits for that X: each is on a loop only a walk of the chain
/// finds, and none says anything of the next. In the chain each waits for the
/// next one, or for `every` later one.
fn loops_through_a_chain(n: usize, every: bool) -> Counted {
    let end = |i: usize| format!(" dep:d{i}");
    let ends: String = (0..n).map(end).collect();
    let rest = |i: usize| match (i / n, i % n) {
        (0, i) => format!("X id:x{i} dep:a/k dep:c0"),
        (1, i) if i + 1 < n => {
            let last = if every { n } else { i + 2 };
            let later = (i + 1..last).map(|to| format!(" dep:c{to}"));
            format!("C id:c{i}{}", later.collect::<String>())
        }
        (1, i) => format!("C id:c{i}{ends}"),
        (_, i) => format!("D id:d{i} dep:x{i}"),
    };
    renewed_beside("", 3 * n, rest)
}

/// A chain of done tasks, each waiting for the next, after a task that
/// waits for itself, for the second line and for the chain, and one that
/// waits for an id no line has.
const LOOPED: &str = "A id:a/k dep:a/k dep:b dep:t0\nB id:b\nC dep:new\n";
const CHAINED: fn(usize) -> String =
    |i| format!("x 2026-09-01 T{i} id:t{i} dep:t{}\n", i + 1);

/// The tasks reached by the write `end` of two tasks on loops of their own,
/// the first before a chain that ends, and the line `third`: with it, no
/// line names an id in vain.
fn none_in_vain(
    n: usize,
    third: &str,
    end: impl Fn(&Env<'_>) -> Result<Outcome>,
) -> usize {
    let first =
        format!("A id:a/k dep:a/k dep:t0\nB id:b/k dep:b/k\n{third}\n");
    let ends = |i| {
        if i < n {
            CHAINED(i)
        } else {
            format!("T id:t{n}\n")
        }
    };
    beside(&first, n + 1, ends, end).reached
}

/// `n` tasks, each with an id of its own, all ended by one write `end`:
/// each id it took off is asked whether a line still carries it.
fn ended_with_ids(
    n: usize,
    end: impl Fn(&Env<'_>, &[Target]) -> Result<Outcome>,
) -> Counted {
    let each = |i: usize| format!("T{i} id:k{i}\n");
    let dir = folder((0..n).map(each).collect::<String>(), None);
    let all = target(&nrs(1..=n));
    counted(|| {
        end(&dir.env(), &all).expect("end");
    })
}

/// `n` tasks with ids done, kept in the todo file or archived.
fn done_with_ids(n: usize, archive: Toggle) -> Counted {
    let opts = DoOpts {
        archive,
        ..DoOpts::default()
    };
    ended_with_ids(n, |env, all| finish(env, all, opts))
}

/// A name and what a write or read of `n` lines counts.
type Growth = (&'static str, fn(usize) -> Counted);

/// How many bytes a task is found to share with a guard, where each of many
/// places holds a long start of it: a run of `n` characters with another at
/// its end, in the guard and then amid the task; one with a gap behind it
/// whose first place in the task is drawn like it; one of which the guard has
/// only the end; three characters again and again; that with others behind
/// it, where the text has it before with one other changed; and a run with
/// another at its end again and again, the last one shorter. A guard the task
/// has not is looked for once, though the text is not the whole line, and not
/// at all when drawing it adds more than drawing the task; and one
/// with starts of every length in the text, none of them a repeat of a few
/// characters, is found to share no more than the others.
fn guarded_by_a_run(n: usize) -> usize {
    let (run, odd) = ("\u{202e}".repeat(n), "\u{202d}");
    let gap = format!("{run}\u{2066} a {run}{run} b {run}{odd} a");
    let turn = format!("\u{202e}{odd}\u{202e}");
    let turns = turn.repeat(n);
    let past = format!("{turns}\u{2066}{turn}");
    let short = format!("{}{odd}", &run[..66]);
    let runs = format!("\u{202e}{short}").repeat(n);
    let rows = [
        (format!("{run}{run}{odd}"), format!("{run}{odd}")),
        (format!("q{run}{odd}{run}{run}"), format!("{run}{run}")),
        (gap, format!("{run}{odd} a")),
        (format!("{run}{odd}"), format!("{}{odd}", &run[..60])),
        (format!("{turns}{turns}{odd}"), format!("{turns}{odd}")),
        (format!("{turns}\u{2066}{odd}{past}"), past),
        (format!("{runs}{runs}{short}"), format!("{runs}{short}")),
    ];
    let compared = |task: &str, guard: &str, holds: bool| {
        let dir = folder(format!("{task}\n"), None);
        let mut one = target("1");
        one[0].set_expect(guard, false);
        COMPARED.set(0);
        let got = untag(&dir.env(), &one, &["@x".to_owned()]);
        assert_eq!(got.is_ok(), holds, "{guard:?} on {task:?}");
        COMPARED.get()
    };
    let missing = format!("{run}{odd}");
    COMPARED.set(0);
    assert!(!is_part(
        format!("{run}{run}").as_bytes(),
        missing.as_bytes()
    ));
    let once = COMPARED.get();
    let tagged = compared(&format!("(A) {run}{run} @y"), &missing, false);
    assert_eq!(tagged, once, "looked for in the line and in its text");
    let (letters, escapes) = ("a".repeat(60), "\u{1b}".repeat(n));
    let task = format!("{}\u{1b}", letters.repeat(2 + n / 15));
    let drawn = compared(&task, &format!("{letters}{escapes}"), false);
    assert_eq!(drawn, 0, "looked for, though drawing adds more to it");
    let twice = |w: Vec<u8>, _| {
        w.iter()
            .flat_map(|b| [b'a', b'a' + u8::from(*b == b'a')])
            .collect()
    };
    let starts: Vec<u8> = (0..14).fold(vec![b'a'], twice);
    for part in 1..8 {
        let guard = [&starts[..starts.len() / 8 * part], b"-"].concat();
        COMPARED.set(0);
        assert!(!is_part(&starts, &guard));
        let (bytes, most) = (COMPARED.get(), 2 * (starts.len() + guard.len()));
        assert!(bytes <= most, "{bytes} read again, {part} of 8");
    }
    let each = rows.map(|(task, guard)| {
        let bytes = compared(&task, &guard, true);
        let most = 2 * (task.len() + guard.len());
        assert!((1..=most).contains(&bytes), "{bytes} read again: {task:?}");
        bytes
    });
    each.iter().sum()
}

/// A name and one count of a write of `n` lines.
type Flat = (&'static str, fn(usize) -> usize);

/// The writes and reads whose cost each count holds: each lookup of an id
/// in a built list or a write costs the same however many lines share it,
/// and a loop is looked for in the class of a link, not in the list.
const GROWTH_ROWS: &[Growth] = &[
    ("one id on many lines", looked_at),
    (
        "done lines reopened beside open ones, some with no claim",
        |n| {
            let open = |i| format!("A{} id:k\n", claim(i, 7));
            let shut =
                |i| format!("x 2026-09-28 A{} id:k\n", claim(2 * i + 1, 5));
            let refs = nrs(1..=n).replace(',', ",done:");
            reopened(n, open, shut, &format!("done:{refs}"))
        },
    ),
    ("tasks archived beside the records of other days", |n| {
        archived(n, n, n)
    }),
    ("lines archived beside the copies of their words", |n| {
        let text = |tag: &str| -> String {
            let line = |i| format!("x 2026-09-28 A{i} id:k{tag}\n");
            (1..=n).map(line).collect()
        };
        let dir = folder(text(""), Some(&text(" t:1")));
        counted(|| {
            archive_named(&dir.env(), &target(&nrs(1..=n))).expect("archive");
        })
    }),
    ("lines archived beside two copies, all of their day", |n| {
        let line = |i: usize, tag: &str| {
            let (month, day) = (i / 28 + 1, i % 28 + 1);
            format!("x 2026-{month:02}-{day:02} A{i} id:k{tag}\n")
        };
        let two = |i| line(i, " t:1") + &line(i, " t:2");
        all_archived(n, |i| line(i, ""), two)
    }),
    (
        "lines archived over their halves behind one of no line",
        |n| {
            let line = |i| format!("x 2026-09-28 A{i:03} id:k\n");
            all_archived(n, line, |i| line(i - 1))
        },
    ),
    (
        "done lines restored beside the records of other days",
        |n| {
            restored(
                n,
                &"x 2026-09-01 A id:k t:1\nx 2026-09-01 A id:k\n"
                    .repeat(n / 2),
                &"x 2026-09-28 A id:k\n".repeat(n),
            )
        },
    ),
    ("halves of one id moved back, each of its own day", |n| {
        let days = (1..=n).map(|i| (i / 28 + 1, i % 28 + 1));
        let each: Vec<_> = days
            .map(|(m, d)| format!("x 2026-{m:02}-{d:02} A id:k\n"))
            .collect();
        restored(n, &each.concat(), &each.concat())
    }),
    ("restored beside lines with a tag it drops", |n| {
        strangers(n, "A ended:2026-09-28T0800Z", "x 2026-09-28 A")
    }),
    ("restored beside lines with their priority as a tag", |n| {
        strangers(n, "A pri:B", "x 2026-09-28 A pri:B")
    }),
    ("restored beside lines of another priority", |n| {
        strangers(n, "(C) A", "x 2026-09-28 A pri:B")
    }),
    (
        "restored beside lines with its word as their priority",
        |n| strangers(n, "(B) A", "x 2026-09-28 (B) A pri:C"),
    ),
    ("restored beside lines of another first date", |n| {
        strangers(
            n,
            "2026-08-01 2026-01-01 A",
            "x 2026-09-28 2026-09-01 2026-01-01 A",
        )
    }),
    ("restored beside lines of another century", |n| {
        strangers(n, "1926-09-01 A", "x 2026-09-28 2026-09-01 A")
    }),
    (
        "restored beside lines of another claim and first date",
        |n| {
            let (open, shut) = (
                "2026-08-01 2026-01-01 A",
                "x 2026-09-28 2026-09-01 2026-01-01 A",
            );
            strangers(
                n,
                &format!("{open}{}", claim(1, 5)),
                &format!("{shut}{}", claim(3, 5)),
            )
        },
    ),
    ("restored beside lines dated for their text", |n| {
        strangers(n, "(A) 2026-09-01 x foo", "x 2026-09-28 x foo pri:A")
    }),
    ("restored beside lines dated for no text", |n| {
        strangers(n, "2026-09-01 (B) A", "x 2026-09-28 A pri:B")
    }),
    ("restored beside lines dated before a word", |n| {
        strangers(n, "2026-08-01 (B) (C) A", "x 2026-09-28 (C) A pri:B")
    }),
    ("restored beside lines dated after a word", |n| {
        strangers(
            n,
            "(B) 2026-08-01 2026-01-01 A",
            "x 2026-09-28 (B) 2026-01-01 A",
        )
    }),
    ("lines with no mark restored", |n| {
        strangers(n, "A  pri:B", "A pri:B")
    }),
    ("restored beside lines of other days, filed by hash", |n| {
        let day =
            |i| format!("2026-{:02}-{:02} A id:k\n", i / 28 + 1, i % 28 + 1);
        let todo: String = (0..n / 2).map(day).collect();
        let done =
            (0..n / 2).rev().map(|i| format!("x 2026-09-28 {}", day(i)));
        let done = done.collect::<String>();
        let (open, shut) = ("B id:k\n", "x 2026-09-28 C id:k\n");
        restored(
            n / 2 * 2,
            &(open.repeat(n / 2) + &todo),
            &(shut.repeat(n / 2) + &done),
        )
    }),
    ("archived with other letters in front", |n| {
        all_archived(n, lettered, |_| "x 2026-09-28 Q id:k\n".into())
    }),
    ("restored with other letters in front", |n| {
        let done: String = (1..=n).map(lettered).collect();
        restored(n, &"Q id:k\n".repeat(n), &done)
    }),
    ("a chain deleted and undone", chain_undone),
    ("tasks sharing two ids deleted", |n| {
        shared_ids_deleted(n, &["a", "b"], true)
    }),
    ("tasks depending on the end of a chain", chain_depended_on),
    ("tasks holding a dep beside a chain", held_beside_a_chain),
    ("a refused edit of done lines of one id", |n| {
        refused_on_done(n, |_| "u".to_owned())
    }),
    ("a cut named for an archived task beside a fan", |n| {
        cuts::beside_a_fan(n, |env| append(env, &target("done:1"), "x"))
    }),
    ("a cut named for a start beside a fan", |n| {
        cuts::beside_a_fan(n, |env| {
            start(env, &target("1"), ClaimOpts::default())
        })
    }),
    ("cuts named for tasks passed over", cuts::beside_a_chain),
    ("steps named for halves passed over", cuts::of_halves),
    ("the light of done rows of one id, a half of each", |n| {
        let record = |i| format!("x 20{i:02}-09-01 D id:u\n");
        lit(n, [record, record], true)
    }),
    (
        "tasks holding a set for each two beside a chain",
        spread_beside_a_chain,
    ),
    (
        "tasks holding one of many beside a chain",
        fan_beside_a_chain,
    ),
    // four times the size: a tenth of the tasks repeat an id
    ("ids repeated along dependencies", |n| repeating(4 * n)),
    ("lines added with a done file", added),
    ("the second half moved to the top", second_half_moved),
    ("recurring tasks done", recurring_done),
    ("dep: appended to many", deps_appended),
    ("lines with a dep: added", deps_added),
    ("keyed lines added if absent", keyed_if_absent),
    ("undep of many on one", undep_of_many),
    ("texts added if absent", texts_if_absent),
    ("one task waiting for many with ids", |n| {
        waiting_on_many(n, true)
    }),
    ("one task waiting for many without ids", |n| {
        waiting_on_many(n, false)
    }),
    ("undep of one on many", undep_on_many),
    ("untag of many names with marks", untag_marked),
    ("ids given to chained twins", ids_of_chained_twins),
    // a walk for each of all it leads to would walk the list
    ("ids given to every second task of a chain both ways", |n| {
        // even: the last, whose one link is in vain, waits for a new id
        let n = 2 * n;
        let each = |i: usize| {
            format!("A{i} id:a/{i} dep:a/{} dep:a/{}\n", i + 1, i.max(1) - 1)
        };
        let odd = (1..=n).step_by(2).map(|i| i.to_string());
        let odd = target(&odd.collect::<Vec<_>>().join(","));
        beside("", n, each, |env| id(env, &odd, None))
    }),
    ("an id given to a task on many loops", |n| {
        let dep = |i: usize| format!(" dep:t{i}");
        let deps: String = (0..n).map(dep).collect();
        let each = |i| format!("T{i} id:t{i} dep:a/k\n");
        let new = |env: &Env<'_>| id(env, &target("1"), None);
        beside(&format!("A id:a/k{deps}\n"), n, each, new)
    }),
    // a walk for each done line on a loop as read would walk them all
    ("an id given to a task on loops with many done", |n| {
        let dep = |i: usize| format!(" dep:t{i}");
        let deps: String = (0..n).map(dep).collect();
        renewed_beside(&deps, n, |i| format!("T{i} id:t{i} dep:a/k"))
    }),
    ("an id given to a task a loop of many done waits for", |n| {
        let next = |i: usize| (i + 1) % n;
        let rest = |i| format!("T{i} id:t{i} dep:a/k dep:t{}", next(i));
        renewed_beside("", n, rest)
    }),
    ("ids given to plain lines between twins", ids_between_twins),
    ("many with ids removed", |n| {
        ended_with_ids(n, |env, all| del(env, all, ClaimOpts::default()))
    }),
    ("many with ids done", |n| done_with_ids(n, Toggle::Off)),
    ("many with ids done and archived", |n| {
        done_with_ids(n, Toggle::On)
    }),
];

/// What is held to grow with the text or the lines, not with their square:
/// the bytes a search for a guard reads; and the passes over a file of
/// writes whose looks at ids are not held so, as each search of the id
/// index looks at as many ids as the count of the lines of one id has bits.
const LINEAR_ROWS: &[Flat] = &[
    (
        "a guard with a run or a few characters again and again: bytes of \
         the task that it shares",
        guarded_by_a_run,
    ),
    ("ids given to lines that share one: scanned", |n| {
        ids_of_twins(n).scanned
    }),
];

/// The writes that count the same however many lines there are: the tasks
/// a class search enters, of one that asks about links to plain tasks and
/// of one that asks once; the tasks a refused `dep` walks to its loop;
/// the lines a refused edit looks at past the two that naming a line with
/// an id no other shares takes;
/// the calls that naming blockers by id makes past naming them by number,
/// and those of rows a cascade changes that no message says; the lines the
/// undo record of a delete looks at for each task that shares one id, and
/// those that a `reopen` does for each open task whose id no other has; the
/// lines a `reopen` compares token by token with the one it is about, and
/// what it asks of a whole line to tell the tags it takes off; the lines a
/// `do --archive` or `reopen` hashes, and those one asks before it files
/// them.
const FLAT_ROWS: &[Flat] = &[
    (
        "a start refused beside twins past what a hint reads: read past \
         three searches for the id",
        |n| refused_beside_twins(8 * n) - 3 * (8 * n).ilog2() as usize,
    ),
    (
        "lines passed over past what the hints of a call read: looked past \
         those with no record",
        |n| {
            let [with, without] =
                [2, 0].map(|days| passed_over_past_the_room(n, days));
            with - without
        },
    ),
    (
        "lines that need a new id past what the hints of a call walk: \
         looked past those of a list that names no id in vain",
        |n| {
            let [vain, none] =
                ["v", "p"].map(|on| hinted_past_the_room(n, on));
            vain.into_iter().zip(none).map(|(v, n)| v.abs_diff(n)).sum()
        },
    ),
    ("lines an agent numbers: asked for a step", asked_for_a_step),
    (
        "a refused edit of done lines, an id each: looked past two",
        |n| refused_on_done(n, |i| format!("d{i}")).looked - 6 * n,
    ),
    (
        "the light of done rows, a record of each: looked past three",
        |n| {
            let of = |month: usize| {
                move |i| format!("x 2026-0{month}-01 D{i} id:d{i}\n")
            };
            lit(n, [of(9), of(8)], false).looked - 3 * n
        },
    ),
    ("a refused edit of halves: facts asked", |n| {
        refused_on_halves(n, 2, n).asked
    }),
    ("del of a task many wait for: reached", |n| {
        let gone = target("1");
        let del = |env: &Env<'_>| del(env, &gone, ClaimOpts::default());
        beside("A id:a/k\n", n, |_| "W dep:a/k\n".into(), del).reached
    }),
    ("del of one a task on a loop waits for: reached", |n| {
        let gone = target("2");
        let del = |env: &Env<'_>| del(env, &gone, ClaimOpts::default());
        beside(LOOPED, n, CHAINED, del).reached
    }),
    (
        "an id given to a task on a loop beside a chain: entered",
        |n| {
            let new = |env: &Env<'_>| id(env, &target("1"), Some("new"));
            beside(LOOPED, n, CHAINED, new).entered
        },
    ),
    // drawn or typed, one or more, and whether or not a line names one of
    // them: the chain is walked once
    (
        "ids given on loops beside a chain: reached, past a walk each",
        |n| {
            let past = |third: &str, write: &dyn Fn(&Env<'_>) -> _| {
                let loops = format!(
                    "A id:a/k dep:a/k dep:t0\nB id:b/k dep:b/k\n{third}\n"
                );
                beside(&loops, n, CHAINED, write).reached.abs_diff(n)
            };
            let draw = |on| move |env: &Env<'_>| id(env, &target(on), None);
            let drawn = format!("C dep:{}", seeded(b"a/k")(4));
            past("C dep:m", &draw("1,2"))
                + past(&drawn, &draw("1,2"))
                + past("C dep:m", &draw("1"))
                + past("C dep:m", &adding(&["A id:o", "B id:p"], true))
        },
    ),
    // what one search or walk went over, the next does not
    ("ids given to two that lead to a chain: reached", |n| {
        let loops =
            "A id:a/k dep:a/k dep:t0\nB id:b/k dep:b/k dep:t0\nC dep:m\n";
        let new = |env: &Env<'_>| id(env, &target("1,2"), None);
        beside(loops, n, CHAINED, new).reached
    }),
    // the first, whose id is not new, is not walked from
    (
        "an id given to one a task on a loop waits for: reached",
        |n| {
            let loops =
                "A id:a dep:a dep:b/k dep:t0\nB id:b/k dep:b/k\nC dep:m\n";
            let new = |env: &Env<'_>| id(env, &target("2"), None);
            beside(loops, n, CHAINED, new).reached
        },
    ),
    ("del of one two tasks on loops wait for: entered", |n| {
        let gone = target("2");
        let del = |env: &Env<'_>| del(env, &gone, ClaimOpts::default());
        let loops = format!("{LOOPED}E id:e dep:e dep:b dep:t0\n");
        beside(&loops, n, CHAINED, del).entered
    }),
    // where no line names an id in vain, none is walked from
    ("an id given on a loop, none in vain: reached", |n| {
        none_in_vain(n, "C", |env| id(env, &target("1"), None))
    }),
    (
        "ids given, none in vain, the first draw taken: reached",
        |n| {
            let taken = format!("C id:{}", seeded(b"a/k")(4));
            none_in_vain(n, &taken, |env| id(env, &target("1,2"), None))
        },
    ),
    ("typed ids given, none in vain: reached", |n| {
        none_in_vain(n, "C", adding(&["A id:o", "B id:p"], true))
    }),
    ("two tasks depending on plain ones: entered", |n| {
        plain_depended_on(n).entered
    }),
    ("one task depending on the end of a chain: entered", |n| {
        chain_depended_on_once(n).entered
    }),
    ("a dep refused before a chain: reached", |n| {
        refused_on_a_fan(n).reached
    }),
    (
        "blockers named to an agent: calls past a person's",
        blockers_named_to_an_agent,
    ),
    ("lines no message says: calls", lines_no_message_says),
    (
        "tasks referred to: calls past one for each id",
        tasks_referred_to,
    ),
    (
        "the undo record of tasks sharing an id: looked for each",
        |n| {
            let looked =
                |recorded| shared_ids_deleted(n, &["a"], recorded).looked;
            (looked(true) - looked(false)) / n
        },
    ),
    (
        "open tasks with an id of their own reopened: looked for each",
        |n| {
            let open = |i| format!("A id:t{i}\n");
            let looked = |refs: &str| {
                reopened(n, open, |_| "x B\n".into(), refs).looked
            };
            (looked(&nrs(1..=n)) - looked("1")) / (n - 1)
        },
    ),
    (
        "a done line reopened beside open ones of other words: compared",
        |n| {
            let open = |i| format!("B{i} id:k\n");
            let done = |i| match i {
                1 => "x 2026-09-28 A id:k\n".into(),
                _ => "x B\n".into(),
            };
            reopened(n, open, done, "done:1").compared
        },
    ),
    (
        "a task archived beside records of other days: hashed",
        |n| {
            HASHED.set(0);
            archived(n, 1, 1);
            HASHED.get()
        },
    ),
    ("lines reopened behind twins among the first: hashed", |n| {
        let shut = |i| match i {
            ..4 => format!("x 2026-09-28 B{i} id:k\n"),
            _ => "x 2026-09-28 A id:k\n".into(),
        };
        let done = |_| "x 2026-09-28 A id:k t:1\n".into();
        HASHED.set(0);
        reopened(n, shut, done, &nrs(4..=n));
        HASHED.get()
    }),
    ("halves of days ten years apart restored: hashed", |n| {
        let line = |i| format!("x {}-09-28 A id:k\n", 1900 + i);
        let done: String = (1..=n).map(line).collect();
        let todo: String = (1..=n).rev().map(line).collect();
        HASHED.set(0);
        restored(n, &todo, &done);
        HASHED.get()
    }),
    ("halves with starts of their own restored: hashed", |n| {
        let line = |i| {
            format!("A started:2026-09-27T{:02}{:02}Z id:k\n", i / 60, i % 60)
        };
        let todo: String = (1..=n).rev().map(line).collect();
        let done = (1..=n).map(|i| format!("x 2026-09-28 {}", line(i)));
        HASHED.set(0);
        restored(n, &todo, &done.collect::<String>());
        HASHED.get()
    }),
    // Those open lines have the length and the date of the bytes of the done
    // ones, which are asked for only of a line with no mark.
    (
        "lines restored beside others of their length: hashed",
        |n| {
            let done = |i| {
                let at = format!("{:02}{:02}Z", i / 60, i % 60);
                format!("x 2026-09-28 B started:2026-09-27T{at} id:k\n")
            };
            let open = format!("A 2026-09-28 {} id:k\n", "B".repeat(26));
            HASHED.set(0);
            let done = (1..=n).map(done).collect::<String>();
            restored(n, &open.repeat(n), &done);
            HASHED.get()
        },
    ),
    (
        "lines reopened beside open lines of their id: asked unfiled",
        |n| {
            let open = |i| format!("2026-09-01 A{i} id:k\n");
            let done = |i| format!("x 2026-09-28 2026-08-01 A{i} id:k\n");
            let refs = nrs(1..=n).replace(',', ",done:");
            UNFILED.set(0);
            reopened(n, open, done, &format!("done:{refs}"));
            UNFILED.get()
        },
    ),
    ("a line of many owners reopened: facts asked", |n| {
        let done = |i| match i {
            1 => "x 2026-09-28 A wontdo:true".into(),
            _ => format!(" owner:b{i}"),
        };
        reopened(n, |_| String::new(), done, "done:1").asked
    }),
    (
        "lines without a tag it decides reopened: facts asked",
        |n| {
            let done = |i| format!("x 2026-09-28 B{i} pri:B\n");
            let refs = nrs(1..=n).replace(',', ",done:");
            reopened(n, |_| String::new(), done, &format!("done:{refs}")).asked
        },
    ),
];

/// Four times the lines cost about four times the work, not sixteen; and a
/// search of classes enters what the links reach, not the list. Building
/// the list is not counted.
#[test]
fn one_id_on_many_lines_costs_each_line_the_same() {
    for &(at, size) in GROWTH_ROWS {
        grows_linearly(at, size);
    }
    for &(at, size) in FLAT_ROWS {
        assert_eq!(size(25), size(100), "{at}");
    }
    for &(at, size) in LINEAR_ROWS {
        let (small, large) = (size(25), size(100));
        assert!(large < 5 * small, "{at}: {small}, then {large}");
    }
    // a half with no twin leaves none, so no line is read for that; and the
    // room a hint has ends in this range: no id reads more, on any lines
    let most = (30..50).map(refused_beside_twins).max();
    let (one, read) = (refused_beside_twins(1), refused_beside_twins(3000));
    assert_eq!(
        (one, Some(read) <= most),
        (5, true),
        "past the room {read}, within it {most:?}"
    );
    let one = refused_among_shared_ids(100).looked;
    assert!(one < 100, "one refused line looks at its own id, not {one}");
    // many ask of every line in one go, one walks its own id, and the first
    // lines tell of an id of one day
    for (step, days, most) in [(2, 100, 600), (100, 100, 450), (2, 1, 300)] {
        let looked = refused_on_halves(100, step, days).looked;
        assert!(looked < most, "halves, each {step}th of {days}: {looked}");
    }
}

/// The walks that ask which tasks were on a loop stop once they cost 160
/// tasks reached for each of the list and 64 for each link, so a small list
/// shows nothing: twice the lines cost twice as much, and the links gone over
/// grow as those of the list do, also where each task has many.
#[test]
fn many_tasks_asked_for_their_loops_cost_each_the_same() {
    for (every, n, links) in [(false, 600, 2), (true, 220, 4)] {
        let [small, large] =
            [n, 2 * n].map(|n| loops_through_a_chain(n, every));
        for (what, small, large, times) in [
            ("reached", small.reached, large.reached, 2),
            ("entered", small.entered, large.entered, 2),
            ("crossed", small.crossed, large.crossed, links),
        ] {
            assert!(
                large < (times + 1) * small,
                "every later one: {every}: {small} {what}, then {large}"
            );
        }
    }
}

/// The rows each pass over a file visits, for a write of ten tasks with ids
/// and a done file of two: the passes over every row of both files (those
/// that look for what was edited, for the ids that are gone) and over the
/// written order (the one that looks for a task already there) are each
/// counted, so a pass cannot grow unseen.
#[test]
fn the_passes_over_a_file_are_counted_row_by_row() {
    assert_eq!(scans("", adding(&["N"], false)), (true, 91), "add");
    let if_absent = scans("", adding(&["N"], true));
    assert_eq!(if_absent, (true, 101), "add if absent");
    // the first ask stops at the row it finds
    let found = scans("", adding(&["T0"], true));
    assert_eq!(found, (true, 63), "add if absent, found at once");
    // one walk answers whether each new id is taken
    let ids = scans("", adding(&["N id:n", "M id:m"], false));
    assert_eq!(ids, (true, 100), "add two with ids");
    // and names the line that holds it
    let taken = scans("", adding(&["N id:t3"], false));
    assert_eq!(taken, (false, 86), "add onto a taken id");
    let twin = scans("x 2026-09-28 B id:t3\n", |env| {
        archive_named(env, &target("1"))
    });
    assert_eq!(twin, (false, 42), "archive a twin");
    // the twin of an id that only one line holds is not looked for
    let dir = ten("W dep:u\nU id:u\n");
    let looked = counted(|| {
        del(&dir.env(), &target("3,4,5"), ClaimOpts::default()).expect("del");
    })
    .looked;
    assert_eq!(looked, 36, "del of three beside a link");
    // an open half is not the whole one: its id is not looked up for that
    let open = ["A id:a\nA t:1 id:a\n", "B id:b\nB t:1 id:b\n"].concat();
    let done = "x 2026-09-28 A id:a\nx 2026-09-28 B id:b\n";
    let looked = restored(2, &open, done).looked;
    assert_eq!(looked, 100, "restore of two onto open halves");
    let del = scans("", |env| del(env, &target("3"), ClaimOpts::default()));
    assert_eq!(del, (true, 64), "del");
}

/// The words a `dep` or `undep` of the first task on a few or many counts:
/// the lines lexed, and the links compared, a few one by one and many in a
/// set, so that each way of comparing is seen when the other runs instead.
#[test]
fn a_dep_on_few_compares_links_one_by_one() {
    let dir = ten("");
    let words = counted(|| {
        dep(&dir.env(), &target("1"), &target("2,3"), None).expect("dep");
    })
    .words;
    assert_eq!(words, 24, "dep 1 on 2,3");
    // and with the one it waited for as read
    let dir = ten("W dep:t0\n");
    let words = counted(|| {
        dep(&dir.env(), &target("1"), &target("3,4"), None).expect("dep");
    })
    .words;
    assert_eq!(words, 31, "dep 1, waiting for 2, on 3,4");
    // a few are cut from the line one by one
    crate::todotxt::CUT.set(0);
    let words = counted(|| {
        undep(&dir.env(), &target("1"), &target("2,3")).expect("undep");
    })
    .words;
    let cuts = crate::todotxt::CUT.get();
    assert_eq!((words, cuts), (25, 2), "undep 1 on 2,3");
    // many links are each looked up in a set: one by one, each `dep:` of
    // the hundred would be compared with the hundred
    let many = waiting_on_many(100, true).words;
    assert_eq!(many, 791, "dep 1 on a hundred");
    assert_eq!(redep_on_many(100).words, 918, "dep 1 on its hundred again");
    let more = on_many(100, |env, task, _| append(env, task, "dep:p0"));
    assert_eq!(more.words, 611, "a dep: appended to a hundred");
    // links that an edit leaves as they were are not compared by name
    let dir = ten("W dep:t0\n");
    let words = counted(|| {
        append(&dir.env(), &target("1"), "more").expect("append");
    })
    .words;
    assert_eq!(words, 6, "a word appended to one that waits");
    // an added line has no dep to compare with the task it was read as
    let dir = ten("");
    let add = adding(&["N", "M"], false);
    let words = counted(|| drop(add(&dir.env()))).words;
    assert_eq!(words, 26, "add two");
}

/// Ten tasks with ids after `first`, and a done file of two.
fn ten(first: &str) -> Dir {
    let todo = (0..10)
        .fold(first.to_owned(), |all, i| all + &format!("T{i} id:t{i}\n"));
    folder(todo, Some("x 2026-09-01 D\nx 2026-09-01 E\n"))
}

/// Whether `run` writes, and the rows its passes visit, on `ten(first)`.
fn scans(
    first: &str,
    run: impl FnOnce(&Env<'_>) -> Result<Outcome>,
) -> (bool, usize) {
    let dir = ten(first);
    let mut ok = false;
    let n = counted(|| ok = run(&dir.env()).is_ok()).scanned;
    (ok, n)
}

fn adding(
    texts: &[&str],
    if_absent: bool,
) -> impl Fn(&Env<'_>) -> Result<Outcome> {
    let params = AddParams {
        texts: texts.iter().map(|&text| text.into()).collect(),
        if_absent,
        ..AddParams::default()
    };
    move |env| add(env, &params)
}

use super::{
    Actor, ClaimOpts, DoOpts, Env, Outcome, PriPair, Toggle, append, del,
    del_term, due, edit, finish, parse_refs, prepare_edit, prepend, pri,
    reopen, replace, restore, start, tag,
    test_util::{Dir, folder, follow, parts, said, snapshot},
    untag,
};
use crate::{
    errs::{self, Code, Result},
    list::{Snapshot, TaskId},
    todotxt::Priority,
};

const STAMP: &str =
    "the text would start with a stamp-like word; reword it first";

#[derive(Clone, Copy)]
enum Op {
    Wontdo(Toggle),
    WontdoTakeover,
    Do,
    Due,
    Pri,
    Start,
    Del,
    Reopen,
    Restore,
    Tag,
    Untag,
    Append(&'static str),
    Prepend(&'static str),
    Replace(&'static str),
    DelTerm(&'static str),
    Edit(&'static str),
}

fn call(env: &Env<'_>, dir: &Dir, refs: &str, op: Op) -> Result<Outcome> {
    let targets = parse_refs(refs)?;
    let claim = ClaimOpts::default();
    let word = ["wontdo:true".to_owned()];
    let decide = |archive| DoOpts {
        archive,
        wontdo: true,
        ..DoOpts::default()
    };
    match op {
        Op::Wontdo(archive) => finish(env, &targets, decide(archive)),
        Op::WontdoTakeover => finish(
            env,
            &targets,
            DoOpts {
                claim: ClaimOpts { takeover: true },
                ..decide(Toggle::Config)
            },
        ),
        Op::Do => finish(env, &targets, DoOpts::default()),
        Op::Due => due(env, &targets, "2026-10-02"),
        Op::Pri => {
            let priority = Some(Priority::A);
            let pair = |target| PriPair { target, priority };
            pri(env, &targets.into_iter().map(pair).collect::<Vec<_>>())
        }
        Op::Start => start(env, &targets, claim),
        Op::Del => del(env, &targets, claim),
        Op::Reopen => reopen(env, &targets, claim),
        Op::Restore => restore(env, &targets, claim),
        Op::Tag => tag(env, &targets, &word),
        Op::Untag => untag(env, &targets, &word),
        Op::Append(text) => append(env, &targets, text),
        Op::Prepend(text) => prepend(env, &targets, text),
        Op::Replace(text) => replace(env, &targets, text, claim),
        Op::DelTerm(term) => {
            del_term(env, &targets, term, ClaimOpts::default())
        }
        Op::Edit(text) => {
            let snap = snapshot(dir, dir.todo().as_bytes(), b"");
            let target = targets.first().ok_or_else(super::tx::gone)?;
            let plan = prepare_edit(&snap, &env.actor, target, claim)?;
            edit(env, &plan, text.as_bytes(), claim)
        }
    }
}

/// One call. `todo` and `done` are what the files hold before it, `want`
/// and `want_done` after it.
struct Case {
    name: &'static str,
    actor: &'static str,
    todo: &'static str,
    done: &'static str,
    refs: &'static str,
    op: Op,
    auto_archive: bool,
    /// The passed copy and its open twin read the same after the call, so
    /// the first lines of the targets are the ones passed over.
    twin: bool,
    want: &'static str,
    want_done: &'static str,
    msgs: &'static [&'static str],
    /// The message and hint of the `wrong_state` the call ends in.
    refused: Option<(&'static str, &'static str)>,
}

const BASE: Case = Case {
    name: "",
    actor: "",
    todo: "",
    done: "",
    refs: "1",
    op: Op::Wontdo(Toggle::Config),
    auto_archive: false,
    twin: false,
    want: "",
    want_done: "",
    msgs: &[],
    refused: None,
};

/// The tasks passed over leave both lists, and their messages: those the
/// call left as they were, and no other.
fn passes_leave(got: &mut Outcome, case: &Case) {
    let line = |snap: &Snapshot, id| {
        snap.task(id).map(|t| snap.line(t).raw().to_vec())
    };
    let (before, tasks) = (got.before().to_vec(), got.tasks().to_vec());
    let passed = |m: &&&str| m.contains(" already ");
    let count = case.msgs.iter().filter(passed).count();
    let mut gone: Vec<bool> = (before.iter().zip(&tasks))
        .map(|(&b, &t)| line(got.read(), b) == line(got.after(), t))
        .collect();
    let twice = (1..tasks.len()).any(|i| tasks[..i].contains(&tasks[i]));
    assert_eq!(twice, case.twin, "{}: a line is given twice", case.name);
    if case.twin {
        gone = (0..before.len()).map(|i| i < count).collect();
    }
    let left = |ids: &[TaskId]| -> Vec<TaskId> {
        let at = |i: usize| gone.get(i) != Some(&true);
        (ids.iter().enumerate())
            .filter_map(|(i, id)| at(i).then_some(*id))
            .collect()
    };
    let name = case.name;
    assert_eq!(got.take_passes().len(), count, "{name}");
    assert_eq!(got.before(), left(&before), "{name}");
    assert_eq!(got.tasks(), left(&tasks), "{name}");
    let kept = case.msgs.iter().filter(|m| !m.contains(" already "));
    let kept: Vec<_> = kept.copied().collect();
    assert_eq!(got.messages(), said(&kept), "{name}");
    // What each task said starts a stretch of the messages; a task passed
    // over has none left.
    let (heads, len) = (got.heads(), kept.len());
    let stretches = (0..heads.len())
        .filter(|&i| heads[i] < heads.get(i + 1).map_or(len, |&next| next));
    assert_eq!(
        stretches.count(),
        len.min(got.before().len()),
        "{name}: {heads:?}"
    );
    // What it reports are the lines that remain, not the ones it took out.
    let lines = got.messages();
    for at in got.reports() {
        let text = String::from_utf8_lossy(&lines[*at]);
        assert!(!text.contains(" already "), "{name}: {text}");
    }
}

fn check(case: &Case) {
    let mut dir = folder(case.todo, Some(case.done));
    dir.config.auto_archive = case.auto_archive;
    let mut env = dir.env();
    env.actor = Actor::named(case.actor).expect("actor");
    let got = call(&env, &dir, case.refs, case.op);
    let name = case.name;
    if let Some((message, hint)) = case.refused {
        let err = got.expect_err(name);
        assert_eq!(parts(&err), (Code::WrongState, message, hint), "{name}");
        assert_eq!(dir.todo(), case.todo, "{name}");
        assert_eq!(dir.done(), case.done, "{name}");
        follow(&env, hint);
        return;
    }
    let mut got = got.expect(name);
    assert_eq!(got.messages(), said(case.msgs), "{name}");
    // The count may come before the passes are taken out, as after.
    let mut other = folder(case.todo, Some(case.done));
    other.config.auto_archive = case.auto_archive;
    let mut env = other.env();
    env.actor = Actor::named(case.actor).expect("actor");
    let mut again = call(&env, &other, case.refs, case.op).expect(name);
    again.count(errs::Count::Yanked(9));
    again.take_passes();
    let n = said(&["yanked 9 tasks"]);
    assert_eq!(again.messages().first(), n.first(), "{name}");
    assert!(again.reports().iter().all(|at| *at == 0), "{name}");
    passes_leave(&mut got, case);
    assert_eq!(dir.todo(), case.want, "{name}");
    assert_eq!(dir.done(), case.want_done, "{name}");
}

const DECIDING: &[Case] = &[
    Case {
        name: "the mark, the date and the tag, and no ended: if never started",
        todo: "(A) 2026-09-20 A +w\nB\n",
        want: "x 2026-09-29 2026-09-20 A +w wontdo:true pri:A\nB\n",
        msgs: &["1 won't do: A"],
        ..BASE
    },
    Case {
        name: "a started task gets ended: and keeps started:",
        todo: "A started:2026-09-29T0800Z\n",
        want: "x 2026-09-29 A started:2026-09-29T0800Z wontdo:true \
               ended:2026-09-29T0900Z\n",
        msgs: &["1 won't do: A"],
        ..BASE
    },
    Case {
        name: "another actor's claim is dropped and named",
        todo: "A started:2026-09-29T0800Z owner:agent1\n",
        want: "x 2026-09-29 A started:2026-09-29T0800Z wontdo:true \
               ended:2026-09-29T0900Z\n",
        msgs: &["1 won't do: A", "1 was claimed by agent1"],
        ..BASE
    },
    Case {
        name: "a text that is one date word is dated",
        todo: "2026-01-01\n",
        want: "x 2026-09-29 2026-09-29 2026-01-01 wontdo:true\n",
        msgs: &["1 won't do: 2026-01-01"],
        ..BASE
    },
    Case {
        name: "a comma list",
        todo: "A\nB\nC\n",
        refs: "1,3",
        want: "x 2026-09-29 A wontdo:true\nB\nx 2026-09-29 C wontdo:true\n",
        msgs: &["1 won't do: A", "3 won't do: C"],
        ..BASE
    },
    Case {
        name: "a blocked task is a fair thing to decide against",
        todo: "A id:a\nB dep:a\n",
        refs: "2",
        want: "A id:a\nx 2026-09-29 B dep:a wontdo:true\n",
        msgs: &["2 won't do: B"],
        ..BASE
    },
    Case {
        name: "nothing is said about the dependents it unblocks",
        todo: "A id:a\nB dep:a\n",
        want: "x 2026-09-29 A wontdo:true id:a\nB dep:a\n",
        msgs: &["1 won't do: A"],
        ..BASE
    },
    Case {
        name: "the series ends",
        todo: "A rec:1w due:2026-09-29\nB\n",
        want: "x 2026-09-29 A rec:1w due:2026-09-29 wontdo:true\nB\n",
        msgs: &["1 won't do: A", "1 has rec:; the series ended"],
        ..BASE
    },
    Case {
        name: "a bad rec: says what it always said",
        todo: "A rec:soon\n",
        want: "x 2026-09-29 A rec:soon wontdo:true\n",
        msgs: &[
            "1 won't do: A",
            "1 has a bad rec: value; no next occurrence",
        ],
        ..BASE
    },
    Case {
        name: "an open line that has the tag gets no second one",
        todo: "A wontdo:true\n",
        want: "x 2026-09-29 A wontdo:true\n",
        msgs: &["1 won't do: A"],
        ..BASE
    },
    Case {
        name: "the first wontdo: counts: a false one gives way to the tag",
        todo: "A wontdo:false B wontdo:maybe C wontdo:true\n",
        want: "x 2026-09-29 A wontdo:true B wontdo:maybe C wontdo:true\n",
        msgs: &["1 won't do: A B C"],
        ..BASE
    },
    Case {
        name: "do keeps the tag on the line",
        op: Op::Do,
        todo: "A wontdo:true\n",
        want: "x 2026-09-29 A wontdo:true\n",
        msgs: &["1 done: A"],
        ..BASE
    },
    Case {
        name: "do on a line with rec: and the tag ends the series",
        op: Op::Do,
        todo: "A rec:1w wontdo:true\nB\n",
        want: "x 2026-09-29 A rec:1w wontdo:true\nB\n",
        msgs: &["1 done: A", "1 has rec:; the series ended"],
        ..BASE
    },
    Case {
        name: "do of a line without the tag is as it was",
        op: Op::Do,
        todo: "A wontdo:false rec:1w due:2026-09-29\n",
        want: "x 2026-09-29 A wontdo:false rec:1w due:2026-09-29\n\
               2026-09-29 A wontdo:false rec:1w due:2026-10-06 id:aaaa\n",
        msgs: &["1 done: A", "2 next: A (due 2026-10-06)"],
        ..BASE
    },
];

const ALREADY: &[Case] = &[
    Case {
        name: "again is a no-op",
        todo: "x 2026-09-28 A wontdo:true\n",
        want: "x 2026-09-28 A wontdo:true\n",
        msgs: &["1 is already won't do"],
        ..BASE
    },
    Case {
        name: "a plain done task of the todo file names reopen",
        todo: "x\n\nx 2026-09-28 A\n",
        refs: "3",
        want: "x\n\nx 2026-09-28 A\n",
        msgs: &["3 is already done; use lsty reopen 3 first"],
        ..BASE
    },
    Case {
        name: "a plain done task of the done file is a no-op",
        done: "\n\nx 2026-09-28 A\n",
        refs: "done:3",
        want_done: "\n\nx 2026-09-28 A\n",
        msgs: &["done:3 is already done; use lsty reopen done:3 first"],
        ..BASE
    },
    Case {
        name: "due passes a finished task over and dates the open one",
        todo: "x 2026-09-28 A\nB\nx 2026-09-28 C wontdo:true\nD\n",
        refs: "1,2,3,4",
        op: Op::Due,
        want: "x 2026-09-28 A\nB due:2026-10-02\n\
               x 2026-09-28 C wontdo:true\nD due:2026-10-02\n",
        msgs: &[
            "1 is already done",
            "2 due 2026-10-02",
            "3 is already won't do; use lsty reopen 3 first",
            "4 due 2026-10-02",
        ],
        ..BASE
    },
    Case {
        name: "the route takes the reference as given",
        todo: "x 2026-09-28 A id:a\n",
        refs: "id:a",
        want: "x 2026-09-28 A id:a\n",
        msgs: &["a is already done; use lsty reopen id:a first"],
        ..BASE
    },
    Case {
        name: "the route in the done file with an id",
        done: "x 2026-09-28 A id:a\n",
        refs: "id:a",
        want_done: "x 2026-09-28 A id:a\n",
        msgs: &["a is already done; use lsty reopen id:a first"],
        ..BASE
    },
    Case {
        name: "do calls a won't do task won't do",
        op: Op::Do,
        todo: "x 2026-09-28 A wontdo:true\n",
        want: "x 2026-09-28 A wontdo:true\n",
        msgs: &["1 is already won't do; use lsty reopen 1 first"],
        ..BASE
    },
];

const DONE_FILE: &[Case] = &[
    Case {
        name: "a copy passed over keeps its place when its open twin goes over it",
        todo: "A id:a\n",
        done: "x 2026-09-29 A id:a\n",
        refs: "done:1,1",
        op: Op::Do,
        auto_archive: true,
        twin: true,
        want: "\n",
        want_done: "x 2026-09-29 A id:a\n",
        msgs: &[
            "done:1 is already done",
            "1 done: A",
            "archived to done.txt as done:1",
            "finished an interrupted move of id:a",
        ],
        ..BASE
    },
    Case {
        name: "a won't do copy that do then goes over is not said to be so",
        todo: "A id:a\nB\n",
        done: "x 2026-09-29 A wontdo:true id:a\nx 2026-09-28 C\n",
        refs: "done:1,done:2,1,2",
        op: Op::Do,
        auto_archive: true,
        want: "\n\n",
        want_done: "x 2026-09-29 A id:a\nx 2026-09-28 C\nx 2026-09-29 B\n",
        msgs: &[
            "done:2 is already done",
            "1 done: A",
            "archived to done.txt as done:1",
            "finished an interrupted move of id:a",
            "2 done: B",
            "archived to done.txt as done:3",
        ],
        ..BASE
    },
    Case {
        name: "a won't do copy named after its open twin is said once",
        todo: "A id:a\n",
        done: "x 2026-09-29 A wontdo:true id:a\n",
        refs: "1,done:1",
        op: Op::Do,
        auto_archive: true,
        want: "\n",
        want_done: "x 2026-09-29 A id:a\n",
        msgs: &[
            "1 done: A",
            "archived to done.txt as done:1",
            "finished an interrupted move of id:a",
        ],
        ..BASE
    },
    Case {
        name: "a done copy that wontdo then goes over is not said to be so",
        todo: "A id:a\n",
        done: "x 2026-09-29 A id:a\n",
        refs: "done:1,1",
        auto_archive: true,
        want: "\n",
        want_done: "x 2026-09-29 A wontdo:true id:a\n",
        msgs: &[
            "1 won't do: A",
            "archived to done.txt as done:1",
            "finished an interrupted move of id:a",
        ],
        ..BASE
    },
    Case {
        name: "an open line of the done file is completed",
        done: "A\n",
        refs: "done:1",
        want_done: "x 2026-09-29 A wontdo:true\n",
        msgs: &["done:1 won't do: A"],
        ..BASE
    },
    Case {
        name: "an open line of the done file with rec: makes no next",
        todo: "B\n",
        done: "A rec:1w\n",
        refs: "1,done:1",
        auto_archive: true,
        want: "\n",
        want_done: "x 2026-09-29 A rec:1w wontdo:true\n\
                    x 2026-09-29 B wontdo:true\n",
        msgs: &[
            "1 won't do: B",
            "archived to done.txt as done:2",
            "done:1 won't do: A",
            "done:1 has rec:; the series ended",
        ],
        ..BASE
    },
    Case {
        name: "do of a line of the done file with rec: and the tag makes no next",
        op: Op::Do,
        todo: "B\n",
        done: "A rec:1w wontdo:true\n",
        refs: "1,done:1",
        auto_archive: true,
        want: "\n",
        want_done: "x 2026-09-29 A rec:1w wontdo:true\nx 2026-09-29 B\n",
        msgs: &[
            "1 done: B",
            "archived to done.txt as done:2",
            "done:1 done: A",
            "done:1 has rec:; the series ended",
        ],
        ..BASE
    },
    Case {
        name: "auto_archive moves the line",
        todo: "A\nB\n",
        auto_archive: true,
        want: "\nB\n",
        want_done: "x 2026-09-29 A wontdo:true\n",
        msgs: &["1 won't do: A", "archived to done.txt as done:1"],
        ..BASE
    },
    Case {
        name: "--no-archive beats auto_archive",
        todo: "A\n",
        op: Op::Wontdo(Toggle::Off),
        auto_archive: true,
        want: "x 2026-09-29 A wontdo:true\n",
        msgs: &["1 won't do: A"],
        ..BASE
    },
    Case {
        name: "--archive beats no auto_archive",
        todo: "A\n",
        op: Op::Wontdo(Toggle::On),
        want: "\n",
        want_done: "x 2026-09-29 A wontdo:true\n",
        msgs: &["1 won't do: A", "archived to done.txt as done:1"],
        ..BASE
    },
];

const REOPENING: &[Case] = &[
    Case {
        name: "reopen removes the tag",
        op: Op::Reopen,
        todo: "x 2026-09-28 A rec:1w wontdo:true pri:A\n",
        want: "(A) A rec:1w\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "reopen of a task the first wontdo: says is done keeps both",
        op: Op::Reopen,
        todo: "x 2026-09-28 A wontdo:false wontdo:true\n",
        want: "A wontdo:false wontdo:true\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "restore removes the tag",
        op: Op::Restore,
        done: "x 2026-09-28 A wontdo:true\n",
        refs: "done:1",
        want: "A\n",
        want_done: "\n",
        msgs: &["done:1 reopened as 1"],
        ..BASE
    },
    Case {
        name: "restore of a line without the mark removes the tag",
        op: Op::Restore,
        done: "A wontdo:true\n",
        refs: "done:1",
        want: "A\n",
        want_done: "\n",
        msgs: &["done:1 reopened as 1"],
        ..BASE
    },
    Case {
        name: "a human takes back an agent's decision on a task never started",
        op: Op::Reopen,
        todo: "x 2026-09-28 A owner:agent1 wontdo:true\n",
        want: "A\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "reopen takes an owner off and dates the text it held off",
        op: Op::Reopen,
        todo: "x 2026-09-28 owner:bob wontdo:true 2026-01-01 A\n",
        want: "2026-09-29 2026-01-01 A\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "reopen anchors a text that starts like a priority",
        op: Op::Reopen,
        todo: "x 2026-09-28 (B) Fix\n",
        want: "2026-09-29 (B) Fix\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "reopen anchors a text that would start with a stamp",
        op: Op::Reopen,
        todo: "x 2026-09-28 wontdo:true 2026-01-01 A\n",
        want: "2026-09-29 2026-01-01 A\n",
        msgs: &["1 reopened"],
        ..BASE
    },
    Case {
        name: "restore gives a lone x no date",
        op: Op::Restore,
        done: "x 2026-09-28 x wontdo:true\n",
        refs: "done:1",
        want: "x\n",
        want_done: "\n",
        msgs: &["done:1 reopened as 1"],
        ..BASE
    },
    Case {
        name: "restore anchors a text that would start with a stamp",
        op: Op::Restore,
        done: "x 2026-09-28 wontdo:true 2026-01-01 A\n",
        refs: "done:1",
        want: "2026-09-29 2026-01-01 A\n",
        want_done: "\n",
        msgs: &["done:1 reopened as 1"],
        ..BASE
    },
    Case {
        name: "untag gives the same refusal",
        op: Op::Untag,
        todo: "wontdo:true 2026-01-01 A\n",
        refused: Some(("1: a text edit can't change a stamp", STAMP)),
        ..BASE
    },
    Case {
        name: "an id on a todo file line too keeps no done line from reopen",
        op: Op::Prepend("x"),
        todo: "B id:a\n",
        done: "x 2026-09-28 A id:a\n",
        refs: "done:1",
        refused: Some(("done:1 is archived", "use lsty reopen done:1 first")),
        ..BASE
    },
    Case {
        name: "a record of another day keeps no stopped move from reopen",
        op: Op::Prepend("x"),
        todo: "x 2026-09-26 A id:a\nx 2026-09-28 A id:a\n",
        done: "x 2026-09-27 A id:a\nx 2026-09-28 A id:a\n",
        refs: "done:2",
        refused: Some(("done:2 is archived", "use lsty reopen done:2 first")),
        ..BASE
    },
    Case {
        name: "the record itself has no half and is kept from it",
        op: Op::Prepend("x"),
        todo: "x 2026-09-28 A id:a\n",
        done: "x 2026-09-27 A id:a\nx 2026-09-28 A id:a\n",
        refs: "done:1",
        refused: Some(("done:1 is archived", "use lsty id done:1 first")),
        ..BASE
    },
    Case {
        name: "another text of its day is no half of a stopped move",
        op: Op::Prepend("x"),
        todo: "x 2026-09-28 B id:a\n",
        done: "x 2026-09-27 A id:a\nx 2026-09-28 A id:a\n",
        refs: "done:2",
        refused: Some(("done:2 is archived", "use lsty id done:2 first")),
        ..BASE
    },
    Case {
        name: "a line alone with its id there is reopened, whatever keeps another",
        op: Op::Prepend("x"),
        todo: "B id:a\n",
        done: "x 2026-09-28 A id:a\nx 2026-09-28 C id:b\n\
               x 2026-09-28 D id:b\n",
        refs: "done:1,done:2",
        refused: Some(("done:1 is archived", "use lsty reopen done:1 first")),
        ..BASE
    },
    Case {
        name: "two done file lines with an id, both named, are reopened",
        op: Op::Prepend("x"),
        done: "x 2026-09-28 A id:a\nx 2026-09-28 B id:a\n\
               x 2026-09-28 C\nx 2026-09-28 D\n",
        refs: "done:1,done:2",
        refused: Some((
            "done:1 is archived",
            "use lsty reopen done:1 done:2 first",
        )),
        ..BASE
    },
    Case {
        name: "a third line of their id keeps two named ones from reopen",
        op: Op::Prepend("x"),
        done: "x 2026-09-28 A id:a\nx 2026-09-28 B id:a\n\
               x 2026-09-28 C id:a\n",
        refs: "done:1,done:2",
        refused: Some(("done:1 is archived", "use lsty id done:1 first")),
        ..BASE
    },
    Case {
        name: "a third line of its day keeps a stopped move from reopen",
        op: Op::Prepend("x"),
        todo: "x 2026-09-28 A id:a\n",
        done: "x 2026-09-28 B id:a\nx 2026-09-28 A id:a\n",
        refs: "done:2",
        refused: Some(("done:2 is archived", "use lsty id done:2 first")),
        ..BASE
    },
    Case {
        name: "a line that stays there keeps three of its id from one reopen",
        op: Op::Prepend("x"),
        todo: "x 2026-09-28 A id:a\nx 2026-09-28 B id:a\n",
        done: "x 2026-09-28 A id:a\nx 2026-09-28 C id:a\n",
        refs: "1,2,done:1",
        refused: Some(("done:1 is archived", "use lsty id done:1 first")),
        ..BASE
    },
    Case {
        name: "two stopped moves of an id are finished by one reopen",
        op: Op::Prepend("x"),
        todo: "x 2026-09-28 A id:a\nx 2026-09-27 A id:a\nx 2026-09-26 A id:a\n",
        done: "x 2026-09-28 A id:a\nx 2026-09-27 A id:a\nx 2026-09-26 A id:a\n",
        refs: "done:1,done:2",
        refused: Some((
            "done:1 is archived",
            "use lsty reopen done:1 done:2 first",
        )),
        ..BASE
    },
    Case {
        name: "the same line twice in the done file is no stopped move",
        op: Op::Prepend("x"),
        done: "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\n",
        refs: "done:1",
        refused: Some(("done:1 is archived", "use lsty id done:1 first")),
        ..BASE
    },
    Case {
        name: "two done file lines with an id keep no todo file line from it",
        op: Op::Restore,
        todo: "x 2026-09-28 A id:a\n",
        done: "x 2026-09-28 B id:a\nx 2026-09-28 C id:a\n",
        refused: Some(("1 is not archived", "use lsty reopen 1")),
        ..BASE
    },
    Case {
        name: "a line of the tag alone would be empty",
        op: Op::Reopen,
        todo: "x 2026-09-28 wontdo:true\n",
        refused: Some(("1 would be empty", "use lsty del 1")),
        ..BASE
    },
    halves_row(
        "a todo file line goes first, or the done one would go over it",
        (Op::Prepend("x"), "done:2,1"),
        [HALF, TWICE],
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a todo file line typed first stays there",
        (Op::Prepend("x"), "1,done:2"),
        [HALF, TWICE],
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a tag of lines of both files",
        (Op::Tag, "done:2,1"),
        [HALF, TWICE],
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a priority of lines of both files",
        (Op::Pri, "done:2,1"),
        [HALF, TWICE],
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a tag of lines of both files, the todo file line first",
        (Op::Tag, "1,done:2"),
        [HALF, TWICE],
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a priority of lines of both files, the todo file line first",
        (Op::Pri, "1,done:2"),
        [HALF, TWICE],
        ("1 is done", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a recurring task in both files",
        (Op::Prepend("x"), "done:2,1"),
        WEEKLY,
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a recurring task in both files, the todo file line first",
        (Op::Prepend("x"), "1,done:2"),
        WEEKLY,
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "a line whose half is beside its like: the like takes a new id",
        (Op::Pri, "1"),
        [HALF, TWICE],
        ("1 is done", RENEW),
    ),
    halves_row(
        "a start of a line whose half is beside its like",
        (Op::Start, "1"),
        [HALF, TWICE],
        ("1 is done", RENEW),
    ),
    halves_row(
        "a restore of a line whose half is beside its like",
        (Op::Restore, "1"),
        [HALF, TWICE],
        ("1 is not archived", RENEW),
    ),
    halves_row(
        "a priority of a line whose half is beside its like and of another",
        (Op::Pri, "1,2"),
        [HALF_AND_B, TWICE],
        ("1 is done", RENEW),
    ),
    halves_row(
        "a start of another line and of one whose half is beside its like",
        (Op::Start, "2,1"),
        [HALF_AND_B, TWICE],
        ("2 is done", "use lsty reopen 2 first"),
    ),
    halves_row(
        "a restore of a line whose half is beside its like and of another",
        (Op::Restore, "1,2"),
        [HALF_AND_B, TWICE],
        ("1 is not archived", RENEW),
    ),
    Case {
        actor: AGENT,
        ..halves_row(
            "an agent's start of a line whose half is beside its like",
            (Op::Start, "1"),
            [HALF, TWICE],
            ("1 is done", RENEW),
        )
    },
    halves_row(
        "lines with no id beside a stopped move are named with it",
        (Op::Start, "1,2,done:2,done:3"),
        [HALF_AND_B, TWICE_AND_B],
        ("1 is done", "use lsty reopen 1 2 done:2 done:3 first"),
    ),
    halves_row(
        "a line named twice keeps its places",
        (Op::Tag, "1,done:2,1"),
        [HALF, TWICE_AND_B],
        ("done:2 is archived", "use lsty reopen 1 done:2 1 first"),
    ),
    halves_row(
        "a line named by its number and its id keeps both places",
        (Op::Start, "1,done:2,id:a"),
        [HALF, TWICE_AND_B],
        ("1 is done", "use lsty reopen 1 done:2 id:a first"),
    ),
    halves_row(
        "a start of halves, three of a day alike in four words",
        (Op::Start, "1,2,3,done:4"),
        [ALIKE_PRI, ALIKE],
        ("1 is done", "use lsty reopen 1 2 3 done:4 first"),
    ),
    halves_row(
        "a priority of halves, three of a day alike in four words",
        (Op::Pri, "1,2,3,done:4"),
        [ALIKE_PRI, ALIKE],
        ("1 is done", "use lsty reopen 1 2 3 done:4 first"),
    ),
    halves_row(
        "a line with no half before halves alike in four words",
        (Op::Start, "4,1,2,3"),
        [
            "x 2026-09-28 A B C D E pri:A id:a\n\
             x 2026-09-28 A B C D F pri:A id:a\n\
             x 2026-09-28 A B C D G pri:A id:a\nx 2026-09-28 Z id:a\n",
            ALIKE,
        ],
        ("4 is done", "use lsty reopen 4 1 2 3 first"),
    ),
    halves_row(
        "lines of both files that run as typed keep their order",
        (Op::Prepend("x"), "done:2,1"),
        [HALF, "x 2026-09-28 A id:a\nx 2026-09-27 A id:a\n"],
        ("done:2 is archived", "use lsty reopen done:2 1 first"),
    ),
    halves_row(
        "both lines of a stopped move are named beside a record of another day",
        (Op::Prepend("x"), "1,done:1"),
        [HALF, "x 2026-09-28 A id:a\nx 2026-09-27 A id:a\n"],
        ("done:1 is archived", "use lsty reopen 1 done:1 first"),
    ),
    halves_row(
        "a done line that goes over one not named leaves the order as typed",
        (Op::Prepend("x"), "done:2,2"),
        [TWICE, TWICE],
        ("done:2 is archived", "use lsty reopen done:2 2 first"),
    ),
    halves_row(
        "a done line typed after the todo one it would go over",
        (Op::Prepend("x"), "done:3,1,done:2"),
        [
            HALF,
            "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-28 B id:b\n",
        ],
        (
            "done:3 is archived",
            "use lsty reopen done:3 1 done:2 first",
        ),
    ),
    halves_row(
        "a done line goes over a todo one whose half goes back too",
        (Op::Prepend("x"), "done:2,done:1,1"),
        [HALF, TWICE],
        (
            "done:2 is archived",
            "use lsty reopen done:2 done:1 1 first",
        ),
    ),
    halves_row(
        "the second of two done lines goes over the one named",
        (Op::Prepend("x"), "done:2,done:3,2"),
        [
            TWICE,
            "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-28 A id:a\n",
        ],
        (
            "done:2 is archived",
            "use lsty reopen 2 done:2 done:3 first",
        ),
    ),
    halves_row(
        "one of another day takes the open line, the next the one named",
        (Op::Prepend("x"), "done:3,done:2,2"),
        [
            "A id:a\nx 2026-09-28 A id:a\n",
            "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-27 A id:a\n",
        ],
        (
            "done:3 is archived",
            "use lsty reopen 2 done:3 done:2 first",
        ),
    ),
    halves_row(
        "two todo file lines each take a half of theirs",
        (Op::Prepend("x"), "done:3,1,2"),
        [
            TWICE,
            "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 1 2 first"),
    ),
    halves_row(
        "a stopped move is whole beside records of two other days",
        (Op::Prepend("x"), "done:4,1"),
        [
            HALF,
            "x 2026-09-28 A id:a\nx 2026-09-27 A id:a\nx 2026-09-26 A id:a\n\
             x 2026-09-28 B id:b\n",
        ],
        ("done:4 is archived", "use lsty reopen done:4 1 first"),
    ),
    halves_row(
        "a half beside another line of its day is of no whole move",
        (Op::Prepend("x"), "done:3,1"),
        [
            HALF,
            "x 2026-09-28 A id:a\nx 2026-09-28 C id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 first"),
    ),
    halves_row(
        "a half that differs by a tag is of no whole move",
        (Op::Prepend("x"), "done:3,1"),
        [
            "x 2026-09-28 A pri:A id:a\n",
            "x 2026-09-28 A id:a\nx 2026-09-27 A id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 first"),
    ),
    halves_row(
        "a stopped move is whole beside a todo file line with no half",
        (Op::Prepend("x"), "done:3,1,2"),
        [
            "x 2026-09-28 A id:a\nx 2026-09-27 C id:a\n",
            "x 2026-09-28 A id:a\nx 2026-09-26 A id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 1 2 first"),
    ),
    halves_row(
        "a stopped move goes with a half of another day",
        (Op::Prepend("x"), "done:3,1,2"),
        [
            "x 2026-09-28 A id:a\nx 2026-09-27 C pri:A id:a\n",
            "x 2026-09-28 A id:a\nx 2026-09-27 C id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 1 2 first"),
    ),
    halves_row(
        "a done line named beside two that halves take",
        (Op::Prepend("x"), "done:1,2,3"),
        [
            "x 2026-09-28 A id:a\nx 2026-09-27 C pri:A id:a\n\
             x 2026-09-26 D pri:A id:a\n",
            "x 2026-09-28 A id:a\nx 2026-09-27 C id:a\nx 2026-09-26 D id:a\n",
        ],
        ("done:1 is archived", "use lsty reopen done:1 2 3 first"),
    ),
    halves_row(
        "a todo file line with no half takes none of two with its words",
        (Op::Prepend("x"), "done:3,1"),
        [
            "x 2026-09-28 A pri:A id:a\n",
            "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 1 first"),
    ),
    halves_row(
        "a todo file line a done one went over takes no other half",
        (Op::Prepend("x"), "done:2,1,2"),
        [
            "x 2026-09-28 A id:a\nx 2026-09-28 B id:b\n",
            "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-28 C id:b\n",
        ],
        ("done:2 is archived", "use lsty reopen 1 2 done:2 first"),
    ),
    halves_row(
        "a line of another day stays in the todo file",
        (Op::Prepend("x"), "1,done:2"),
        ["x 2026-09-28 A id:a\nx 2026-09-27 A id:a\n", TWICE],
        ("done:2 is archived", "use lsty reopen 1 done:2 first"),
    ),
    halves_row(
        "the half of a stopped move goes with it beside lines of another day",
        (Op::Prepend("x"), "1,done:2,done:3"),
        [
            "x 2026-09-27 A id:a\n",
            "x 2026-09-27 A id:a\nx 2026-09-28 A id:a\nx 2026-09-28 A id:a\n",
        ],
        (
            "done:2 is archived",
            "use lsty reopen 1 done:2 done:3 first",
        ),
    ),
    halves_row(
        "a half that stays in every order is not named with the line",
        (Op::Prepend("x"), "1,done:3"),
        [
            "x 2026-09-28 A id:a\nx 2026-09-27 A id:a\n",
            "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-27 A id:a\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 first"),
    ),
    halves_row(
        "an open line of the done file is a half too, whatever the day",
        (Op::Prepend("x"), "done:4,1,2"),
        [
            "x 2026-09-28 A id:a\nx 2026-09-27 C id:a\n",
            "A id:a\nx 2026-09-28 D id:a\nx 2026-09-28 E id:a\n\
             x 2026-09-28 B id:b\n",
        ],
        ("done:4 is archived", "use lsty reopen done:4 first"),
    ),
    halves_row(
        "an open line of the todo file takes none, its like in the done file",
        (Op::Prepend("x"), "done:3,1,2"),
        [
            "x 2026-09-28 A id:a\nC id:a\n",
            "x 2026-09-28 A id:a\nC id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:3 is archived", "use lsty reopen done:3 first"),
    ),
    halves_row(
        "a half whose priority is the first of two such words",
        (Op::Prepend("x"), "done:4,1,2"),
        [
            "x (B) 2026-09-28 (C) A id:a\nx 2026-09-28 D id:a\n",
            "x 2026-09-28 (B) (C) A id:a\nx 2026-09-28 E id:a\n\
             x 2026-09-28 F id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:4 is archived", "use lsty reopen done:4 first"),
    ),
    halves_row(
        "halves, two of a day alike in four words, others in three or a day off",
        (Op::Prepend("x"), "done:5,1,2,3,4"),
        [
            "x 2026-09-28 A B C D E pri:A id:a\n\
             x 2026-09-28 A B C D F pri:A id:a\n\
             x 2026-09-28 A B C G pri:A id:a\n\
             x 2026-09-27 A B C D H pri:A id:a\n",
            "x 2026-09-28 A B C D E id:a\nx 2026-09-28 A B C D F id:a\n\
             x 2026-09-28 A B C G id:a\nx 2026-09-27 A B C D H id:a\n\
             x 2026-09-28 B id:b\n",
        ],
        ("done:5 is archived", "use lsty reopen done:5 1 2 3 4 first"),
    ),
    halves_row(
        "halves of two ids, three of a day alike in four words",
        (Op::Prepend("x"), "done:5,1,2,3,4"),
        [
            "x 2026-09-28 A B C D E pri:A id:a\n\
             x 2026-09-28 A B C D F pri:A id:a\n\
             x 2026-09-28 A B C D E pri:A id:c\n\
             x 2026-09-27 A B C D F pri:A id:c\n",
            "x 2026-09-28 A B C D E id:a\nx 2026-09-28 A B C D F id:a\n\
             x 2026-09-28 A B C D E id:c\nx 2026-09-27 A B C D F id:c\n\
             x 2026-09-28 B id:b\n",
        ],
        ("done:5 is archived", "use lsty reopen done:5 1 2 3 4 first"),
    ),
    halves_row(
        "halves, three of a day alike in four words",
        (Op::Prepend("x"), "done:4,1,2,3"),
        [ALIKE_PRI, ALIKE],
        ("done:4 is archived", "use lsty reopen done:4 1 2 3 first"),
    ),
    halves_row(
        "halves that are the same line, in any order",
        (Op::Prepend("x"), "done:4,1,2,3"),
        [
            "x 2026-09-28 A B C D F id:a\nx 2026-09-28 A B C D E id:a\n\
             x 2026-09-28 A B C D G id:a\n",
            ALIKE,
        ],
        ("done:4 is archived", "use lsty reopen done:4 1 2 3 first"),
    ),
    halves_row(
        "a half among many lines of its day",
        (Op::Prepend("x"), "done:8,1,2"),
        [
            "x 2026-09-28 A pri:A id:a\nx 2026-09-27 C id:a\n",
            "x 2026-09-28 D id:a\nx 2026-09-28 E id:a\nx 2026-09-28 F id:a\n\
             x 2026-09-28 G id:a\nx 2026-09-28 H id:a\nx 2026-09-28 I id:a\n\
             x 2026-09-28 A id:a\nx 2026-09-28 B id:b\n",
        ],
        ("done:8 is archived", "use lsty reopen done:8 first"),
    ),
    halves_row(
        "a half before lines of an earlier day",
        (Op::Prepend("x"), "done:4,1,2"),
        [
            "x 2026-09-25 A pri:A id:a\nx 2026-09-20 C id:a\n",
            "x 2026-09-26 A id:a\nx 2026-09-25 A id:a\nx 2026-09-27 A id:a\n\
             x 2026-09-28 B id:b\n",
        ],
        ("done:4 is archived", "use lsty reopen done:4 first"),
    ),
];

const HALF: &str = "x 2026-09-28 A id:a\n";
const TWICE: &str = "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\n";
const HALF_AND_B: &str = "x 2026-09-28 A id:a\nx 2026-09-28 B\n";
const TWICE_AND_B: &str =
    "x 2026-09-28 A id:a\nx 2026-09-28 A id:a\nx 2026-09-28 B\n";
const RENEW: &str = "use lsty id done:2 --expect 'A' to give one a new id";
const WEEKLY: [&str; 2] = [
    "x 2026-09-28 A rec:1w id:a\n",
    "x 2026-09-28 A rec:1w id:a\nx 2026-09-28 A rec:1w id:a\n",
];
const ALIKE_PRI: &str = "x 2026-09-28 A B C D E pri:A id:a\n\
                         x 2026-09-28 A B C D F pri:A id:a\n\
                         x 2026-09-28 A B C D G pri:A id:a\n";
const ALIKE: &str = "x 2026-09-28 A B C D E id:a\nx 2026-09-28 A B C D F id:a\n\
                     x 2026-09-28 A B C D G id:a\nx 2026-09-28 B id:b\n";

/// A call refused for a line of the done file, where a line of each file
/// may be the half of another.
const fn halves_row(
    name: &'static str,
    (op, refs): (Op, &'static str),
    [todo, done]: [&'static str; 2],
    refused: (&'static str, &'static str),
) -> Case {
    Case {
        name,
        op,
        todo,
        done,
        refs,
        refused: Some(refused),
        ..BASE
    }
}

const AGENT: &str = "agent1";

/// An agent's call on the task `a`.
const fn agent_row(
    name: &'static str,
    op: Op,
    todo: &'static str,
    want: &'static str,
    msgs: &'static [&'static str],
) -> Case {
    Case {
        name,
        actor: AGENT,
        op,
        todo,
        refs: "id:a",
        want,
        msgs,
        ..BASE
    }
}

const TAGGED: &str = "x 2026-09-28 A b wontdo:true id:a\n";
const UNTAGGED: &str = "A id:a\n";
const DECIDED: &str = "x 2026-09-29 A owner:agent1 wontdo:true id:a\n";
const OTHERS: &str = "A started:2026-09-29T0800Z owner:agent2 id:a\n";

const AGENTS: &[Case] = &[
    Case {
        name: "an agent decides a task it never started",
        actor: AGENT,
        todo: UNTAGGED,
        refs: "id:a",
        want: "x 2026-09-29 A owner:agent1 wontdo:true id:a\n",
        msgs: &["a won't do: A"],
        ..BASE
    },
    Case {
        name: "an agent decides a blocked task",
        actor: AGENT,
        todo: "A id:a dep:b\nB id:b\n",
        refs: "id:a",
        want: "x 2026-09-29 A id:a dep:b owner:agent1 wontdo:true\nB id:b\n",
        msgs: &["a won't do: A"],
        ..BASE
    },
    Case {
        name: "an agent decides a task it holds",
        actor: AGENT,
        todo: "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        refs: "id:a",
        want: "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
               wontdo:true ended:2026-09-29T0900Z id:a\n",
        msgs: &["a won't do: A"],
        ..BASE
    },
    Case {
        name: "an agent takes another's claim over to decide",
        actor: AGENT,
        op: Op::WontdoTakeover,
        todo: OTHERS,
        refs: "id:a",
        want: "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
               wontdo:true ended:2026-09-29T0900Z id:a\n",
        msgs: &["a won't do: A", "a taken over from agent2"],
        ..BASE
    },
    Case {
        name: "an agent's retry is a no-op",
        actor: AGENT,
        todo: "x 2026-09-28 A wontdo:true id:a\n",
        refs: "id:a",
        want: "x 2026-09-28 A wontdo:true id:a\n",
        msgs: &["a is already won't do"],
        ..BASE
    },
    agent_row(
        "tag adds it",
        Op::Tag,
        UNTAGGED,
        "A wontdo:true id:a\n",
        &["a tagged wontdo:true"],
    ),
    agent_row(
        "untag removes it",
        Op::Untag,
        TAGGED,
        "x 2026-09-28 A b id:a\n",
        &["a untagged wontdo:true"],
    ),
    agent_row(
        "replace loses it",
        Op::Replace("B"),
        TAGGED,
        "x 2026-09-28 B id:a\n",
        &["a x 2026-09-28 B id:a"],
    ),
    agent_row(
        "del TERM removes it",
        Op::DelTerm("wontdo:true"),
        TAGGED,
        "x 2026-09-28 A b id:a\n",
        &["a x 2026-09-28 A b id:a"],
    ),
    agent_row(
        "edit removes it",
        Op::Edit("x 2026-09-28 A b id:a"),
        TAGGED,
        "x 2026-09-28 A b id:a\n",
        &["a x 2026-09-28 A b id:a"],
    ),
    agent_row(
        "append adds it",
        Op::Append("wontdo:true"),
        UNTAGGED,
        "A wontdo:true id:a\n",
        &["a A wontdo:true id:a"],
    ),
    agent_row(
        "prepend adds it",
        Op::Prepend("wontdo:true"),
        UNTAGGED,
        "wontdo:true A id:a\n",
        &["a wontdo:true A id:a"],
    ),
    agent_row(
        "edit adds it",
        Op::Edit("A wontdo:true id:a"),
        UNTAGGED,
        "A wontdo:true id:a\n",
        &["a A wontdo:true id:a"],
    ),
    Case {
        name: "the tag in backticks is only text",
        actor: AGENT,
        op: Op::Append("`wontdo:true`"),
        todo: UNTAGGED,
        refs: "id:a",
        want: "A `wontdo:true` id:a\n",
        msgs: &["a A `wontdo:true` id:a"],
        ..BASE
    },
    Case {
        name: "an edit that keeps it goes through",
        actor: AGENT,
        op: Op::Append("c"),
        todo: "x 2026-09-28 A wontdo:true id:a\n",
        refs: "id:a",
        want: "x 2026-09-28 A wontdo:true c id:a\n",
        msgs: &["a x 2026-09-28 A wontdo:true c id:a"],
        ..BASE
    },
    agent_row(
        "an agent deletes a won't do task",
        Op::Del,
        TAGGED,
        "\n",
        &["a deleted"],
    ),
    Case {
        name: "an agent reopens a won't do task",
        actor: AGENT,
        op: Op::Reopen,
        todo: "x 2026-09-28 A wontdo:true id:a\n",
        refs: "id:a",
        want: "A id:a\n",
        msgs: &["a reopened"],
        ..BASE
    },
    Case {
        name: "an agent restores a won't do task",
        actor: AGENT,
        op: Op::Restore,
        done: "x 2026-09-28 A wontdo:true id:a\n",
        refs: "id:a",
        want: "A id:a\n",
        want_done: "\n",
        msgs: &["a reopened as 1"],
        ..BASE
    },
    agent_row(
        "reopen takes off the owner of a task never started",
        Op::Reopen,
        DECIDED,
        "A id:a\n",
        &["a reopened"],
    ),
    Case {
        name: "restore takes off the owner of a task never started",
        actor: AGENT,
        op: Op::Restore,
        done: DECIDED,
        refs: "id:a",
        want: "A id:a\n",
        want_done: "\n",
        msgs: &["a reopened as 1"],
        ..BASE
    },
    agent_row(
        "reopen keeps the claim of a started task",
        Op::Reopen,
        "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
         wontdo:true ended:2026-09-29T0900Z id:a\n",
        "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        &["a reopened; back to agent1"],
    ),
    agent_row(
        "reopen of a plain done task keeps its owner",
        Op::Reopen,
        "x 2026-09-29 A owner:bob id:a\n",
        "A owner:bob id:a\n",
        &["a reopened"],
    ),
    Case {
        name: "an agent reopens a plain done task",
        actor: AGENT,
        op: Op::Reopen,
        todo: "x 2026-09-28 A id:a\n",
        refs: "id:a",
        want: "A id:a\n",
        msgs: &["a reopened"],
        ..BASE
    },
    Case {
        name: "an agent restores a plain done task",
        actor: AGENT,
        op: Op::Restore,
        done: "x 2026-09-28 A id:a\n",
        refs: "id:a",
        want: "A id:a\n",
        want_done: "\n",
        msgs: &["a reopened as 1"],
        ..BASE
    },
];

#[test]
fn deciding_writes_the_tag_in_one_write() {
    DECIDING.iter().for_each(check);
}

/// Starts that archived lines refuse. No room is held back for a line that
/// can leave no twin, nor for an archived one: the long lines after it are
/// read.
fn archived() -> [Case; 3] {
    let words: Vec<_> = (0..150).map(|i| format!("w{i} ")).collect();
    let words = &*words.concat().leak();
    let line = |text, words| format!("x 2026-09-28 {text} {words}id:a\n");
    let case = |name, todo, words: [&'static str; 2], refs, hint| Case {
        name,
        todo,
        done: (line("A", words[0]) + &line("B", words[1])).leak(),
        refs,
        op: Op::Start,
        refused: Some(("done:1 is archived", hint)),
        ..BASE
    };
    [
        case(
            "an open line leaves no twin",
            "Open\n",
            [words, words],
            "1,done:1,done:2",
            "use lsty reopen 1 done:1 done:2 first",
        ),
        case(
            "an archived line is refused, a done one after it is not",
            "x 2026-09-28 A id:a\n",
            ["", words],
            "done:1,1,done:2",
            "use lsty reopen done:1 1 done:2 first",
        ),
        case(
            "an archived line alone",
            "Open\n",
            ["", ""],
            "done:1",
            "use lsty id done:1 first",
        ),
    ]
}

#[test]
fn a_task_already_done_is_a_no_op_that_names_the_route() {
    ALREADY.iter().chain(&archived()).for_each(check);
    // the first two of three stopped moves use up what the hints of a call
    // may read: the third is told to reopen, even where a twin refuses that
    let rows = [
        (BASE.op, "", "done"),
        (Op::Do, "wontdo:true ", "won't do"),
        (Op::Due, "wontdo:true ", "won't do"),
    ];
    for (op, tag, state) in rows {
        let text = "Water the plants on the balcony and in the hall";
        let line = |day: usize, i: usize| {
            format!("x 2026-09-{day} {text} {tag}id:k{i}\n")
        };
        let day = |day| (1..4).map(|i| line(day, i)).collect::<String>();
        let told = |i: usize, hint: &str| {
            format!("{i} is already {state}; {hint}").into_bytes()
        };
        let reopen = |i| format!("use lsty reopen {i} first");
        let [one, two, three] = [1, 2, 3].map(|i| told(i, &reopen(i)));
        let done: String = [28].into_iter().chain(11..19).map(day).collect();
        let said = [one, two, three.clone()];
        let new_id = format!(
            "use lsty id done:6 --expect '{text}' to give one a new id"
        );
        for (twin, alone) in [("", three), (&*line(28, 3), told(3, &new_id))] {
            let dir = folder(day(28), Some(&format!("{done}{twin}")));
            let run = |refs| call(&dir.env(), &dir, refs, op).expect(state);
            assert_eq!(run("1,2,3").messages()[..3], said, "{state}{twin}");
            assert_eq!(run("3").messages()[0], alone, "{state}{twin}");
            if twin.is_empty() {
                follow(&dir.env(), &reopen(3));
            }
        }
        // a long line that does not fit closes the room for a short one after
        // it, which is told of its twin when it comes first
        let long = "Water ".repeat(400);
        let long = format!("x 2026-09-28 {long}{tag}id:l\n");
        let short = format!("x 2026-09-28 Rake {tag}id:s\n");
        let done = [&*long, &*long, &*short, &*short].concat();
        let dir = folder(long + &short, Some(&done));
        let new_id = "use lsty id done:4 --expect 'Rake' to give one a new id";
        let one = told(1, &reopen(1));
        let calls = [
            ("1,2", [one.clone(), told(2, &reopen(2))]),
            ("2,1", [told(2, new_id), one]),
        ];
        for (refs, said) in calls {
            let got = call(&dir.env(), &dir, refs, op).expect(state);
            assert_eq!(got.messages()[..2], said, "{state} {refs}");
        }
    }
}

#[test]
fn archiving_goes_as_for_do() {
    DONE_FILE.iter().for_each(check);
}

#[test]
fn reopening_removes_the_tag() {
    REOPENING.iter().for_each(check);
}

#[test]
fn an_agent_makes_and_unmakes_the_decision() {
    AGENTS.iter().for_each(check);
}

#[test]
fn an_agent_on_another_actors_claim_needs_takeover() {
    let dir = folder(OTHERS, None);
    let mut env = dir.env();
    env.actor = Actor::named(AGENT).expect("actor");
    let err = call(&env, &dir, "id:a", Op::Wontdo(Toggle::Config))
        .expect_err("claimed");
    assert_eq!(err.code(), Code::Claimed);
    assert_eq!(dir.todo(), OTHERS);
}

#[test]
fn the_tag_on_an_open_line_changes_nothing_else() {
    let dir = folder("A\n", None);
    let targets = parse_refs("1").expect("refs");
    let word = ["wontdo:true".to_owned()];
    tag(&dir.env(), &targets, &word).expect("tag");
    assert_eq!(dir.todo(), "A wontdo:true\n");
    let got =
        reopen(&dir.env(), &targets, ClaimOpts::default()).expect("reopen");
    assert_eq!(got.messages(), said(&["1 is already open"]));
    assert_eq!(dir.todo(), "A wontdo:true\n");
}

/// Each of many lines of the done file is told its own way back in one call:
/// the half of a stopped move is reopened, any other that shares its id with
/// one staying there takes a new id first.
#[test]
fn each_of_many_lines_of_an_id_is_told_its_own_way_back() {
    let halves = "x 2026-09-01 A id:k\nx 2026-09-01 A id:z\n\
                  x 2026-09-02 A id:k\nx 2026-09-03 B id:k\nx A id:k\n\
                  x 2026-09-09 A id:y\n";
    let done = "x 2026-09-05 A id:k\nx 2026-09-01 A id:k\n\
                x 2026-09-02 A id:k\nx 2026-09-02 C id:k\n\
                x 2026-09-03 A id:k\nx A id:k\nx 2026-09-01 A id:b\n\
                x 2026-09-07 A id:b\nx 2026-09-01 A id:z\n\
                x 2026-09-07 A id:z\nx 2026-09-08 A id:y\n\
                x 2026-09-08 A id:y\n";
    let told = |todo: &str, done: &str, back: &[usize]| {
        let dir = folder(todo, Some(done));
        let refs: Vec<_> = (1..=12).map(|n| format!("done:{n}")).collect();
        let op = Op::Wontdo(Toggle::Config);
        let got = call(&dir.env(), &dir, &refs.join(","), op).expect("passed");
        let want = (1..=12).map(|n| {
            let way = if back.contains(&n) { "reopen" } else { "id" };
            format!("done:{n} is already done; use lsty {way} done:{n} first")
        });
        let want: Vec<_> = want.map(String::into_bytes).collect();
        assert_eq!(got.messages().get(..12), Some(&*want), "{todo}");
    };
    told(halves, done, &[2, 6, 9]);
    // an open line, in either file, may be a copy of any of them
    told(&format!("{halves}A id:k\n"), done, &[9]);
    told(halves, &format!("{done}A id:z\n"), &[2, 6]);
}

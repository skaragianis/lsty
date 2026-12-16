use super::{
    Actor, ClaimOpts, DoOpts, Env, Outcome, PriPair, append, del, del_term,
    depri, due, finish, id,
    moves_tests::read_done,
    parse_refs, prepend, pri, reopen, replace, start, stop, tag,
    test_util::{folder, parts, said},
};
use crate::{
    errs::{Code, Error, Field},
    todotxt::Priority,
};

const TAKEOVER: ClaimOpts = ClaimOpts { takeover: true };
const PLAIN: ClaimOpts = ClaimOpts { takeover: false };

/// One call of an operation.
#[derive(Clone, Copy)]
enum Op {
    Start(ClaimOpts),
    Do(ClaimOpts),
    Stop(ClaimOpts),
    Reopen(ClaimOpts),
    Replace(&'static str, ClaimOpts),
    Del(ClaimOpts),
    DelTerm(&'static str),
    Pri(Option<Priority>),
    Depri,
    Due(&'static str),
    Tag(&'static str),
    Append(&'static str),
    Prepend(&'static str),
    Id(Option<&'static str>),
}

/// What a step gives.
#[derive(Clone, Copy)]
enum Want {
    /// The file and the messages after the call.
    Done(&'static str, &'static [&'static str]),
    /// Nothing changed, with these messages.
    NoOp(&'static str, &'static [&'static str]),
    /// `claimed`: the holder (`None` for the human) and the time.
    Claimed(Option<&'static str>, &'static str),
    /// `wrong_state` with this hint.
    WrongState(&'static str),
    /// `id_taken` with this message.
    Taken(&'static str),
}

/// The agent (empty for the human), the references and the call.
struct Step {
    actor: &'static str,
    refs: &'static str,
    op: Op,
    want: Want,
}

struct Case {
    name: &'static str,
    /// The todo file, then the done file after `DONE` when there is one;
    /// a file a step leaves is told the same way.
    todo: &'static str,
    steps: &'static [Step],
}

const REF: &str = "id:a";

fn call(env: &Env<'_>, refs: &str, op: Op) -> Result<Outcome, Error> {
    let targets = parse_refs(refs)?;
    let one = |priority| -> Vec<PriPair> {
        targets
            .iter()
            .map(|t| PriPair {
                target: t.clone(),
                priority,
            })
            .collect()
    };
    match op {
        Op::Start(claim) => start(env, &targets, claim),
        Op::Do(claim) => finish(
            env,
            &targets,
            DoOpts {
                claim,
                ..DoOpts::default()
            },
        ),
        Op::Stop(claim) => stop(env, &targets, claim),
        Op::Reopen(claim) => reopen(env, &targets, claim),
        Op::Replace(text, claim) => replace(env, &targets, text, claim),
        Op::Del(claim) => del(env, &targets, claim),
        Op::DelTerm(term) => del_term(env, &targets, term),
        Op::Pri(priority) => pri(env, &one(priority)),
        Op::Depri => depri(env, &targets),
        Op::Due(input) => due(env, &targets, input),
        Op::Tag(t) => tag(env, &targets, &[t.to_owned()]),
        Op::Append(t) => append(env, &targets, t),
        Op::Prepend(t) => prepend(env, &targets, t),
        Op::Id(chosen) => id(env, &targets, chosen),
    }
}

/// What starts the done file of a case.
const DONE: &str = "--- done.txt\n";

fn run_case(case: &Case) {
    let (todo, done) = case.todo.split_once(DONE).unzip();
    let dir = folder(todo.unwrap_or(case.todo), done);
    let files = || match read_done(&dir) {
        Some(done) => format!("{}{DONE}{done}", dir.todo()),
        None => dir.todo(),
    };
    for (n, step) in case.steps.iter().enumerate() {
        let mut env = dir.env();
        env.actor = Actor::named(step.actor).expect("actor");
        let before = files();
        let got = call(&env, step.refs, step.op);
        let at = format!("{} step {n}", case.name);
        check(&at, &got, &step.want, &before, &files());
    }
}

fn check(
    at: &str,
    got: &Result<Outcome, Error>,
    want: &Want,
    before: &str,
    now: &str,
) {
    match got {
        Ok(out) => check_done(at, out, want, before, now),
        Err(err) => check_refused(at, err, want, before, now),
    }
}

fn check_done(at: &str, out: &Outcome, want: &Want, before: &str, now: &str) {
    match want {
        Want::Done(file, msgs) => {
            assert_eq!(now, *file, "{at}");
            assert_eq!(out.messages(), said(msgs), "{at}");
            assert!(!out.no_op(), "{at}");
        }
        Want::NoOp(file, msgs) => {
            assert_eq!(now, *file, "{at}");
            assert_eq!(out.messages(), said(msgs), "{at}");
            assert!(out.no_op(), "{at}");
        }
        Want::Claimed(..) | Want::WrongState(_) | Want::Taken(_) => {
            panic!("{at}: succeeded ({before:?}): {:?}", out.messages())
        }
    }
}

fn check_refused(at: &str, err: &Error, want: &Want, before: &str, now: &str) {
    match want {
        Want::Claimed(owner, started) => {
            assert_eq!(err.code(), Code::Claimed, "{at}: {err:?}");
            assert_eq!(err.text("owner"), *owner, "{at}");
            assert_eq!(err.text("started"), Some(*started), "{at}");
        }
        Want::WrongState(hint) => {
            let (code, _, got_hint) = parts(err);
            assert_eq!((code, got_hint), (Code::WrongState, *hint), "{at}");
        }
        Want::Taken(said) => {
            let (code, got, _) = parts(err);
            assert_eq!((code, got), (Code::IdTaken, *said), "{at}");
        }
        Want::Done(..) | Want::NoOp(..) => panic!("{at}: failed: {err:?}"),
    }
    assert_eq!(now, before, "{at}");
}

const fn step(
    actor: &'static str,
    refs: &'static str,
    op: Op,
    want: Want,
) -> Step {
    Step {
        actor,
        refs,
        op,
        want,
    }
}

const AGENT_ROWS: &[Case] = &[
    Case {
        name: "agent starts",
        todo: "A id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Start(PLAIN),
            Want::Done(
                "A started:2026-09-29T0900Z owner:agent1 id:a\n",
                &["a started by agent1"],
            ),
        )],
    },
    Case {
        name: "agent starts its own",
        todo: "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Start(PLAIN),
            Want::NoOp(
                "A started:2026-09-29T0800Z owner:agent1 id:a\n",
                &["a is already underway"],
            ),
        )],
    },
    Case {
        name: "agent starts another's",
        todo: "A started:2026-09-29T0800Z owner:agent2 id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Start(PLAIN),
            Want::Claimed(Some("agent2"), "2026-09-29T08:00:00Z"),
        )],
    },
    Case {
        name: "agent takes over a start",
        todo: "A started:2026-09-29T0800Z owner:agent2 id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Start(TAKEOVER),
            Want::Done(
                "A started:2026-09-29T0900Z owner:agent1 id:a\n",
                &["a taken over from agent2"],
            ),
        )],
    },
    Case {
        name: "agent starts the human's",
        todo: "A started:2026-09-29T0800Z id:a\n",
        steps: &[
            step(
                "agent1",
                REF,
                Op::Start(PLAIN),
                Want::Claimed(None, "2026-09-29T08:00:00Z"),
            ),
            step(
                "agent1",
                REF,
                Op::Start(TAKEOVER),
                Want::Done(
                    "A started:2026-09-29T0900Z owner:agent1 id:a\n",
                    &["a taken over from the human"],
                ),
            ),
        ],
    },
    Case {
        name: "agent does an unstarted",
        todo: "A id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Do(PLAIN),
            Want::WrongState("start it first: lsty start id:a"),
        )],
    },
    Case {
        name: "agent does an unstarted with takeover",
        todo: "A id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Do(TAKEOVER),
            Want::WrongState("start it first: lsty start id:a"),
        )],
    },
    Case {
        name: "agent does its own",
        todo: "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Do(PLAIN),
            Want::Done(
                "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
                 ended:2026-09-29T0900Z id:a\n",
                &["a done: A"],
            ),
        )],
    },
    Case {
        name: "agent does another's",
        todo: "A started:2026-09-29T0800Z owner:agent2 id:a\n",
        steps: &[
            step(
                "agent1",
                REF,
                Op::Do(PLAIN),
                Want::Claimed(Some("agent2"), "2026-09-29T08:00:00Z"),
            ),
            step(
                "agent1",
                REF,
                Op::Do(TAKEOVER),
                Want::Done(
                    "x 2026-09-29 A started:2026-09-29T0800Z \
                     owner:agent1 ended:2026-09-29T0900Z id:a\n",
                    &["a done: A", "a taken over from agent2"],
                ),
            ),
        ],
    },
    Case {
        name: "agent does the human's with takeover",
        todo: "A started:2026-09-29T0800Z id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Do(TAKEOVER),
            Want::Done(
                "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
                 ended:2026-09-29T0900Z id:a\n",
                &["a done: A", "a taken over from the human"],
            ),
        )],
    },
    Case {
        name: "agent does a done",
        todo: "x 2026-09-28 A started:2026-09-29T0800Z owner:agent2 id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Do(PLAIN),
            Want::NoOp(
                "x 2026-09-28 A started:2026-09-29T0800Z owner:agent2 id:a\n",
                &["a is already done"],
            ),
        )],
    },
];

const HELD2: &str = "A started:2026-09-29T0800Z owner:agent2 id:a\n";
const HELD2_AT: &str = "2026-09-29T08:00:00Z";

const AGENT_GUARDS: &[Case] = &[
    Case {
        name: "agent stop of another's",
        todo: HELD2,
        steps: &[step(
            "agent1",
            REF,
            Op::Stop(PLAIN),
            Want::Claimed(Some("agent2"), HELD2_AT),
        )],
    },
    Case {
        name: "agent replace of another's",
        todo: HELD2,
        steps: &[step(
            "agent1",
            REF,
            Op::Replace("B", PLAIN),
            Want::Claimed(Some("agent2"), HELD2_AT),
        )],
    },
    Case {
        name: "agent del of another's",
        todo: HELD2,
        steps: &[step(
            "agent1",
            REF,
            Op::Del(PLAIN),
            Want::Claimed(Some("agent2"), HELD2_AT),
        )],
    },
    Case {
        name: "agent del with takeover",
        todo: HELD2,
        steps: &[step(
            "agent1",
            REF,
            Op::Del(TAKEOVER),
            Want::Done("\n", &["a deleted", "a taken over from agent2"]),
        )],
    },
    Case {
        name: "agent stop with takeover",
        todo: HELD2,
        steps: &[step(
            "agent1",
            REF,
            Op::Stop(TAKEOVER),
            Want::Done("A id:a\n", &["a stopped", "a taken over from agent2"]),
        )],
    },
    Case {
        name: "agent replace with takeover",
        todo: HELD2,
        steps: &[step(
            "agent1",
            REF,
            Op::Replace("B", TAKEOVER),
            Want::Done(
                "B started:2026-09-29T0800Z owner:agent2 id:a\n",
                &["a B started:2026-09-29T0800Z owner:agent2 id:a"],
            ),
        )],
    },
    Case {
        name: "agent stops an unstarted",
        todo: "A id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Stop(PLAIN),
            Want::NoOp("A id:a\n", &["a is not underway"]),
        )],
    },
    Case {
        name: "agent edits another's metadata",
        todo: HELD2,
        steps: &[
            step(
                "agent1",
                REF,
                Op::Pri(Some(Priority::A)),
                Want::Done(
                    "(A) A started:2026-09-29T0800Z owner:agent2 id:a\n",
                    &["a prioritized (A)"],
                ),
            ),
            step(
                "agent1",
                REF,
                Op::Due("fri"),
                Want::Done(
                    "(A) A started:2026-09-29T0800Z owner:agent2 \
                     due:2026-10-02 id:a\n",
                    &["a due 2026-10-02"],
                ),
            ),
            step(
                "agent1",
                REF,
                Op::Tag("+x"),
                Want::Done(
                    "(A) A started:2026-09-29T0800Z owner:agent2 \
                     due:2026-10-02 +x id:a\n",
                    &["a tagged +x"],
                ),
            ),
            step(
                "agent1",
                REF,
                Op::Append("y"),
                Want::Done(
                    "(A) A started:2026-09-29T0800Z owner:agent2 \
                     due:2026-10-02 +x y id:a\n",
                    &["a (A) A started:2026-09-29T0800Z \
                         owner:agent2 due:2026-10-02 +x y id:a"],
                ),
            ),
        ],
    },
    Case {
        name: "agent depri, del term and id on another's",
        todo: "(A) A started:2026-09-29T0800Z owner:agent2 id:a\n",
        steps: &[
            step(
                "agent1",
                REF,
                Op::Id(None),
                Want::NoOp(
                    "(A) A started:2026-09-29T0800Z owner:agent2 id:a\n",
                    &["a is id:a (unchanged)"],
                ),
            ),
            step(
                "agent1",
                REF,
                Op::Depri,
                Want::Done(
                    "A started:2026-09-29T0800Z owner:agent2 id:a\n",
                    &["a deprioritized"],
                ),
            ),
            step(
                "agent1",
                REF,
                Op::DelTerm("A "),
                Want::Done(
                    "started:2026-09-29T0800Z owner:agent2 id:a\n",
                    &["a started:2026-09-29T0800Z owner:agent2 id:a"],
                ),
            ),
        ],
    },
    Case {
        name: "agent edits the human's",
        todo: "A started:2026-09-29T0800Z id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Tag("+x"),
            Want::Done(
                "A started:2026-09-29T0800Z +x id:a\n",
                &["a tagged +x"],
            ),
        )],
    },
    Case {
        name: "agent edits its own",
        todo: "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Tag("+x"),
            Want::Done(
                "A started:2026-09-29T0800Z owner:agent1 +x id:a\n",
                &["a tagged +x"],
            ),
        )],
    },
    Case {
        name: "agent does several with a claimed one",
        todo: "A started:2026-09-29T0800Z owner:agent2 id:a\nB id:b\n",
        steps: &[
            step(
                "agent1",
                "id:b",
                Op::Start(PLAIN),
                Want::Done(
                    "A started:2026-09-29T0800Z owner:agent2 id:a\n\
                     B started:2026-09-29T0900Z owner:agent1 id:b\n",
                    &["b started by agent1"],
                ),
            ),
            step(
                "agent1",
                "id:b,id:a",
                Op::Do(PLAIN),
                Want::Claimed(Some("agent2"), HELD2_AT),
            ),
        ],
    },
];

const HUMAN_ROWS: &[Case] = &[
    Case {
        name: "human starts",
        todo: "A ended:2026-09-29T0700Z\n",
        steps: &[step(
            "",
            "1",
            Op::Start(PLAIN),
            Want::Done("A started:2026-09-29T0900Z\n", &["1 started"]),
        )],
    },
    Case {
        name: "human takes over a start",
        todo: "A started:2026-09-29T0800Z owner:agent1\n",
        steps: &[step(
            "",
            "1",
            Op::Start(PLAIN),
            Want::Done(
                "A started:2026-09-29T0900Z\n",
                &["1 was claimed by agent1; now yours"],
            ),
        )],
    },
    Case {
        name: "agent does after a human takeover",
        todo: "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        steps: &[
            step(
                "",
                REF,
                Op::Start(PLAIN),
                Want::Done(
                    "A started:2026-09-29T0900Z id:a\n",
                    &["a was claimed by agent1; now yours"],
                ),
            ),
            step(
                "agent1",
                REF,
                Op::Do(PLAIN),
                Want::Claimed(None, "2026-09-29T09:00:00Z"),
            ),
        ],
    },
    Case {
        name: "human does",
        todo: "A\n",
        steps: &[step(
            "",
            "1",
            Op::Do(PLAIN),
            Want::Done("x 2026-09-29 A\n", &["1 done: A"]),
        )],
    },
    Case {
        name: "human does an agent's",
        todo: "A started:2026-09-29T0800Z owner:agent1\n",
        steps: &[step(
            "",
            "1",
            Op::Do(PLAIN),
            Want::Done(
                "x 2026-09-29 A started:2026-09-29T0800Z \
                 ended:2026-09-29T0900Z\n",
                &["1 done: A", "1 was claimed by agent1"],
            ),
        )],
    },
    Case {
        name: "human stops an agent's",
        todo: "A started:2026-09-29T0800Z owner:agent1 ended:2026-09-29T0700Z\n",
        steps: &[step(
            "",
            "1",
            Op::Stop(PLAIN),
            Want::Done("A\n", &["1 stopped", "1 was claimed by agent1"]),
        )],
    },
    Case {
        name: "human dels an agent's",
        todo: "A started:2026-09-29T0800Z owner:agent1\n",
        steps: &[step(
            "",
            "1",
            Op::Del(PLAIN),
            Want::Done("\n", &["1 deleted", "1 was claimed by agent1"]),
        )],
    },
    Case {
        name: "human replaces an agent's",
        todo: "A started:2026-09-29T0800Z owner:agent1\n",
        steps: &[step(
            "",
            "1",
            Op::Replace("B", PLAIN),
            Want::Done(
                "B started:2026-09-29T0800Z owner:agent1\n",
                &["1 B started:2026-09-29T0800Z owner:agent1"],
            ),
        )],
    },
    Case {
        name: "human edits an agent's; a second owner warns",
        todo: "A started:2026-09-29T0800Z owner:agent1\n",
        steps: &[
            step(
                "",
                "1",
                Op::Tag("+x"),
                Want::Done(
                    "A started:2026-09-29T0800Z owner:agent1 +x\n",
                    &["1 tagged +x"],
                ),
            ),
            step(
                "",
                "1",
                Op::Tag("owner:bob"),
                Want::Done(
                    "A started:2026-09-29T0800Z owner:agent1 +x owner:bob\n",
                    &[
                        "1 tagged owner:bob",
                        "1 already has owner:agent1; the first one counts",
                    ],
                ),
            ),
            step(
                "",
                "1",
                Op::Prepend("owner:carl"),
                Want::Done(
                    "owner:carl A started:2026-09-29T0800Z owner:agent1 +x \
                     owner:bob\n",
                    &[
                        "1 owner:carl A started:2026-09-29T0800Z \
                         owner:agent1 +x owner:bob",
                        "1 already has owner:agent1; owner:carl comes first \
                         and counts",
                        "1 was claimed by agent1",
                    ],
                ),
            ),
        ],
    },
    Case {
        name: "human tags an agent's task that has the tag",
        todo: "A started:2026-09-29T0800Z owner:agent1 +x\n",
        steps: &[step(
            "",
            "1",
            Op::Tag("+x"),
            Want::NoOp(
                "A started:2026-09-29T0800Z owner:agent1 +x\n",
                &["1 already has +x"],
            ),
        )],
    },
    Case {
        name: "human's replace gives the task another owner",
        todo: "A started:2026-09-29T0800Z owner:agent1\n",
        steps: &[step(
            "",
            "1",
            Op::Replace("owner:agent3 A", PLAIN),
            Want::Done(
                "owner:agent3 A started:2026-09-29T0800Z\n",
                &[
                    "1 owner:agent3 A started:2026-09-29T0800Z",
                    "1 was claimed by agent1",
                ],
            ),
        )],
    },
    Case {
        name: "human edits an owned task not underway",
        todo: "A owner:agent1\n",
        steps: &[step(
            "",
            "1",
            Op::Tag("+x"),
            Want::Done("A owner:agent1 +x\n", &["1 tagged +x"]),
        )],
    },
    Case {
        name: "human starts a text that is one date word",
        todo: "2026-01-01\n",
        steps: &[step(
            "",
            "1",
            Op::Start(PLAIN),
            Want::Done(
                "2026-09-29 2026-01-01 started:2026-09-29T0900Z\n",
                &["1 started"],
            ),
        )],
    },
    Case {
        name: "human starts a text that is one done mark word",
        todo: "x\n",
        steps: &[step(
            "",
            "1",
            Op::Start(PLAIN),
            Want::Done(
                "2026-09-29 x started:2026-09-29T0900Z\n",
                &["1 started"],
            ),
        )],
    },
    Case {
        name: "deleting the claim drops an owner and dates the text it held off",
        todo: "owner:agent2 started:2026-09-29T0800Z 2026-01-01 Work\n",
        steps: &[step(
            "",
            "1",
            Op::DelTerm("started:2026-09-29T0800Z"),
            Want::Done(
                "2026-09-29 2026-01-01 Work\n",
                &["1 2026-09-29 2026-01-01 Work", "1 was claimed by agent2"],
            ),
        )],
    },
    Case {
        name: "deleting the claim keeps a text that reads as no stamp",
        todo: "owner:agent2 started:2026-09-29T0800Z Work\n",
        steps: &[step(
            "",
            "1",
            Op::DelTerm("started:2026-09-29T0800Z"),
            Want::Done("Work\n", &["1 Work", "1 was claimed by agent2"]),
        )],
    },
    Case {
        name: "deleting the claim of a done line dates the date word it held off",
        todo: "x owner:agent2 started:2026-09-29T0800Z 2026-01-01 Work\n",
        steps: &[step(
            "",
            "1",
            Op::DelTerm("started:2026-09-29T0800Z"),
            Want::Done(
                "x 2026-09-29 2026-09-29 2026-01-01 Work\n",
                &["1 x 2026-09-29 2026-09-29 2026-01-01 Work"],
            ),
        )],
    },
    Case {
        name: "an id given to a text that is one date word dates it",
        todo: "2026-01-01\n",
        steps: &[step(
            "",
            "1",
            Op::Id(None),
            Want::Done("2026-09-29 2026-01-01 id:aaaa\n", &["1 is id:aaaa"]),
        )],
    },
    Case {
        name: "a done line is dated by its own completion, never after it",
        todo: "x 2026-09-28 2026-01-01\n",
        steps: &[step(
            "",
            "1",
            Op::Id(None),
            Want::Done(
                "x 2026-09-28 2026-09-28 2026-01-01 id:aaaa\n",
                &["1 is id:aaaa"],
            ),
        )],
    },
];

const GONE1: &str =
    "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 id:a\n";

const REOPEN_ROWS: &[Case] = &[
    Case {
        name: "agent reopens back to the finisher",
        todo: GONE1,
        steps: &[step(
            "agent2",
            REF,
            Op::Reopen(PLAIN),
            Want::Done(
                "A started:2026-09-29T0800Z owner:agent1 id:a\n",
                &["a reopened; back to agent1"],
            ),
        )],
    },
    Case {
        name: "agent reopens with takeover",
        todo: GONE1,
        steps: &[step(
            "agent2",
            REF,
            Op::Reopen(TAKEOVER),
            Want::Done(
                "A started:2026-09-29T0900Z owner:agent2 id:a\n",
                &["a reopened; now yours"],
            ),
        )],
    },
    Case {
        name: "human reopens with takeover",
        todo: "x 2026-09-29 A started:2026-09-29T0800Z owner:agent1 \
               ended:2026-09-29T0850Z\n",
        steps: &[step(
            "",
            "1",
            Op::Reopen(TAKEOVER),
            Want::Done(
                "A started:2026-09-29T0900Z\n",
                &["1 reopened; now yours"],
            ),
        )],
    },
    Case {
        name: "a takeover reopen cuts the claim and dates the text it held off",
        todo: "x 2026-09-28 owner:agent2 2026-01-01 Fix id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Reopen(TAKEOVER),
            Want::Done(
                "2026-09-29 2026-01-01 Fix started:2026-09-29T0900Z \
                 owner:agent1 id:a\n",
                &["a reopened; now yours"],
            ),
        )],
    },
    Case {
        name: "a takeover reopen dates a text its claim would make a stamp",
        todo: "x 2026-09-28 (B)\n",
        steps: &[step(
            "",
            "1",
            Op::Reopen(TAKEOVER),
            Want::Done(
                "2026-09-29 (B) started:2026-09-29T0900Z\n",
                &["1 reopened; now yours"],
            ),
        )],
    },
    Case {
        name: "agent reopens the human's",
        todo: "x 2026-09-29 A started:2026-09-29T0800Z id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Reopen(PLAIN),
            Want::Done(
                "A started:2026-09-29T0800Z id:a\n",
                &["a reopened; back to the human"],
            ),
        )],
    },
    Case {
        name: "human reopens its own",
        todo: "x 2026-09-29 A started:2026-09-29T0800Z\n",
        steps: &[step(
            "",
            "1",
            Op::Reopen(PLAIN),
            Want::Done(
                "A started:2026-09-29T0800Z\n",
                &["1 reopened; yours again"],
            ),
        )],
    },
    Case {
        name: "agent reopens an unstarted",
        todo: "x 2026-09-29 A id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Reopen(PLAIN),
            Want::Done("A id:a\n", &["a reopened"]),
        )],
    },
    Case {
        name: "agent reopens an unstarted with takeover",
        todo: "x 2026-09-29 A id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Reopen(TAKEOVER),
            Want::Done(
                "A started:2026-09-29T0900Z owner:agent1 id:a\n",
                &["a reopened; now yours"],
            ),
        )],
    },
    Case {
        name: "lsty id gives a line whose id does not find it a new one",
        todo: "Bad id:old/key\nTwin id:t\nTwin id:t\nD dep:old/key dep:t\n",
        steps: &[
            step(
                "agent1",
                "1",
                Op::Id(None),
                Want::Done(
                    "Bad id:h8wz\nTwin id:t\nTwin id:t\nD dep:h8wz dep:t\n",
                    &[
                        "1 is now id:h8wz (was id:old/key); 4 now waits for id:h8wz",
                    ],
                ),
            ),
            step(
                "",
                "2",
                Op::Id(Some("t")),
                Want::Taken("id:t is taken by 3"),
            ),
            step(
                "agent1",
                "2,3",
                Op::Id(None),
                Want::Done(
                    "Bad id:h8wz\nTwin id:33ey\nTwin id:t\nD dep:h8wz dep:33ey\n",
                    &[
                        "2 is now id:33ey (was id:t); 4 now waits for id:33ey",
                        "3 is id:t (unchanged)",
                    ],
                ),
            ),
        ],
    },
    Case {
        name: "lsty id moves a dep: that is a tag, in both files, once a line",
        todo: "Bad id:old/key\nA dep:zz dep:old/key\nB dep:old/key\tz\n\
               dep:old/key C\nD due:2026-10-01 dep:old/key due:x\n\
               E a:b dep:old/key c:d\nF dep:old/key dep:old/key\n\
               N dep:old/key,x dep:old/keyx DEP:old/key Dep:old/key\n\
               O xdep:old/key dep:old/key, `dep:old/key` +p@dep:old/key\n\
               --- done.txt\nx 2026-01-01 dep:old/key G\n\
               x 2026-01-01 H dep:zz dep:old/key\tz\n\
               x 2026-01-01 I a:b dep:old/key dep:old/key c:d\n\
               x 2026-01-01 N dep:old/key,x dep:old/keyx DEP:old/key\n\
               x 2026-01-01 O Dep:old/key xdep:old/key dep:old/key, \
               `dep:old/key` +p@dep:old/key\n",
        steps: &[step(
            "",
            "1",
            Op::Id(None),
            Want::Done(
                "Bad id:h8wz\nA dep:zz dep:h8wz\nB dep:h8wz\tz\n\
                 dep:h8wz C\nD due:2026-10-01 dep:h8wz due:x\n\
                 E a:b dep:h8wz c:d\nF dep:h8wz\n\
                 N dep:old/key,x dep:old/keyx DEP:old/key Dep:old/key\n\
                 O xdep:old/key dep:old/key, `dep:old/key` +p@dep:old/key\n\
                 --- done.txt\nx 2026-01-01 dep:h8wz G\n\
                 x 2026-01-01 H dep:zz dep:h8wz\tz\n\
                 x 2026-01-01 I a:b dep:h8wz c:d\n\
                 x 2026-01-01 N dep:old/key,x dep:old/keyx DEP:old/key\n\
                 x 2026-01-01 O Dep:old/key xdep:old/key dep:old/key, \
                 `dep:old/key` +p@dep:old/key\n",
                &[
                    "1 is now id:h8wz (was id:old/key); 2, 3, 4, 5, 6, 7 now wait for id:h8wz; done:1, done:2, done:3 now link to id:h8wz",
                ],
            ),
        )],
    },
    Case {
        name: "lsty id keeps a dep: that holds the text off a stamp",
        todo: "A id:old/key\nB id:bad/key\n\
               dep:old/key x Work dep:h8wz dep:bad/key\n\
               dep:old/key Work dep:h8wz dep:bad/key\n--- done.txt\n\
               x 2026-01-01 dep:old/key 2025-01-01 W dep:h8wz dep:bad/key\n",
        steps: &[step(
            "",
            "1,2",
            Op::Id(None),
            Want::Done(
                "A id:h8wz\nB id:1v3c\n\
                 dep:h8wz x Work dep:h8wz dep:1v3c\n\
                 Work dep:h8wz dep:1v3c\n--- done.txt\n\
                 x 2026-01-01 dep:h8wz 2025-01-01 W dep:h8wz dep:1v3c\n",
                &[
                    "1 is now id:h8wz (was id:old/key); 3, 4 now wait for id:h8wz; done:1 now links to id:h8wz",
                    "2 is now id:1v3c (was id:bad/key); 3, 4 now wait for id:1v3c; done:1 now links to id:1v3c",
                ],
            ),
        )],
    },
    Case {
        name: "lsty id moves each dep: with the line it found, in both files",
        todo: "A id:old/key dep:b\nB id:b dep:old/key\nC id:old/key dep:b\n\
               S id:bad/self dep:bad/self\nG id:u/x\nP id:t\nQ id:t\nR id:t\n\
               T dep:t dep:u/x\n--- done.txt\nx 2026-01-01 E dep:old/key\n\
               x 2026-01-01 F id:u/x\n",
        steps: &[
            // 2 waits for 1, the first line of id:old/key, whatever order
            // the lines are named in: following 3 would close a loop
            step(
                "",
                "3,1,4",
                Op::Id(None),
                Want::Done(
                    "A id:h8wz dep:b\nB id:b dep:h8wz\nC id:aaaa dep:b\n\
                     S id:81dj dep:81dj\nG id:u/x\nP id:t\nQ id:t\nR id:t\n\
                     T dep:t dep:u/x\n--- done.txt\nx 2026-01-01 E dep:h8wz\n\
                     x 2026-01-01 F id:u/x\n",
                    &[
                        "3 is now id:aaaa (was id:old/key)",
                        "1 is now id:h8wz (was id:old/key); 2 now waits for id:h8wz; done:1 now links to id:h8wz",
                        "4 is now id:81dj (was id:bad/self); 4 now waits for id:81dj",
                    ],
                ),
            ),
            step(
                "",
                "done:1",
                Op::Reopen(PLAIN),
                Want::Done(
                    "A id:h8wz dep:b\nB id:b dep:h8wz\nC id:aaaa dep:b\n\
                     S id:81dj dep:81dj\nG id:u/x\nP id:t\nQ id:t\nR id:t\n\
                     T dep:t dep:u/x\nE dep:h8wz\n--- done.txt\n\n\
                     x 2026-01-01 F id:u/x\n",
                    &["done:1 reopened as 10"],
                ),
            ),
            // the done twin keeps id:u/x: 9 still waits for 5, not for it
            step(
                "",
                "5",
                Op::Id(None),
                Want::Done(
                    "A id:h8wz dep:b\nB id:b dep:h8wz\nC id:aaaa dep:b\n\
                     S id:81dj dep:81dj\nG id:22y8\nP id:t\nQ id:t\nR id:t\n\
                     T dep:t dep:22y8\nE dep:h8wz\n--- done.txt\n\n\
                     x 2026-01-01 F id:u/x\n",
                    &[
                        "5 is now id:22y8 (was id:u/x); 9 now waits for id:22y8",
                    ],
                ),
            ),
            // of three twins, 9 waits for 6, the first, and follows it
            step(
                "",
                "6,8",
                Op::Id(None),
                Want::Done(
                    "A id:h8wz dep:b\nB id:b dep:h8wz\nC id:aaaa dep:b\n\
                     S id:81dj dep:81dj\nG id:22y8\nP id:33ey\nQ id:t\n\
                     R id:bbbb\nT dep:33ey dep:22y8\nE dep:h8wz\n\
                     --- done.txt\n\nx 2026-01-01 F id:u/x\n",
                    &[
                        "6 is now id:33ey (was id:t); 9 now waits for id:33ey",
                        "8 is now id:bbbb (was id:t)",
                    ],
                ),
            ),
        ],
    },
    Case {
        name: "agent starts a stale claim",
        todo: "A started:2026-09-28T0000Z owner:agent2 id:a\n",
        steps: &[step(
            "agent1",
            REF,
            Op::Start(PLAIN),
            Want::Claimed(Some("agent2"), "2026-09-28T00:00:00Z"),
        )],
    },
    Case {
        name: "names are exact",
        todo: "A started:2026-09-29T0800Z owner:agent1 id:a\n",
        steps: &[step(
            "Agent1",
            REF,
            Op::Do(PLAIN),
            Want::Claimed(Some("agent1"), HELD2_AT),
        )],
    },
];

#[test]
fn agent_rows() {
    AGENT_ROWS.iter().for_each(run_case);
}

#[test]
fn agent_guard_rows() {
    AGENT_GUARDS.iter().for_each(run_case);
}

#[test]
fn human_rows() {
    HUMAN_ROWS.iter().for_each(run_case);
}

#[test]
fn reopen_and_exactness_rows() {
    REOPEN_ROWS.iter().for_each(run_case);
}

#[test]
fn invalid_agent_names_are_refused() {
    for name in ["my agent", "a:b", "a\tb", ":", "a\u{a0}b"] {
        let err = Actor::named(name).expect_err(name);
        assert_eq!(err.code(), Code::InvalidValue, "{name:?}");
        assert_eq!(err.text("field"), Some("owner"), "{name:?}");
    }
}

#[test]
fn an_agent_keeps_its_name() {
    for name in ["agent1", "a-b_c.d"] {
        assert_eq!(Actor::named(name).expect(name).name(), name);
    }
}

#[test]
fn the_claimed_message_names_the_holder_and_the_time() {
    let rows = [
        (
            "A started:2026-09-28T1305Z owner:agent2 id:a\n",
            "a is claimed by agent2 since 2026-09-28T13:05Z",
            Some("2026-09-28T13:05:00Z"),
        ),
        (
            "A started:2026-09-28T1305Z id:a\n",
            "a is claimed by the human since 2026-09-28T13:05Z",
            Some("2026-09-28T13:05:00Z"),
        ),
        (
            "A started:soon owner:agent2 id:a\n",
            "a is claimed by agent2",
            None,
        ),
        // Whose it is comes before what it waits for.
        (
            "A started:2026-09-28T1305Z owner:agent2 id:a dep:b\nB id:b\n",
            "a is claimed by agent2 since 2026-09-28T13:05Z",
            Some("2026-09-28T13:05:00Z"),
        ),
    ];
    for (todo, message, started) in rows {
        let dir = folder(todo, None);
        let mut env = dir.env();
        env.actor = Actor::named("agent1").expect("actor");
        let err = call(&env, REF, Op::Start(PLAIN)).expect_err(message);
        let (code, got, hint) = parts(&err);
        assert_eq!(code, Code::Claimed, "{message}");
        assert_eq!(got, message);
        assert_eq!(
            hint,
            "pick another task with lsty next; \
             pass --takeover only when told to"
        );
        let want = started.map_or(Field::Null, |s| Field::Str(s.to_owned()));
        assert_eq!(err.field("started"), Some(&want), "{message}");
        assert!(err.task().is_some(), "{message}");
    }
}

#[test]
fn a_holder_with_invalid_bytes_gets_one_replacement_per_byte() {
    let dir =
        folder(b"A started:2026-09-28T1305Z owner:ag\xe2\x80 id:a\n", None);
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let err = call(&env, REF, Op::Start(PLAIN)).expect_err("claimed");
    assert_eq!(
        parts(&err).1,
        "a is claimed by ag\u{fffd}\u{fffd} since 2026-09-28T13:05Z"
    );
    let owner = Field::Str("ag\u{fffd}\u{fffd}".to_owned());
    assert_eq!(err.field("owner"), Some(&owner));
}

#[test]
fn a_human_finish_drops_an_owner_before_a_date_word_and_keeps_the_word() {
    let dir = folder("owner:bob 2026-09-01 foo\n", None);
    let mut config = dir.config.clone();
    config.include_creation = false;
    let env = Env::new(&dir.found, &config, &dir.clock);
    call(&env, "1", Op::Do(PLAIN)).expect("done");
    assert_eq!(dir.todo(), "x 2026-09-29 2026-09-29 2026-09-01 foo\n");
}

#[test]
fn a_takeover_that_exposes_a_done_mark_word_dates_the_line() {
    let dir =
        folder("owner:bob started:2026-09-29T0900Z x marks spot\n", None);
    let mut env = dir.env();
    env.actor = Actor::named("alice").expect("actor");
    call(&env, "1", Op::Start(TAKEOVER)).expect("started");
    assert_eq!(
        dir.todo(),
        "2026-09-29 x marks spot started:2026-09-29T0900Z owner:alice\n"
    );
}

#[test]
fn a_human_finish_drops_the_owner_of_a_todo_line() {
    let dir = folder("A owner:bob\n", None);
    let out = call(&dir.env(), "1", Op::Do(PLAIN)).expect("do");
    assert_eq!(dir.todo(), "x 2026-09-29 A\n");
    assert_eq!(out.messages(), said(&["1 done: A"]));
}

#[test]
fn holders_are_told_apart_by_state() {
    let dir = folder(
        "A owner:agent2 id:a\nx 2026-09-28 B owner:agent2 id:b\n",
        None,
    );
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let out = call(&env, "id:a", Op::Tag("+x")).expect("tag");
    assert_eq!(out.messages(), said(&["a tagged +x"]));
    let out = call(&env, "id:b", Op::Stop(PLAIN)).expect("stop");
    assert_eq!(out.messages(), said(&["b is not underway"]));
}

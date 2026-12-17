use super::{
    Actor, NextParams, next_read, next_start,
    test_util::{Sequence, folder, said},
};
use crate::{errs::Source, list::SortField, query::Query};

/// The list of the acceptance rows; now is 2026-09-29 09:00 UTC.
const L: &str = "Buy milk +home
(B) Write docs +spec02
(A) Add CLI ls +spec02 dep:parser
(A) Write parser +spec01 id:parser file:specs/01-parser.md
(A) Plan offsite +team t:2026-10-05
(C) Review PR +spec02 started:2026-09-29T0100Z owner:agent9
x 2026-09-28 Old +spec02
";

struct Case {
    name: &'static str,
    todo: &'static str,
    owner: &'static str,
    filter: &'static str,
    sort: SortField,
    /// The number of the chosen task.
    nr: Option<u32>,
    messages: &'static [&'static str],
    stale: &'static [u32],
    later: usize,
    blocked: usize,
    claimed: usize,
}

const BASE: Case = Case {
    name: "",
    todo: L,
    owner: "",
    filter: "",
    sort: SortField::Priority,
    nr: None,
    messages: &[],
    stale: &[6],
    later: 1,
    blocked: 1,
    claimed: 0,
};

const READS: &[Case] = &[
    Case {
        name: "preview takes the first priority A",
        nr: Some(4),
        messages: &["1 stale claim skipped"],
        ..BASE
    },
    Case {
        name: "a filter skips the blocked and the claimed",
        filter: "+spec02",
        nr: Some(2),
        messages: &["1 stale claim skipped"],
        later: 0,
        ..BASE
    },
    Case {
        name: "file order",
        sort: SortField::File,
        nr: Some(1),
        messages: &["1 stale claim skipped"],
        ..BASE
    },
    Case {
        name: "the stale claim must match the filter",
        filter: "+spec01",
        nr: Some(4),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "nothing ready",
        filter: "+nothing",
        messages: &["nothing ready"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "a stale claim is its owner's own",
        owner: "agent9",
        nr: Some(6),
        messages: &["6 resumed: Review PR"],
        stale: &[],
        ..BASE
    },
    Case {
        name: "a human claim is someone else's",
        todo: "(B) Write docs +spec02\n\
               (A) Write parser started:2026-09-29T0800Z id:p\n",
        nr: Some(1),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 0,
        claimed: 1,
        ..BASE
    },
    Case {
        name: "the oldest own claim, by a bad stamp first",
        todo: "(B) A started:2026-09-29T0800Z owner:agent1\n\
               (A) B started:garbage owner:agent1\n\
               C started:2026-09-29T0700Z owner:agent1\n",
        owner: "agent1",
        nr: Some(2),
        messages: &["2 resumed: B"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "the oldest of the valid claims, ties in file order",
        todo: "A started:2026-09-29T0800Z owner:agent1\n\
               B started:2026-09-29T0700Z owner:agent1\n\
               C started:2026-09-29T0700Z owner:agent1\n",
        owner: "agent1",
        nr: Some(2),
        messages: &["2 resumed: B"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "an own claim that no longer matches",
        todo: "A +x started:2026-09-29T0800Z owner:agent1 id:a1\nB +y\n",
        owner: "agent1",
        filter: "+y",
        nr: Some(1),
        messages: &["a1 resumed: A", "a1 no longer matches the filter"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "an own claim whose id does not find it is named by line",
        todo: "A started:2026-09-29T0800Z owner:agent1 id:t\nB id:t\n",
        owner: "agent1",
        nr: Some(1),
        messages: &["1 resumed: A", "id:t is on 2 lines of todo.txt"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "an own claim that is blocked and later",
        todo: "A id:a1 dep:b t:2026-10-05 started:2026-09-29T0800Z owner:agent1\n\
               B id:b\n",
        owner: "agent1",
        nr: Some(1),
        messages: &[
            "a1 resumed: A",
            "a1 is blocked by id:b (B); work on the blocker or stop the claim",
            "a1 starts on 2026-10-05",
        ],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "an own claim on a cycle",
        todo: "A id:a1 dep:c dep:b started:2026-09-29T0800Z owner:agent1\n\
               B id:b dep:a1\nC\n",
        owner: "agent1",
        nr: Some(1),
        messages: &[
            "a1 resumed: A",
            "a1 is blocked by id:b (B) (dependency cycle); \
             use lsty undep id:a1 on id:b first, or stop the claim",
        ],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "every open task is held back",
        todo: "(A) Blocked dep:b\nLater t:2026-10-05\n\
               Claimed started:2026-09-29T0800Z owner:agent9\n\
               Human started:2026-09-29T0800Z\n\
               Blocker id:b dep:c\nOther id:c dep:b\n",
        messages: &[
            "nothing ready (3 tasks blocked, 1 task later, 2 tasks claimed)",
        ],
        stale: &[],
        later: 1,
        blocked: 3,
        claimed: 2,
        ..BASE
    },
    Case {
        name: "blocked tasks the filter does not match are not counted",
        todo: "(A) Waits +x dep:b\nOther +y id:b\nFree +z\n",
        filter: "+q",
        messages: &["nothing ready"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "blocked and later counts in both",
        todo: "Both +x dep:b t:2026-10-05\nOther +y id:b\n",
        filter: "+x",
        messages: &["nothing ready (1 task blocked, 1 task later)"],
        stale: &[],
        later: 1,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "a claimed blocked task is not counted",
        todo: "Waits dep:b started:2026-09-29T0800Z owner:agent9\n\
               Other id:b\n",
        filter: "Waits",
        messages: &["nothing ready (1 task claimed)"],
        stale: &[],
        later: 0,
        blocked: 0,
        claimed: 1,
        ..BASE
    },
    Case {
        name: "later tasks only",
        todo: "A +x t:2026-10-05\nB +x t:2026-10-06\n",
        filter: "+x",
        messages: &["nothing ready (2 tasks later)"],
        stale: &[],
        later: 2,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "a done line with a future start is not counted",
        todo: "x 2026-09-01 Finished t:2026-10-05\n",
        messages: &["nothing ready"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "a claimed later task is counted once, as claimed",
        todo: "A t:2026-10-05 started:2026-09-29T0800Z owner:agent9\n",
        messages: &["nothing ready (1 task claimed)"],
        stale: &[],
        later: 0,
        blocked: 0,
        claimed: 1,
        ..BASE
    },
    Case {
        name: "claimed by another worker, fresh",
        todo: "A +x started:2026-09-29T0800Z owner:agent9\n",
        messages: &["nothing ready (1 task claimed)"],
        stale: &[],
        later: 0,
        blocked: 0,
        claimed: 1,
        ..BASE
    },
    Case {
        name: "a stale claim is stale only, not claimed",
        todo: "A started:2026-09-29T0100Z owner:agent9\n",
        messages: &["nothing ready", "1 stale claim skipped"],
        stale: &[1],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "claimed tasks the filter does not match are not counted",
        todo: "A +x started:2026-09-29T0800Z owner:agent9\nB +y\n",
        filter: "+q",
        messages: &["nothing ready"],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
    Case {
        name: "a task is chosen while others are later or claimed",
        todo: "A t:2026-10-05\nB started:2026-09-29T0800Z owner:agent9\nC\n",
        nr: Some(3),
        messages: &[],
        stale: &[],
        later: 1,
        blocked: 0,
        claimed: 1,
        ..BASE
    },
    Case {
        name: "a task is chosen while others are blocked",
        todo: "(A) Waits dep:b\n(B) Free\nOther id:b\n",
        nr: Some(2),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "sort by due",
        todo: "(A) Late +x due:2026-10-09\nMid +x due:2026-10-02\n\
               Early +x due:2026-10-01\nNo due +x\n",
        sort: SortField::Due,
        nr: Some(3),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 0,
        ..BASE
    },
];

fn query(text: &str) -> Query {
    Query::parse(text).expect("query")
}

/// What `next` uses when no flag is given.
fn by_priority() -> NextParams {
    NextParams {
        filter: Query::default(),
        sort: SortField::Priority,
    }
}

#[test]
fn next_reads_the_first_ready_task() {
    for case in READS {
        let dir = folder(case.todo, None);
        let mut env = dir.env();
        env.actor = Actor::named(case.owner).expect("actor");
        let params = NextParams {
            filter: query(case.filter),
            sort: case.sort,
        };
        let got = next_read(&env, &params).expect(case.name);
        let nr = got
            .task
            .and_then(|id| got.snapshot.task(id))
            .map(|i| i.nr().get());
        assert_eq!(nr, case.nr, "{}", case.name);
        assert_eq!(got.messages(), said(case.messages), "{}", case.name);
        let stale: Vec<u32> =
            got.seen.stale.iter().map(|r| r.nr.get()).collect();
        assert_eq!(stale, case.stale, "{}", case.name);
        assert_eq!(got.seen.later, case.later, "{}", case.name);
        assert_eq!(got.seen.blocked, case.blocked, "{}", case.name);
        assert_eq!(got.seen.claimed, case.claimed, "{}", case.name);
        let resumed = case.messages.iter().any(|m| m.contains(" resumed: "));
        assert_eq!(got.seen.resumed, resumed, "{}", case.name);
        assert_eq!(dir.todo(), case.todo, "{}", case.name);
    }
}

#[test]
fn next_ignores_the_done_file() {
    let dir =
        folder("x 2026-09-28 Finished\n", Some("(A) Looks open\nOther\n"));
    let env = dir.env();
    let got = next_read(&env, &by_priority()).expect("next");
    assert_eq!(got.task, None);
    assert_eq!(got.messages(), said(&["nothing ready"]));
}

#[test]
fn start_claims_and_gives_an_id() {
    let dir = folder(L, None);
    let ids = Sequence::list(["k3f9"]);
    let mut env = dir.env();
    env.ids = &ids;
    env.actor = Actor::named("agent1").expect("actor");
    let params = NextParams {
        filter: query("+spec02"),
        sort: SortField::Priority,
    };
    let started = next_start(&env, &params).expect("start");
    assert!(!started.seen.resumed);
    let outcome = started.outcome;
    let todo = dir.todo();
    assert!(todo.contains(
        "(B) Write docs +spec02 started:2026-09-29T0900Z \
         owner:agent1 id:k3f9\n"
    ));
    assert_eq!(
        outcome.messages(),
        said(&[
            "2 is id:k3f9",
            "k3f9 started by agent1: Write docs",
            "1 stale claim skipped",
        ])
    );
    assert!(!outcome.no_op());
}

#[test]
fn start_again_returns_the_same_claim() {
    let dir = folder(L, None);
    let ids = Sequence::list(["k3f9"]);
    let mut env = dir.env();
    env.ids = &ids;
    env.actor = Actor::named("agent1").expect("actor");
    let params = NextParams {
        filter: query("+spec02"),
        sort: SortField::Priority,
    };
    next_start(&env, &params).expect("first");
    let after = dir.todo();
    let again = next_start(&env, &params).expect("second");
    assert!(again.seen.resumed);
    let again = again.outcome;
    assert_eq!(dir.todo(), after);
    assert!(again.no_op());
    assert_eq!(
        again.messages(),
        said(&["k3f9 resumed: Write docs", "1 stale claim skipped"])
    );
}

/// The line before and after `next --start` by agent1, what it says, and
/// whether it resumed a claim.
type Start = (&'static str, &'static str, &'static [&'static str], bool);

const STARTS: &[Start] = &[
    (
        "(B) Write docs started:2026-09-29T0900Z owner:agent1\n",
        "(B) Write docs started:2026-09-29T0900Z owner:agent1 id:k3f9\n",
        &["1 is id:k3f9", "k3f9 resumed: Write docs"],
        true,
    ),
    (
        "2026-01-01\n",
        "2026-09-29 2026-01-01 started:2026-09-29T0900Z owner:agent1 \
         id:k3f9\n",
        &["1 is id:k3f9", "k3f9 started by agent1: 2026-01-01"],
        false,
    ),
    // an id that does not find its task is replaced in place, as `lsty id`
    // does, and each `dep:` that found the line follows it
    (
        "(B) Write docs id:t\nOther id:t\nWaits dep:t\n",
        "(B) Write docs started:2026-09-29T0900Z owner:agent1 id:33ey\n\
         Other id:t\nWaits dep:33ey\n",
        &[
            "1 is now id:33ey (was id:t); 3 now waits for id:33ey",
            "33ey started by agent1: Write docs",
        ],
        false,
    ),
    // a twin that resumes and does not lead
    (
        "Other id:t\n(B) Write docs started:2026-09-29T0900Z owner:agent1 \
         id:t\nWaits dep:t\n",
        "Other id:t\n(B) Write docs started:2026-09-29T0900Z owner:agent1 \
         id:k3f9\nWaits dep:t\n",
        &["2 is now id:k3f9 (was id:t)", "k3f9 resumed: Write docs"],
        true,
    ),
    (
        "(B) Write docs id:old/key\n",
        "(B) Write docs started:2026-09-29T0900Z owner:agent1 id:h8wz\n",
        &[
            "1 is now id:h8wz (was id:old/key)",
            "h8wz started by agent1: Write docs",
        ],
        false,
    ),
];

#[test]
fn a_start_gives_the_id_and_the_claim_and_nothing_else_changes() {
    for &(todo, want, msgs, resumed) in STARTS {
        let dir = folder(todo, None);
        let ids = Sequence::list(["k3f9"]);
        let mut env = dir.env();
        env.ids = &ids;
        env.actor = Actor::named("agent1").expect("actor");
        let got = next_start(&env, &by_priority()).expect(todo);
        assert_eq!(dir.todo(), want);
        assert_eq!(got.outcome.messages(), said(msgs), "{todo}");
        assert_eq!(got.seen.resumed, resumed, "{todo}");
        // each message but the resumed one reports a change made
        let reports = msgs.len() - usize::from(resumed);
        assert_eq!(got.outcome.reports().len(), reports, "{todo}");
    }
}

#[test]
fn start_with_nothing_ready_writes_nothing() {
    let dir = folder("x 2026-09-28 Done\n", None);
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let got = next_start(&env, &by_priority()).expect("next");
    assert_eq!(got.outcome.tasks().len(), 0);
    assert!(got.outcome.no_op());
    assert_eq!(got.outcome.messages(), said(&["nothing ready"]));
    assert_eq!(dir.todo(), "x 2026-09-28 Done\n");
}

#[test]
fn start_says_how_many_are_blocked() {
    let todo = "Waits dep:b\nOther started:2026-09-29T0800Z id:b\n";
    let dir = folder(todo, None);
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let got = next_start(&env, &by_priority()).expect("next");
    assert_eq!(got.seen.blocked, 1);
    assert_eq!(
        got.outcome.messages(),
        said(&["nothing ready (1 task blocked, 1 task claimed)"])
    );
    assert_eq!(got.seen.claimed, 1);
    assert_eq!(dir.todo(), todo);
}

#[test]
fn start_skips_a_human_claim() {
    let todo =
        "(B) Write docs\n(A) Write parser started:2026-09-29T0800Z id:p\n";
    let dir = folder(todo, None);
    let ids = Sequence::list(["k3f9"]);
    let mut env = dir.env();
    env.ids = &ids;
    env.actor = Actor::named("agent1").expect("actor");
    let got = next_start(&env, &by_priority()).expect("next");
    let nrs: Vec<_> = got
        .outcome
        .tasks_after()
        .map(|i| (i.source(), i.nr().get()))
        .collect();
    assert_eq!(nrs, [(Source::Todo, 1)]);
}

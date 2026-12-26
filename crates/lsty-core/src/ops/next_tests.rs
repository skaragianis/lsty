use super::{
    Actor, NextParams, next_read, next_start,
    test_util::{Sequence, folder, said},
};
use crate::{
    errs::Source,
    list::{SortField, TaskId},
    query::Query,
};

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
    /// The number of the waiting task it ranks by, when not itself.
    lender: Option<u32>,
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
    lender: None,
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
        lender: Some(3),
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
        name: "the stale claim must match the filter, a lender need not",
        filter: "+spec01",
        nr: Some(4),
        lender: Some(3),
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
             use lsty undep id:a1 on id:b first",
        ],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "an own claim on a cycle whose id is one lsty may not write",
        todo: "A id:a+b dep:b started:2026-09-29T0800Z owner:agent1\n\
               B id:b dep:a+b\n",
        owner: "agent1",
        nr: Some(1),
        messages: &[
            "1 resumed: A",
            "1 is blocked by id:b (B) (dependency cycle); \
             use lsty id 1 --expect 'A' to give it a new id",
        ],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "an own claim on two cycles, no id finding the second blocker",
        todo: "A id:a1 dep:b dep:c/k started:2026-09-29T0800Z owner:agent1\n\
               B id:b dep:a1\nC id:c/k dep:a1\n",
        owner: "agent1",
        nr: Some(1),
        messages: &[
            "a1 resumed: A",
            "a1 is blocked by id:b (B), 3 (C) (dependency cycle); \
             use lsty id 3 --expect 'C' to give it a new id",
        ],
        stale: &[],
        later: 0,
        blocked: 2,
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
        name: "a blocker ranks by the letter of what waits on it",
        todo: "(A) Waits dep:b\n(B) Free\nOther id:b\n",
        nr: Some(3),
        lender: Some(1),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "a lender ranks its blocker before an earlier task",
        todo: "(B) Early\n(C) Blocker id:b\n(B) Mid\n(A) Big dep:b\n",
        nr: Some(2),
        lender: Some(4),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "only the priority sort lends",
        todo: "(B) Early\n(C) Blocker id:b\n(B) Mid\n(A) Big dep:b\n",
        sort: SortField::File,
        nr: Some(1),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "of two (A) lenders the earlier one's chain wins",
        todo: "(A) First dep:x\n(A) Second dep:y\nY id:y\nX id:x\n",
        nr: Some(4),
        lender: Some(1),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 2,
        ..BASE
    },
    Case {
        name: "a cycle that waits on a root lends to it",
        todo: "(B) Free\n(A) Loop id:c1 dep:c2 dep:r\nPool id:c2 dep:c1\n\
               Root id:r\n",
        nr: Some(4),
        lender: Some(2),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 2,
        ..BASE
    },
    Case {
        name: "a claimed task lends",
        todo: "(B) Free\n\
               (A) Held dep:r started:2026-09-29T0800Z owner:agent9\n\
               Root id:r\n",
        nr: Some(3),
        lender: Some(2),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 0,
        claimed: 1,
        ..BASE
    },
    Case {
        name: "a later task lends",
        todo: "(B) Free\n(A) Soon dep:r t:2026-10-05\nRoot id:r\n",
        nr: Some(3),
        lender: Some(2),
        messages: &[],
        stale: &[],
        later: 1,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "a task without a letter lends nothing",
        todo: "Waits dep:r\nFree\nRoot id:r\n",
        nr: Some(2),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "a lender ranks by its own place, not that of what it waits on",
        todo: "Root id:r\n(B) Free\n(B) Waits dep:r\n",
        nr: Some(2),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "when the best lender reaches nothing, the next by rank lends",
        todo: "(F) Free\n(B) Miss dep:c\n(E) Eee dep:y\n\
               (C) Two dep:d dep:e\n(D) Dee dep:x\nC id:c t:2026-10-05\n\
               D id:d t:2026-10-05\nE id:e t:2026-10-05\nY id:y\nX id:x\n",
        nr: Some(10),
        lender: Some(5),
        messages: &[],
        stale: &[],
        later: 3,
        blocked: 4,
        ..BASE
    },
    Case {
        name: "a lender that ranks after the chosen task lends nothing",
        todo: "(C) Free\n(B) Miss dep:c\n(D) Late dep:y\n\
               C id:c t:2026-10-05\nY id:y\n",
        nr: Some(1),
        messages: &[],
        stale: &[],
        later: 1,
        blocked: 2,
        ..BASE
    },
    Case {
        name: "the best of two lenders is named",
        todo: "(C) Free\n(B) Bee dep:r\n(A) Ace dep:r\nRoot id:r\n",
        nr: Some(4),
        lender: Some(3),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 2,
        ..BASE
    },
    Case {
        name: "a lender that ranks after the one found lends nothing",
        todo: "(D) Free\n(B) First dep:x\n(C) Second dep:y\nY id:y\nX id:x\n",
        nr: Some(5),
        lender: Some(2),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 2,
        ..BASE
    },
    Case {
        name: "of the blockers a lender reaches, the first in the file",
        todo: "(A) All dep:x dep:y dep:z\nY id:y\nX id:x\nZ id:z\n",
        nr: Some(2),
        lender: Some(1),
        messages: &[],
        stale: &[],
        later: 0,
        blocked: 1,
        ..BASE
    },
    Case {
        name: "a lender's claimed or later blocker is not chosen",
        todo: "(B) Free\n(A) Waits dep:r dep:s\n\
               Root id:r started:2026-09-29T0800Z owner:agent9\n\
               Soon id:s t:2026-10-05\n",
        nr: Some(1),
        messages: &[],
        stale: &[],
        later: 1,
        blocked: 1,
        claimed: 1,
        ..BASE
    },
    Case {
        name: "a resumed claim comes before a lent rank",
        todo: "(A) Waits dep:r\nRoot id:r\n\
               Mine started:2026-09-29T0800Z owner:agent1\n",
        owner: "agent1",
        nr: Some(3),
        messages: &["3 resumed: Mine"],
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
        let nr = |id: Option<TaskId>| {
            id.and_then(|id| got.snapshot.task(id))
                .map(|i| i.nr().get())
        };
        let chosen = (nr(got.task), got.lent_by().map(|l| l.1.nr.get()));
        assert_eq!(chosen, (case.nr, case.lender), "{}", case.name);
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
    // a blocker ranks by the letter of what waits on it
    (
        "(A) Waits dep:r\n(B) Free\nRoot id:r\n",
        "(A) Waits dep:r\n(B) Free\n\
         Root started:2026-09-29T0900Z owner:agent1 id:r\n",
        &["r started by agent1: Root"],
        false,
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
    // on a cycle, the hint names the claim by the id this write gave it
    (
        "A id:a+b dep:w started:2026-09-29T0800Z owner:agent1\n\
         B id:w dep:a+b\n",
        "A id:3p3n dep:w started:2026-09-29T0800Z owner:agent1\n\
         B id:w dep:3p3n\n",
        &[
            "1 is now id:3p3n (was id:a+b); id:w now waits for id:3p3n",
            "3p3n resumed: A",
            "3p3n is blocked by id:w (B) (dependency cycle); \
             use lsty undep id:3p3n on id:w first",
        ],
        true,
    ),
    // and where it waits for itself, on both sides
    (
        "A id:a+b dep:a+b started:2026-09-29T0800Z owner:agent1\n",
        "A id:3p3n dep:3p3n started:2026-09-29T0800Z owner:agent1\n",
        &[
            "1 is now id:3p3n (was id:a+b); id:3p3n now waits for id:3p3n",
            "3p3n resumed: A",
            "3p3n is blocked by 1 (A) (dependency cycle); \
             use lsty undep id:3p3n on id:3p3n first",
        ],
        true,
    ),
    (
        "A id:a dep:a started:2026-09-29T0800Z owner:agent1\nC id:a\n",
        "A id:bzzn dep:bzzn started:2026-09-29T0800Z owner:agent1\nC id:a\n",
        &[
            "1 is now id:bzzn (was id:a); id:bzzn now waits for id:bzzn",
            "bzzn resumed: A",
            "bzzn is blocked by 1 (A) (dependency cycle); \
             use lsty undep id:bzzn on id:bzzn first",
        ],
        true,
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
        // each message but one of the claim as it was reports a change made
        let was = [" resumed: ", " is blocked by "];
        let change = |m: &&&str| !was.iter().any(|w| m.contains(w));
        let reports = msgs.iter().filter(change).count();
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

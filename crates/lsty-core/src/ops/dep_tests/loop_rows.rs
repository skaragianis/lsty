//! The rows for writes to a task on a loop, and beside one, and for one that
//! closes a loop through a twin.

use super::{
    super::{PriPair, due, pri, stop},
    AddParams, CLOSED, Call, Case, Env, Error, HELD, Outcome, PLAIN,
    SELF_WAIT, Want, add, as_agent, cut, cycle, cycle_added, ok, parse_refs,
    step,
};
use crate::{
    list::SortField,
    ops::{NextParams, next_start},
    query::Query,
};

fn pri_a(env: &Env<'_>, refs: &[&str]) -> Result<Outcome, Error> {
    let pair = |r: &&str| PriPair {
        target: parse_refs(r).expect("refs").remove(0),
        priority: Some(crate::todotxt::Priority::A),
    };
    pri(env, &refs.iter().map(pair).collect::<Vec<_>>())
}

fn add_absent(env: &Env<'_>, texts: &[&str]) -> Result<Outcome, Error> {
    let params = AddParams {
        texts: texts.iter().map(|&t| t.into()).collect(),
        if_absent: true,
        ..AddParams::default()
    };
    add(env, &params)
}

fn claim_next(env: &Env<'_>) -> Result<Outcome, Error> {
    let params = NextParams {
        filter: Query::default(),
        sort: SortField::Priority,
    };
    next_start(env, &params).map(|started| started.outcome)
}

const FOUR_FIVE: Want = cut(
    "4 → 5 → 4 would be a dependency cycle",
    &[4, 5, 4],
    "use lsty undep 4 on 5 first",
);

pub(super) const ROWS: &[Case] = &[
    // one task on it refuses the whole write; none of its links is new
    Case {
        name: "a write to a task on a cycle is refused",
        todo: "A id:a dep:b\nB id:b dep:a started:2026-09-29T0800Z\nC\n",
        done: None,
        steps: &[
            step(Call::Run(|e| pri_a(e, &["1"])), HELD),
            step(Call::Run(|e| pri_a(e, &["3", "1"])), HELD),
            step(Call::Run(|e| due(e, &parse_refs("1")?, "2026-10-01")), HELD),
            step(Call::Tag("1", "+p"), HELD),
            step(Call::Append("1", "more"), HELD),
            as_agent(
                "agent1",
                Call::Append("1", "more"),
                cut(
                    "id:a → id:b → id:a is a dependency cycle",
                    &[1, 2, 1],
                    "use lsty undep id:a on id:b first",
                ),
            ),
            step(Call::Prepend("1", "more"), HELD),
            step(Call::Replace("1", "A more id:a dep:b"), HELD),
            step(
                Call::Run(|e| stop(e, &parse_refs("2")?, PLAIN)),
                cut(
                    "2 → 1 → 2 is a dependency cycle",
                    &[2, 1, 2],
                    "use lsty undep 2 on 1 first",
                ),
            ),
        ],
    },
    // each leaves the cycle for the next
    Case {
        name: "a write beside a cycle and a new id on it are written",
        todo: "A id:a/k dep:b\nB id:b dep:a/k\nC dep:a/k\n",
        done: None,
        steps: &[
            step(
                Call::Append("3", "more"),
                ok("A id:a/k dep:b\nB id:b dep:a/k\nC dep:a/k more\n"),
            ),
            step(
                Call::Id("1", Some("n")),
                ok("A id:n dep:b\nB id:b dep:n\nC dep:n more\n"),
            ),
        ],
    },
    Case {
        name: "a new id on a cycle that a dep: beside it named is written",
        todo: "A id:a/k dep:a/k dep:b\nB id:b dep:a/k\nC dep:new\n",
        done: None,
        steps: &[step(
            Call::Id("1", Some("new")),
            ok("A id:new dep:new dep:b\nB id:b dep:new\nC dep:new\n"),
        )],
    },
    // each done task was on a loop when read: the new id closes none
    Case {
        name: "a new id of a task on loops with two done ones is written",
        todo: "A id:a/k dep:b dep:c\nx 2026-09-28 B id:b dep:a/k\n\
               x 2026-09-28 C id:c dep:a/k\n",
        done: None,
        steps: &[step(
            Call::Id("1", Some("new")),
            ok("A id:new dep:b dep:c\nx 2026-09-28 B id:b dep:new\n\
                x 2026-09-28 C id:c dep:new\n"),
        )],
    },
    Case {
        name: "a new id two done tasks on a loop wait for is written",
        todo: "A id:a/k\nx 2026-09-28 B id:b dep:a/k dep:c\n\
               x 2026-09-28 C id:c dep:a/k dep:b\n",
        done: None,
        steps: &[step(
            Call::Id("1", Some("new")),
            ok("A id:new\nx 2026-09-28 B id:b dep:new dep:c\n\
                x 2026-09-28 C id:c dep:new dep:b\n"),
        )],
    },
    // more links go than are looked over for the next that stood
    Case {
        name: "del of nine tasks before the one on a cycle is written",
        todo: "A id:a/k dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:j \
               dep:k dep:b\nB id:b dep:a/k\nC id:c\nD id:d\nE id:e\n\
               F id:f\nG id:g\nH id:h\nI id:i\nJ id:j\nK id:k\n",
        done: None,
        steps: &[step(
            Call::Del("3,4,5,6,7,8,9,10,11", PLAIN),
            ok("A id:a/k dep:b\nB id:b dep:a/k\n\n\n\n\n\n\n\n\n\n"),
        )],
    },
    Case {
        name: "a new id its own dep: names, of a task on a cycle: refused",
        todo: "A id:a/k dep:b dep:new\nB id:b dep:a/k\n",
        done: None,
        steps: &[
            step(Call::Id("1", Some("new")), SELF_WAIT),
            step(Call::Run(|e| add_absent(e, &["A id:new"])), SELF_WAIT),
        ],
    },
    Case {
        name: "a new id a done task's own dep: names, on a cycle: refused",
        todo: "T\n",
        done: Some(
            "x 2026-09-01 A id:a/k dep:b dep:new\n\
             x 2026-09-01 B id:b dep:a/k\n",
        ),
        steps: &[step(
            Call::Id("done:1", Some("new")),
            cycle("done:1 → done:1 would be a dependency cycle", &[1, 1]),
        )],
    },
    // A's id is found by a link on no cycle; C's old wait for itself is
    // shorter than the cycle C's id closes
    Case {
        name: "new ids of two tasks on cycles, one closing another: refused",
        todo: "A id:a/k dep:b\nB id:b dep:a/k\n\
               C id:c/k dep:c/k dep:d\nD id:d dep:new\nE dep:n\n",
        done: None,
        steps: &[step(
            Call::Run(|e| add_absent(e, &["A id:n", "C id:new"])),
            cut(
                "3 → 4 → 3 would be a dependency cycle",
                &[3, 4, 3],
                "use lsty undep 3 on 3 4 first",
            ),
        )],
    },
    // A's id is found by E, which C leads to; no way back from A
    Case {
        name: "new ids of tasks that wait for themselves: the cycle closed",
        todo: "A id:a/k dep:a/k\nC id:c/k dep:c/k dep:d dep:e\n\
               D id:d dep:new\nE id:e dep:n\n",
        done: None,
        steps: &[step(
            Call::Run(|e| add_absent(e, &["A id:n", "C id:new"])),
            cut(
                "2 → 3 → 2 would be a dependency cycle",
                &[2, 3, 2],
                "use lsty undep 2 on 2 3 first",
            ),
        )],
    },
    // neither leads to the other; C is on cycles through done tasks alone,
    // and what waits for A's second id is on none; `nazm` is drawn from `a/k`
    Case {
        name: "new ids of tasks on cycles apart: that of either is found",
        todo: "A id:a/k dep:a/k dep:b\nB id:b dep:new dep:nazm\n\
               C id:c/k dep:o dep:d\nx 2026-09-01 O id:o dep:c/k\n\
               x 2026-09-01 D id:d dep:n\nW dep:m\n",
        done: None,
        steps: &[
            step(
                Call::Id("1,3", None),
                cut(
                    "1 → 2 → 1 would be a dependency cycle",
                    &[1, 2, 1],
                    "use lsty undep 1 on 1 2 first",
                ),
            ),
            step(
                Call::Run(|e| add_absent(e, &["A id:new", "C id:m"])),
                cut(
                    "1 → 2 → 1 would be a dependency cycle",
                    &[1, 2, 1],
                    "use lsty undep 1 on 1 2 first",
                ),
            ),
            step(
                Call::Run(|e| add_absent(e, &["A id:m", "C id:n"])),
                cut(
                    "3 → 5 → 3 would be a dependency cycle",
                    &[3, 5, 3],
                    "use lsty undep 3 on 5 first",
                ),
            ),
        ],
    },
    // W names in vain the id drawn for A, and A leads to W by way of X
    Case {
        name: "a drawn id a line named in vain closes a loop, two ids given",
        todo: "A id:a/k dep:a/k dep:x\nB id:b/k dep:b/k\nW id:w dep:nazm\n\
               X id:x dep:w\n",
        done: None,
        steps: &[step(
            Call::Id("1,2", None),
            cut(
                "1 → 4 → 3 → 1 would be a dependency cycle",
                &[1, 4, 3, 1],
                "use lsty undep 1 on 1 4 first",
            ),
        )],
    },
    // both are ends of the link to C's id: the cycle starts at the first
    Case {
        name: "a new id that an earlier task renewed waits for: from that one",
        todo: "A id:a/k dep:a/k dep:n\nC id:c/k dep:c/k dep:a/k\n",
        done: None,
        steps: &[step(
            Call::Run(|e| add_absent(e, &["A id:m", "C id:n"])),
            cycle("1 → 2 → 1 would be a dependency cycle", &[1, 2, 1]),
        )],
    },
    // T's own cycles are longer, V's id closes the one through W
    Case {
        name: "new ids of tasks on cycles: the shortest over a new link",
        todo: "T id:t/k dep:o dep:p dep:w\nO id:o dep:t/k\n\
               P id:p dep:q\nQ id:q dep:x\nX id:x dep:new\n\
               V id:v/k dep:t/k dep:r\nR id:r dep:v/k\nW id:w dep:n\n",
        done: None,
        steps: &[step(
            Call::Run(|e| add_absent(e, &["T id:new", "V id:n"])),
            cut(
                "1 → 8 → 6 → 1 would be a dependency cycle",
                &[1, 8, 6, 1],
                "use lsty undep 1 on 2 8 first",
            ),
        )],
    },
    // from T over the new link and back passes A twice
    Case {
        name: "new ids of tasks on cycles: a way round that meets itself",
        todo: "T id:t/k dep:a dep:p\nA id:a dep:t/k dep:n\n\
               C id:c/k dep:a dep:z\nZ id:z dep:c/k\nP id:p dep:q\n\
               Q id:q dep:r\nR id:r dep:s\nS id:s dep:new\n",
        done: None,
        steps: &[step(
            Call::Run(|e| add_absent(e, &["T id:new", "C id:n"])),
            cycle("2 → 3 → 2 would be a dependency cycle", &[2, 3, 2]),
        )],
    },
    // T closes one too and is before V and U, M is on none, N is on one of
    // its own
    Case {
        name: "new ids of a task on a cycle and one on none: the latter's",
        todo: "T id:t/k dep:o dep:p\nO id:o dep:t/k\nP id:p dep:new\n\
               V id:v/k dep:w\nW id:w dep:n\nY id:y dep:z\n\
               M id:m/k dep:t/k\nU id:u/k dep:h\nH id:h dep:l\n",
        done: None,
        steps: &[
            step(
                Call::Run(|e| add_absent(e, &["T id:new", "V id:n"])),
                FOUR_FIVE,
            ),
            step(
                Call::Run(|e| {
                    add_absent(e, &["T id:new", "V id:n", "N id:z dep:y"])
                }),
                FOUR_FIVE,
            ),
            step(
                Call::Run(|e| {
                    add_absent(e, &["T id:new", "V id:n", "U id:l"])
                }),
                FOUR_FIVE,
            ),
            step(
                Call::Run(|e| {
                    add_absent(e, &["T id:new", "M id:m", "U id:l"])
                }),
                cut(
                    "8 → 9 → 8 would be a dependency cycle",
                    &[8, 9, 8],
                    "use lsty undep 8 on 9 first",
                ),
            ),
            // T's id closes none: N, after it, is refused still
            step(
                Call::Run(|e| add_absent(e, &["T id:m", "N id:z dep:y"])),
                cycle_added(
                    "10 → 6 → 10 would be a dependency cycle",
                    &[10, 6, 10],
                    10,
                ),
            ),
        ],
    },
    // the tasks were on it, by a link to the id that A gives up
    Case {
        name: "a typed id that keeps a cycle by another dep: is one",
        todo: "A id:a dep:b\nB id:b dep:a dep:n\nZ id:a\n",
        done: None,
        steps: &[step(Call::Replace("1", "A id:n dep:b"), HELD)],
    },
    // the claim renews A's id, which Q's link follows
    Case {
        name: "a claim that renews an id on a cycle: is one, its hint ends it",
        todo: "A id:a/k dep:q\nx 2026-09-01 Q id:q dep:a/k\n",
        done: None,
        steps: &[
            as_agent(
                "agent1",
                Call::Run(claim_next),
                cut(
                    "1 → id:q → 1 is a dependency cycle",
                    &[1, 2, 1],
                    "use lsty id 1 --expect 'A' to give it a new id",
                ),
            ),
            as_agent(
                "agent1",
                Call::Id("1", None),
                ok("A id:nazm dep:q\nx 2026-09-01 Q id:q dep:nazm\n"),
            ),
            as_agent(
                "agent1",
                Call::Run(claim_next),
                ok("A id:nazm dep:q started:2026-09-29T0900Z owner:agent1\n\
                    x 2026-09-01 Q id:q dep:nazm\n"),
            ),
        ],
    },
    Case {
        name: "a new id that closes a cycle beside an old one is refused",
        todo: "A id:a/k dep:c\nC id:c dep:new\nD id:d dep:e\nE id:e dep:d\n",
        done: None,
        steps: &[step(Call::Id("1", Some("new")), CLOSED)],
    },
    // the hint cuts the old cycle too, which would refuse its undep
    Case {
        name: "a new id that closes a second cycle is refused for that one",
        todo: "A id:a/k dep:b dep:c\nB id:b dep:a/k\nC id:c dep:new\n",
        done: None,
        steps: &[
            step(
                Call::Id("1", Some("new")),
                cut(
                    "1 → 3 → 1 would be a dependency cycle",
                    &[1, 3, 1],
                    "use lsty undep 1 on 2 3 first",
                ),
            ),
            step(Call::Undep("1", "3"), HELD),
            step(
                Call::Undep("1", "2,3"),
                ok("A id:a/k\nB id:b dep:a/k\nC id:c dep:new\n"),
            ),
            step(
                Call::Id("1", Some("new")),
                ok("A id:new\nB id:b dep:new\nC id:c dep:new\n"),
            ),
        ],
    },
    Case {
        name: "a write that takes the cycle apart is written",
        todo: "A id:a dep:b\nB id:b dep:a\n",
        done: None,
        steps: &[step(
            Call::Replace("1", "A more id:a"),
            ok("A more id:a\nB id:b dep:a\n"),
        )],
    },
    // the list shows no cycle where a done task is on it
    Case {
        name: "a write to a task on a loop through a done one is written",
        todo: "A id:a dep:b\nx 2026-09-28 B id:b dep:a\nC id:c\n",
        done: None,
        steps: &[
            step(
                Call::Append("1", "more"),
                ok("A id:a dep:b more\nx 2026-09-28 B id:b dep:a\nC id:c\n"),
            ),
            step(
                Call::Append("1", "dep:b"),
                ok("A id:a dep:b more dep:b\nx 2026-09-28 B id:b dep:a\n\
                    C id:c\n"),
            ),
            step(
                Call::Append("1", "dep:c"),
                ok("A id:a dep:b more dep:b dep:c\n\
                    x 2026-09-28 B id:b dep:a\nC id:c\n"),
            ),
        ],
    },
    Case {
        name: "an id that closes a loop through a done task is refused",
        todo: "A id:a dep:b\nx 2026-09-28 B dep:a\n",
        done: None,
        steps: &[step(
            Call::Append("2", "id:b"),
            cut(
                "2 → 1 → 2 would be a dependency cycle",
                &[2, 1, 2],
                "use lsty undep 2 on 1 first",
            ),
        )],
    },
    Case {
        name: "undep of one of two cycles is refused, its hint takes both apart",
        todo: "A id:a dep:b dep:c\nB id:b dep:a\nC id:c dep:a\n",
        done: None,
        steps: &[
            step(
                Call::Undep("1", "2"),
                cut(
                    "1 → 3 → 1 is a dependency cycle",
                    &[1, 3, 1],
                    "use lsty undep 1 on 2 3 first",
                ),
            ),
            step(
                Call::Undep("1", "2,3"),
                ok("A id:a\nB id:b dep:a\nC id:c dep:a\n"),
            ),
        ],
    },
    // the todo file holds the link to the twin deleted, not to the other
    Case {
        name: "del of a twin whose archived one closes a loop says the undep \
               that lets it through",
        todo: "A id:a\nB id:b dep:a\n",
        done: Some("x 2026-09-28 A2 id:a dep:b\n"),
        steps: &[
            step(
                Call::Del("1", PLAIN),
                cut(
                    "done:1 → 2 → done:1 would be a dependency cycle",
                    &[1, 2, 1],
                    "use lsty undep 2 on 1 first",
                ),
            ),
            as_agent(
                "agent1",
                Call::Del("id:a", PLAIN),
                cut(
                    "done:1 → id:b → done:1 would be a dependency cycle",
                    &[1, 2, 1],
                    "use lsty undep id:b on id:a first",
                ),
            ),
            as_agent(
                "agent1",
                Call::Undep("id:b", "id:a"),
                ok("A id:a\nB id:b\n"),
            ),
            step(Call::Del("1", PLAIN), ok("\nB id:b\n")),
        ],
    },
    // an agent is told no number but that of the `lsty id` that ends it
    Case {
        name: "del that closes a loop through an id lsty may not write",
        todo: "A id:a\nB id:b dep:k/k\n",
        done: Some(
            "x 2026-09-28 A2 id:a dep:b\nx 2026-09-28 K id:k/k dep:a\n",
        ),
        steps: &[
            step(
                Call::Del("1", PLAIN),
                cut(
                    "done:1 → 2 → done:2 → done:1 would be a dependency cycle",
                    &[1, 2, 2, 1],
                    "use lsty undep 2 on done:2 first",
                ),
            ),
            as_agent(
                "agent1",
                Call::Del("id:a", PLAIN),
                cut(
                    "done:1 → id:b → done:2 → done:1 would be a dependency \
                     cycle",
                    &[1, 2, 2, 1],
                    "use lsty id done:2 --expect 'K' to give it a new id",
                ),
            ),
        ],
    },
];

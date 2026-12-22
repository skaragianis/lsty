//! The rows for writes to a task on a loop, and beside one, and for one that
//! closes a loop through a twin.

use super::{
    super::{PriPair, due, pri, stop},
    Call, Case, Env, Error, HELD, Outcome, PLAIN, as_agent, cut, ok,
    parse_refs, step,
};

fn pri_a(env: &Env<'_>, refs: &[&str]) -> Result<Outcome, Error> {
    let pair = |r: &&str| PriPair {
        target: parse_refs(r).expect("refs").remove(0),
        priority: Some(crate::todotxt::Priority::A),
    };
    pri(env, &refs.iter().map(pair).collect::<Vec<_>>())
}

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

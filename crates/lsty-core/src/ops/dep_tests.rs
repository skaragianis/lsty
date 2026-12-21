use super::{
    Actor, AddParams, ClaimOpts, Env, Outcome, add, append, del, dep, id,
    parse_refs, prepend, replace, tag,
    test_util::{Sequence, folder, parts, said},
    undep,
};
use crate::{
    errs::{
        Code, Error, Field, Id, Msg, Name, Nr, Part, Place, Source, lossy,
    },
    todotxt::Line,
};

const PLAIN: ClaimOpts = ClaimOpts { takeover: false };
const TAKEOVER: ClaimOpts = ClaimOpts { takeover: true };

/// One call.
#[derive(Clone, Copy)]
enum Call {
    /// Waiting, prerequisites, chosen id.
    Dep(&'static str, &'static str, Option<&'static str>),
    Undep(&'static str, &'static str),
    Del(&'static str, ClaimOpts),
    Tag(&'static str, &'static str),
    Append(&'static str, &'static str),
    Replace(&'static str, &'static str),
    /// Text, and the task it blocks.
    Add(&'static str, Option<&'static str>),
    Prepend(&'static str, &'static str),
    /// Targets, chosen id.
    Id(&'static str, Option<&'static str>),
}

/// What a call that succeeds gives; a field left at its default is not
/// checked.
#[derive(Clone, Copy)]
struct Done {
    file: &'static str,
    msgs: Option<&'static [&'static str]>,
    no_op: bool,
    changed: Option<&'static [u32]>,
    tasks: Option<&'static [u32]>,
    before: Option<&'static [u32]>,
    blocked: Option<bool>,
}

const DONE: Done = Done {
    file: "",
    msgs: None,
    no_op: false,
    changed: None,
    tasks: None,
    before: None,
    blocked: None,
};

/// What a call that fails gives.
#[derive(Clone, Copy)]
struct Refused {
    code: Code,
    hint: Option<&'static str>,
    message: Option<&'static str>,
    path: Option<&'static [u32]>,
}

const REFUSED: Refused = Refused {
    code: Code::Usage,
    hint: None,
    message: None,
    path: None,
};

#[derive(Clone, Copy)]
enum Want {
    Done(Done),
    Refused(Refused),
}

struct Step {
    actor: &'static str,
    call: Call,
    want: Want,
}

struct Case {
    name: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    steps: &'static [Step],
}

const fn step(call: Call, want: Want) -> Step {
    Step {
        actor: "",
        call,
        want,
    }
}

const fn as_agent(actor: &'static str, call: Call, want: Want) -> Step {
    Step { actor, call, want }
}

const fn ok(file: &'static str) -> Want {
    Want::Done(Done { file, ..DONE })
}

const fn said_ok(file: &'static str, msgs: &'static [&'static str]) -> Want {
    Want::Done(Done {
        file,
        msgs: Some(msgs),
        ..DONE
    })
}

const fn no_op(file: &'static str, msgs: &'static [&'static str]) -> Want {
    Want::Done(Done {
        file,
        msgs: Some(msgs),
        no_op: true,
        ..DONE
    })
}

const fn refused(code: Code) -> Want {
    Want::Refused(Refused { code, ..REFUSED })
}

const fn emptied(message: &'static str, hint: &'static str) -> Want {
    Want::Refused(Refused {
        code: Code::WrongState,
        message: Some(message),
        hint: Some(hint),
        ..REFUSED
    })
}

const fn cycle(message: &'static str, path: &'static [u32]) -> Want {
    Want::Refused(Refused {
        code: Code::Cycle,
        message: Some(message),
        path: Some(path),
        ..REFUSED
    })
}

/// The refusal of a `dep:` on an id that is on two lines of the file it
/// names.
const fn twinned(message: &'static str, hint: &'static str) -> Want {
    Want::Refused(Refused {
        code: Code::Ambiguous,
        message: Some(message),
        hint: Some(hint),
        path: None,
    })
}

const X2: Want = twinned(
    "id:x is on 2 lines, also on 2",
    "use lsty id 1 --expect 'A' to give one a new id",
);
const ALSO_ON_1: Want = twinned(
    "id:d is on 2 lines, also on 1",
    "use lsty id done:1 --expect 'D' to give one a new id",
);
const D2: &str = "x 2026-09-28 D id:d\nx 2026-09-28 E id:d\n";
const GONE1_NL: &str = "x 2026-09-28 A id:a\n";
const HELD2: &str = "A id:a started:2026-09-29T0800Z owner:agent2\n";
const HELD1_DEP: &str =
    "A id:a started:2026-09-29T0800Z owner:agent1\nB dep:a\n";

const DEP_ROWS: &[Case] = &[
    Case {
        name: "dep gives the prerequisite an id",
        todo: "A\nB\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            Want::Done(Done {
                file: "A id:aaaa\nB dep:aaaa\n",
                msgs: Some(&["1 is id:aaaa", "2 now waits for 1"]),
                changed: Some(&[1]),
                tasks: Some(&[2]),
                blocked: Some(true),
                ..DONE
            }),
        )],
    },
    Case {
        name: "dep keeps an existing id",
        todo: "A id:parser\nB\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            Want::Done(Done {
                file: "A id:parser\nB dep:parser\n",
                msgs: Some(&["2 now waits for 1"]),
                changed: Some(&[]),
                ..DONE
            }),
        )],
    },
    Case {
        name: "a prerequisite named twice counts once",
        todo: "A\nB\nC\n",
        done: None,
        steps: &[step(
            Call::Dep("3", "1,1", None),
            said_ok(
                "A id:aaaa\nB\nC dep:aaaa\n",
                &["1 is id:aaaa", "3 now waits for 1"],
            ),
        )],
    },
    Case {
        name: "dep again on a cycle is a no-op",
        todo: "A id:a dep:b\nB id:b dep:a\nC id:c dep:a\n",
        done: None,
        steps: &[
            step(
                Call::Dep("1", "2,3", None),
                cycle("1 → 3 → 1 would be a dependency cycle", &[1, 3, 1]),
            ),
            step(
                Call::Dep("1", "2", None),
                no_op(
                    "A id:a dep:b\nB id:b dep:a\nC id:c dep:a\n",
                    &["1 already waits for 2"],
                ),
            ),
        ],
    },
    Case {
        name: "a loop beside a held dep is said before the twin",
        todo: "A id:a dep:b\nB id:b dep:c\nC id:c\nD id:a\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "3,1", None),
            cycle("2 → 1 → 2 would be a dependency cycle", &[2, 1, 2]),
        )],
    },
    Case {
        name: "dep on itself again is a no-op",
        todo: "A id:a dep:a\n",
        done: None,
        steps: &[step(
            Call::Dep("1", "1", None),
            no_op("A id:a dep:a\n", &["1 already waits for 1"]),
        )],
    },
    Case {
        name: "dep again is a no-op",
        todo: "A id:parser\nB dep:parser\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            no_op("A id:parser\nB dep:parser\n", &["2 already waits for 1"]),
        )],
    },
    Case {
        name: "dep with a chosen id",
        todo: "A\nB\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", Some("parser")),
            said_ok(
                "A id:parser\nB dep:parser\n",
                &["1 is id:parser", "2 now waits for 1"],
            ),
        )],
    },
    Case {
        name: "dep with a chosen id that differs",
        todo: "A id:x1\nB\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", Some("parser")),
            refused(Code::WrongState),
        )],
    },
    Case {
        name: "dep for two waiting tasks",
        todo: "A\nB\nC\n",
        done: None,
        steps: &[step(
            Call::Dep("2,3", "1", None),
            said_ok(
                "A id:aaaa\nB dep:aaaa\nC dep:aaaa\n",
                &["1 is id:aaaa", "2 now waits for 1", "3 now waits for 1"],
            ),
        )],
    },
    Case {
        name: "dep on two prerequisites",
        todo: "A\nB\nC\n",
        done: None,
        steps: &[step(
            Call::Dep("3", "1,2", None),
            ok("A id:aaaa\nB id:bbbb\nC dep:aaaa dep:bbbb\n"),
        )],
    },
    Case {
        name: "dep on two with a chosen id",
        todo: "A\nB\nC\n",
        done: None,
        steps: &[step(
            Call::Dep("3", "1,2", Some("parser")),
            refused(Code::Usage),
        )],
    },
    Case {
        name: "dep that closes a loop says the shortest",
        todo: "A id:a dep:c dep:b\nC id:c dep:d\nD id:d dep:b\nB id:b\n",
        done: None,
        steps: &[step(
            Call::Dep("4", "1", None),
            cycle("4 → 1 → 4 would be a dependency cycle", &[4, 1, 4]),
        )],
    },
    Case {
        name: "dep on itself",
        todo: "A\n",
        done: None,
        steps: &[step(
            Call::Dep("1", "1", None),
            cycle("1 → 1 would be a dependency cycle", &[1, 1]),
        )],
    },
    Case {
        name: "a loop over a twin is said before the twin",
        todo: "A id:a dep:b\nB id:b\nC id:a\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            cycle("2 → 1 → 2 would be a dependency cycle", &[2, 1, 2]),
        )],
    },
    Case {
        name: "a later task's loop is said before the twin of the first",
        todo: "A\nB id:b\nC id:c dep:b\nD id:c\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2", "3", None),
            cycle("2 → 3 → 2 would be a dependency cycle", &[2, 3, 2]),
        )],
    },
    Case {
        name: "a twin on itself is said as a loop",
        todo: "A id:b\nC id:b\nE\n",
        done: None,
        steps: &[
            step(
                Call::Dep("1", "1", None),
                cycle("1 → 1 would be a dependency cycle", &[1, 1]),
            ),
            step(
                Call::Dep("3", "1,3", None),
                cycle("3 → 3 would be a dependency cycle", &[3, 3]),
            ),
        ],
    },
    Case {
        name: "a done task never waits for itself, nor closes a loop",
        todo: "x 2026-09-28 H id:h dep:b\nB id:b\n",
        done: Some("x 2026-09-28 D id:d dep:b\n"),
        steps: &[
            step(
                Call::Dep("1", "1", None),
                cycle("1 → 1 would be a dependency cycle", &[1, 1]),
            ),
            step(Call::Tag("1", "dep:h"), refused(Code::Cycle)),
            step(
                Call::Dep("2", "1", None),
                cycle("2 → 1 → 2 would be a dependency cycle", &[2, 1, 2]),
            ),
            step(Call::Tag("2", "dep:d"), refused(Code::Cycle)),
        ],
    },
    Case {
        name: "dep on a row whose id is on another line",
        todo: "A id:x\nB id:x\nC\n",
        done: None,
        steps: &[step(Call::Dep("3", "1", None), X2)],
    },
    Case {
        name: "a dep names the todo line, never its done copy",
        todo: "A id:d\nC\n",
        done: Some("x 2026-09-28 D id:d\n"),
        steps: &[
            step(
                Call::Dep("done:1", "done:1", None),
                refused(Code::WrongState),
            ),
            step(Call::Dep("2", "1", None), ok("A id:d\nC dep:d\n")),
            step(Call::Undep("2", "1"), ok("A id:d\nC\n")),
            step(Call::Tag("2", "dep:d"), ok("A id:d\nC dep:d\n")),
            step(Call::Dep("2", "done:1", None), ALSO_ON_1),
            step(Call::Undep("2", "done:1"), ALSO_ON_1),
        ],
    },
    Case {
        name: "a dep on a done copy counts and names every line of the id",
        todo: "A id:d\nB id:d\nC\n",
        done: Some(D2),
        steps: &[step(
            Call::Dep("3", "done:2", None),
            twinned(
                "id:d is on 4 lines, also on 1, 2, done:1",
                "use lsty id done:2 --expect 'E' to give one a new id",
            ),
        )],
    },
    Case {
        name: "dep on a done row whose id is on another done line",
        todo: "C\n",
        done: Some(D2),
        steps: &[step(
            Call::Dep("1", "done:1", None),
            twinned(
                "id:d is on 2 lines, also on done:2",
                "use lsty id done:1 --expect 'D' to give one a new id",
            ),
        )],
    },
    Case {
        name: "dep that closes a longer loop",
        todo: "A id:a dep:b\nB id:b dep:c\nC id:c\n",
        done: None,
        steps: &[step(
            Call::Dep("3", "1", None),
            cycle("3 → 1 → 2 → 3 would be a dependency cycle", &[3, 1, 2, 3]),
        )],
    },
    Case {
        name: "an old cycle does not refuse",
        todo: "A id:a dep:b\nB id:b dep:a\nC\nD\n",
        done: None,
        steps: &[step(
            Call::Dep("4", "3", None),
            ok("A id:a dep:b\nB id:b dep:a\nC id:aaaa\nD dep:aaaa\n"),
        )],
    },
    Case {
        name: "a dep on a task that is already on a cycle",
        todo: "A id:a dep:b\nB id:b dep:a\nC id:c\n",
        done: None,
        steps: &[step(
            Call::Dep("1", "3", None),
            said_ok(
                "A id:a dep:b dep:c\nB id:b dep:a\nC id:c\n",
                &["1 now waits for 3"],
            ),
        )],
    },
    Case {
        name: "tag that closes a loop",
        todo: "A id:a dep:b\nB id:b\n",
        done: None,
        steps: &[step(Call::Tag("2", "dep:a"), refused(Code::Cycle))],
    },
    Case {
        name: "append that closes a loop",
        todo: "A id:a dep:b\nB id:b\n",
        done: None,
        steps: &[step(Call::Append("2", "dep:a"), refused(Code::Cycle))],
    },
    Case {
        name: "replace that closes a loop, or starts a blocked task",
        todo: "A id:a dep:b dep:c\nB id:b\nC\n",
        done: None,
        steps: &[
            step(Call::Replace("2", "B dep:a"), refused(Code::Cycle)),
            step(
                Call::Replace("3", "C id:c dep:a started:2026-09-29T0800Z"),
                cycle("3 → 1 → 3 would be a dependency cycle", &[3, 1, 3]),
            ),
            step(
                Call::Replace("3", "C id:x dep:b started:2026-09-29T0800Z"),
                refused(Code::Blocked),
            ),
        ],
    },
    Case {
        name: "add that closes a loop",
        todo: "A id:a dep:b\n",
        done: None,
        steps: &[step(
            Call::Add("B id:b dep:a", None),
            cycle("2 → 1 → 2 would be a dependency cycle", &[2, 1, 2]),
        )],
    },
    Case {
        name: "an id a dep: named already brings in a loop: it is said",
        todo: "A dep:b\nB id:b dep:parser\n",
        done: None,
        steps: &[step(
            Call::Replace("1", "A dep:b id:parser"),
            said_ok(
                "A dep:b id:parser\nB id:b dep:parser\n",
                &[
                    "1 A dep:b id:parser",
                    "2 → 1 → 2 is now a dependency cycle",
                ],
            ),
        )],
    },
    Case {
        name: "prepend that closes a loop",
        todo: "A id:a dep:b\nB id:b\n",
        done: None,
        steps: &[step(Call::Prepend("2", "dep:a"), refused(Code::Cycle))],
    },
    Case {
        name: "a done prerequisite does not block",
        todo: "x 2026-09-28 A id:a\nB\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            Want::Done(Done {
                file: "x 2026-09-28 A id:a\nB dep:a\n",
                blocked: Some(false),
                ..DONE
            }),
        )],
    },
    Case {
        name: "a done-file prerequisite by id",
        todo: "B\n",
        done: Some(GONE1_NL),
        steps: &[step(Call::Dep("1", "id:a", None), ok("B dep:a\n"))],
    },
    Case {
        name: "a done-file prerequisite without an id",
        todo: "B\n",
        done: Some("x 2026-09-28 A\n"),
        steps: &[step(
            Call::Dep("1", "done:1", None),
            refused(Code::WrongState),
        )],
    },
    Case {
        name: "a done task without an id is given one as a prerequisite",
        todo: "x 2026-09-28 A\nB\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            ok("x 2026-09-28 A id:aaaa\nB dep:aaaa\n"),
        )],
    },
    Case {
        name: "a done task waits like any other",
        todo: "x 2026-09-28 A\nB id:b\n",
        done: None,
        steps: &[step(
            Call::Dep("1", "2", None),
            ok("x 2026-09-28 A dep:b\nB id:b\n"),
        )],
    },
    Case {
        name: "an archived task cannot wait",
        todo: "B id:b\n",
        done: Some("x 2026-09-28 A\n"),
        steps: &[step(
            Call::Dep("done:1", "1", None),
            Want::Refused(Refused {
                code: Code::WrongState,
                hint: Some("use lsty reopen done:1 first"),
                ..REFUSED
            }),
        )],
    },
    Case {
        name: "an archived prerequisite without an id is not given one",
        todo: "A\n",
        done: Some("x 2026-09-28 B\n"),
        steps: &[step(
            Call::Dep("1", "done:1", None),
            Want::Refused(Refused {
                code: Code::WrongState,
                hint: Some("use lsty reopen done:1 first"),
                ..REFUSED
            }),
        )],
    },
    Case {
        name: "a waiting task that is its own prerequisite is a cycle",
        todo: "A\nB\n",
        done: None,
        steps: &[step(Call::Dep("1,2", "1", None), refused(Code::Cycle))],
    },
];

const UNDEP_ROWS: &[Case] = &[
    Case {
        name: "undep on a row whose id is on another line",
        todo: "A id:x\nB id:x\nC dep:x\n",
        done: None,
        steps: &[step(
            Call::Undep("3", "2"),
            twinned(
                "id:x is on 2 lines, also on 1",
                "use lsty id 2 --expect 'B' to give one a new id",
            ),
        )],
    },
    Case {
        name: "undep",
        todo: "A id:a\nB dep:a dep:c\n",
        done: None,
        steps: &[step(
            Call::Undep("2", "1"),
            said_ok("A id:a\nB dep:c\n", &["2 no longer waits for 1"]),
        )],
    },
    Case {
        name: "undep without an id",
        todo: "A\nB\n",
        done: None,
        steps: &[step(
            Call::Undep("2", "1"),
            no_op("A\nB\n", &["2 does not wait for 1"]),
        )],
    },
    Case {
        name: "undep without that dep",
        todo: "A id:a\nB\n",
        done: None,
        steps: &[step(
            Call::Undep("2", "1"),
            no_op("A id:a\nB\n", &["2 does not wait for 1"]),
        )],
    },
    Case {
        name: "undep that would leave a task with no text",
        todo: "dep:q\n2026-01-01 dep:q\nQ id:q\n",
        done: None,
        steps: &[
            step(
                Call::Undep("1", "3"),
                emptied("1 would be empty", "use lsty del 1"),
            ),
            step(
                Call::Undep("2", "3"),
                emptied("2 would be empty", "use lsty del 2"),
            ),
        ],
    },
];

const DEL_ROWS: &[Case] = &[
    Case {
        name: "del blanks the line",
        todo: "A\nB\nC\n",
        done: None,
        steps: &[step(
            Call::Del("2", PLAIN),
            Want::Done(Done {
                file: "A\n\nC\n",
                msgs: Some(&["2 deleted"]),
                tasks: Some(&[]),
                before: Some(&[2]),
                ..DONE
            }),
        )],
    },
    Case {
        name: "del again",
        todo: "A\n\nC\n",
        done: None,
        steps: &[step(
            Call::Del("2", PLAIN),
            no_op("A\n\nC\n", &["2 already gone"]),
        )],
    },
    Case {
        name: "del empties a line of white space, still already gone",
        todo: "A\n \t\nC\n",
        done: None,
        steps: &[step(
            Call::Del("3,2,2", PLAIN),
            Want::Done(Done {
                file: "A\n\n\n",
                msgs: Some(&["3 deleted", "2 already gone", "2 already gone"]),
                before: Some(&[3]),
                ..DONE
            }),
        )],
    },
    Case {
        name: "del empties a last line of white space without a newline",
        todo: " ",
        done: None,
        steps: &[step(Call::Del("1", PLAIN), ok(""))],
    },
    Case {
        name: "del cascades, and a retry by id finds nothing",
        todo: "A id:a\nB dep:a\nC dep:a dep:x\n",
        done: None,
        steps: &[
            step(
                Call::Del("1", PLAIN),
                Want::Done(Done {
                    file: "\nB\nC dep:x\n",
                    msgs: Some(&["1 deleted; unblocked 2, 3"]),
                    changed: Some(&[2, 3]),
                    ..DONE
                }),
            ),
            step(Call::Del("id:a", PLAIN), refused(Code::NoTask)),
        ],
    },
    Case {
        name: "del whose cascade would leave a dependent with no text",
        todo: "Q id:q\n2026-01-01 dep:q\n",
        done: None,
        steps: &[
            step(
                Call::Del("1", PLAIN),
                emptied("2 would be empty", "use lsty del 2"),
            ),
            step(Call::Del("1,2", PLAIN), ok("\n\n")),
        ],
    },
    Case {
        name: "del keeps dependents when the id survives, and says a loop \
               its move to a done twin closes",
        todo: "A id:a\nx 2026-09-28 A2 id:a dep:b\nB dep:a id:b\n",
        done: None,
        steps: &[step(
            Call::Del("1", PLAIN),
            Want::Done(Done {
                file: "\nx 2026-09-28 A2 id:a dep:b\nB dep:a id:b\n",
                msgs: Some(&[
                    "1 deleted",
                    "3 → 2 → 3 is now a dependency cycle",
                ]),
                changed: Some(&[]),
                ..DONE
            }),
        )],
    },
    Case {
        name: "del keeps dependents when the done file has the id",
        todo: "A id:a\nB dep:a\n",
        done: Some(GONE1_NL),
        steps: &[step(Call::Del("1", PLAIN), ok("\nB dep:a\n"))],
    },
    Case {
        name: "del leaves done-file dependents",
        todo: "A id:a\n",
        done: Some("x 2026-09-28 B dep:a\n"),
        steps: &[step(Call::Del("1", PLAIN), ok("\n"))],
    },
    Case {
        name: "del of both ends",
        todo: "A id:a\nB dep:a\n",
        done: None,
        steps: &[step(
            Call::Del("1,2", PLAIN),
            said_ok("\n\n", &["1 deleted", "2 deleted"]),
        )],
    },
    Case {
        name: "del of a done task",
        todo: "x 2026-09-28 A\n",
        done: None,
        steps: &[step(Call::Del("1", PLAIN), ok("\n"))],
    },
    Case {
        name: "del of an archived task",
        todo: "A\n",
        done: Some("x 2026-09-28 B\n"),
        steps: &[step(
            Call::Del("done:1", PLAIN),
            Want::Refused(Refused {
                code: Code::WrongState,
                hint: Some("use lsty reopen done:1 first"),
                ..REFUSED
            }),
        )],
    },
    Case {
        name: "del with a missing reference",
        todo: "A\nB\n",
        done: None,
        steps: &[step(Call::Del("1,9", PLAIN), refused(Code::NoTask))],
    },
];

const BLOCKED_2: Want = Want::Refused(Refused {
    code: Code::Blocked,
    message: Some("task 2 is blocked by 1 (A)"),
    hint: Some("finish what it waits for first"),
    ..REFUSED
});

const CLAIM_ROWS: &[Case] = &[
    Case {
        name: "agent dep on a task it shares names the other owner",
        todo: "A id:a started:2026-09-29T0800Z owner:agent1 owner:agent2\n\
               B id:b\n",
        done: None,
        steps: &[as_agent(
            "agent1",
            Call::Dep("id:a", "id:b", None),
            said_ok(
                "A id:a dep:b\nB id:b\n",
                &[
                    "a now waits for b",
                    "a stopped: waits for b (was claimed by agent2)",
                ],
            ),
        )],
    },
    Case {
        name: "a replace that stops its task names the claim it held",
        todo: "A id:a\nB started:2026-09-29T0800Z owner:agent2\n",
        done: None,
        steps: &[step(
            Call::Replace(
                "2",
                "B dep:a started:2026-09-29T0900Z owner:agent3",
            ),
            said_ok(
                "A id:a\nB dep:a\n",
                &[
                    "2 B dep:a",
                    "2 stopped: waits for 1 (was claimed by agent2)",
                ],
            ),
        )],
    },
    Case {
        name: "a replace that gives a blocked task a new claim is refused, \
               one that keeps it is written",
        todo: "A id:a\nB dep:a started:2026-09-29T0800Z owner:agent2\n",
        done: None,
        steps: &[
            step(
                Call::Replace(
                    "2",
                    "B dep:a started:2026-09-29T0900Z owner:agent3",
                ),
                BLOCKED_2,
            ),
            // The claim is its owners too.
            step(
                Call::Replace(
                    "2",
                    "B dep:a started:2026-09-29T0800Z owner:agent3",
                ),
                BLOCKED_2,
            ),
            // The claim it keeps stays, as the line held it.
            step(
                Call::Replace(
                    "2",
                    "B more owner:agent2 dep:a started:2026-09-29T0800Z",
                ),
                said_ok(
                    "A id:a\nB more owner:agent2 dep:a \
                     started:2026-09-29T0800Z\n",
                    &[
                        "2 B more owner:agent2 dep:a started:2026-09-29T0800Z",
                        "2 is claimed by agent2",
                    ],
                ),
            ),
        ],
    },
    Case {
        name: "agent del of a claimed task",
        todo: HELD2,
        done: None,
        steps: &[
            as_agent(
                "agent1",
                Call::Del("id:a", PLAIN),
                refused(Code::Claimed),
            ),
            as_agent(
                "agent1",
                Call::Del("id:a", TAKEOVER),
                said_ok("\n", &["a deleted", "a taken over from agent2"]),
            ),
        ],
    },
    Case {
        name: "human del of an agent's task",
        todo: HELD1_DEP,
        done: None,
        steps: &[step(
            Call::Del("1", PLAIN),
            said_ok(
                "\nB\n",
                &["1 deleted; unblocked 2", "1 was claimed by agent1"],
            ),
        )],
    },
    Case {
        name: "an agent's del frees a dependent another agent holds",
        todo: "A id:a started:2026-09-29T0800Z owner:agent1\n\
               B dep:a started:2026-09-29T0800Z owner:agent2\n",
        done: None,
        steps: &[as_agent(
            "agent1",
            Call::Del("id:a", PLAIN),
            Want::Done(Done {
                file: "\nB started:2026-09-29T0800Z owner:agent2\n",
                msgs: Some(&["a deleted; unblocked 2"]),
                changed: Some(&[2]),
                ..DONE
            }),
        )],
    },
    Case {
        name: "a dependent whose text would start like a stamp is dated when its dep goes",
        todo: "A id:a\ndep:a x marks spot\n",
        done: None,
        steps: &[step(
            Call::Del("1", PLAIN),
            Want::Done(Done {
                file: "\n2026-09-29 x marks spot\n",
                msgs: Some(&["1 deleted; unblocked 2"]),
                changed: Some(&[2]),
                ..DONE
            }),
        )],
    },
    Case {
        name: "a done dependent is dated by its own completion, never after it",
        todo: "A id:a\nx 2026-09-28 dep:a 2026-01-01 B\n",
        done: None,
        steps: &[step(
            Call::Del("1", PLAIN),
            ok("\nx 2026-09-28 2026-09-28 2026-01-01 B\n"),
        )],
    },
    Case {
        name: "a done dependent with no completion date keeps the dep: that \
               holds its text off a stamp, and is not said",
        todo: "A id:a\nx dep:a 2026-01-01 B\nx dep:a C\n",
        done: None,
        steps: &[step(
            Call::Del("1", PLAIN),
            Want::Done(Done {
                file: "\nx dep:a 2026-01-01 B\nx C\n",
                msgs: Some(&["1 deleted; unblocked 3"]),
                changed: Some(&[3]),
                ..DONE
            }),
        )],
    },
    Case {
        name: "a write that blocks a started task stops it",
        todo: "A id:a\nB id:b started:2026-09-29T0800Z\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            said_ok(
                "A id:a\nB id:b dep:a\n",
                &["2 now waits for 1", "2 stopped: waits for 1"],
            ),
        )],
    },
    Case {
        name: "a typed dep: stops the claim, a text edit of its own too",
        todo: "A id:a\nB started:2026-09-29T0800Z\nC started:2026-09-29T0800Z owner:agent1\n",
        done: None,
        steps: &[
            step(
                Call::Tag("2", "dep:a"),
                said_ok(
                    "A id:a\nB dep:a\nC started:2026-09-29T0800Z owner:agent1\n",
                    &["2 tagged dep:a", "2 stopped: waits for 1"],
                ),
            ),
            as_agent(
                "agent1",
                Call::Replace(
                    "3",
                    "C started:2026-09-29T0800Z owner:agent1 dep:a",
                ),
                said_ok(
                    "A id:a\nB dep:a\nC dep:a\n",
                    &["3 C dep:a", "3 stopped: waits for 1"],
                ),
            ),
        ],
    },
    Case {
        name: "an added task that gives a dangling dep its task stops it",
        todo: "B dep:a started:2026-09-29T0800Z\n",
        done: None,
        steps: &[step(
            Call::Add("A id:a", None),
            said_ok(
                "B dep:a\n2026-09-29 A id:a\n",
                &["2 added as id:a: A", "1 stopped: waits for 2"],
            ),
        )],
    },
    Case {
        name: "a task blocked by an added one whose text would start like a stamp is dated",
        todo: "2026-01-01\n",
        done: None,
        steps: &[step(
            Call::Add("Pre", Some("1")),
            ok("2026-09-29 2026-01-01 dep:aaaa\n2026-09-29 Pre id:aaaa\n"),
        )],
    },
    Case {
        name: "a done task with no completion date blocked by an added one takes the dep: in front of a stamp-like text",
        todo: "x (B)\n",
        done: None,
        steps: &[step(
            Call::Add("Pre", Some("1")),
            ok("x dep:aaaa (B)\n2026-09-29 Pre id:aaaa\n"),
        )],
    },
    Case {
        name: "a done task with no completion date takes a drawn id in front of a stamp-like text",
        todo: "x 2026-01-01\nx (B)\nx x\nx 2026-01-01 A\n",
        done: None,
        steps: &[step(
            Call::Id("1,2,3,4", None),
            ok(
                "x id:aaaa 2026-01-01\nx id:bbbb (B)\nx x id:cccc\nx 2026-01-01 A id:dddd\n",
            ),
        )],
    },
    Case {
        name: "a tagged id that gives a dangling dep its task stops it",
        todo: "A\nB dep:a started:2026-09-29T0800Z\nC dep:a started:2026-09-29T0800Z\n",
        done: None,
        steps: &[step(
            Call::Tag("1", "id:a"),
            said_ok(
                "A id:a\nB dep:a\nC dep:a\n",
                &[
                    "1 tagged id:a",
                    "2 stopped: waits for 1",
                    "3 stopped: waits for 1",
                ],
            ),
        )],
    },
    Case {
        name: "a task already started and blocked is left alone",
        todo: "A id:a\nB dep:a started:2026-09-29T0800Z\nC\n",
        done: None,
        steps: &[step(
            Call::Tag("3", "x:1"),
            said_ok(
                "A id:a\nB dep:a started:2026-09-29T0800Z\nC x:1\n",
                &["3 tagged x:1"],
            ),
        )],
    },
];

fn call(env: &Env<'_>, what: Call) -> Result<Outcome, Error> {
    let refs = parse_refs;
    match what {
        Call::Dep(waiting, on, chosen) => {
            dep(env, &refs(waiting)?, &refs(on)?, chosen)
        }
        Call::Undep(waiting, on) => undep(env, &refs(waiting)?, &refs(on)?),
        Call::Del(targets, claim) => del(env, &refs(targets)?, claim),
        Call::Tag(targets, text) => {
            tag(env, &refs(targets)?, &[text.to_owned()])
        }
        Call::Append(targets, text) => append(env, &refs(targets)?, text),
        Call::Replace(targets, text) => {
            replace(env, &refs(targets)?, text, PLAIN)
        }
        Call::Add(text, blocks) => add(
            env,
            &AddParams {
                texts: vec![text.to_owned()],
                blocks: blocks.map(refs).transpose()?.map(|mut t| t.remove(0)),
                ..AddParams::default()
            },
        ),
        Call::Prepend(targets, text) => prepend(env, &refs(targets)?, text),
        Call::Id(targets, chosen) => id(env, &refs(targets)?, chosen),
    }
}

fn nrs<'a>(tasks: impl Iterator<Item = &'a crate::list::Task>) -> Vec<u32> {
    tasks.map(|task| task.nr().get()).collect()
}

fn check_done(at: &str, out: &Outcome, want: &Done, file: &str) {
    assert_eq!(file, want.file, "{at}");
    if let Some(msgs) = want.msgs {
        assert_eq!(out.messages(), said(msgs), "{at}");
    }
    assert_eq!(out.no_op(), want.no_op, "{at}");
    assert!(!out.renumbered(), "{at}");
    check_lists(at, out, want);
}

fn check_lists(at: &str, out: &Outcome, want: &Done) {
    let changed = out.changed().iter().filter_map(|i| out.after().task(*i));
    let lists = [
        ("changed", want.changed, nrs(changed)),
        ("tasks", want.tasks, nrs(out.tasks_after())),
        ("before", want.before, nrs(out.tasks_before())),
    ];
    for (what, wanted, got) in lists {
        if let Some(wanted) = wanted {
            assert_eq!(got, wanted, "{at} {what}");
        }
    }
    if let Some(blocked) = want.blocked {
        let first = out.tasks_after().next().map(crate::list::Task::blocked);
        assert_eq!(first, Some(blocked), "{at} blocked");
    }
}

fn path_nrs(err: &Error) -> Option<Vec<u32>> {
    let Some(Field::Refs(refs)) = err.field("path") else {
        return None;
    };
    Some(refs.iter().map(|r| r.nr.get()).collect())
}

fn check_refused(at: &str, err: &Error, want: &Refused, read: &str) {
    let (code, message, hint) = parts(err);
    assert_eq!(code, want.code, "{at}: {err:?}");
    if let Some(hint_want) = want.hint {
        assert_eq!(hint, hint_want, "{at}");
    }
    if let Some(message_want) = want.message {
        assert_eq!(message, message_want, "{at}");
    }
    let read: Vec<&str> = read.lines().collect();
    check_read_ids(at, err, &read);
    if let Some(path) = want.path {
        assert_eq!(path_nrs(err).as_deref(), Some(path), "{at} path");
        assert!(err.task().is_some(), "{at}");
        check_path_names(at, err, path, &read);
    }
}

/// The tasks a message names.
fn names(msg: &Msg) -> Vec<Name> {
    let parts = msg.parts().into_iter();
    parts
        .filter_map(|p| match p {
            Part::Name(n) => Some(n),
            Part::Text(_) | Part::Lsty => None,
        })
        .collect()
}

/// A refusal names a line of todo.txt read by no id, or by the one it was
/// read with: the write that would have given it another is refused.
fn check_read_ids(at: &str, err: &Error, read: &[&str]) {
    let msgs = err.said().into_iter().chain(err.hint_said());
    for n in msgs.flat_map(names) {
        if let (Source::Todo, Some(Place::Read(nr))) = (n.source, n.place) {
            let had = read_id(read[nr.index()]);
            let id = n.id.as_ref().map(Id::as_str);
            assert!(id.is_none() || id == had.as_deref(), "{at} {n:?}");
        }
    }
}

/// The id a line of the list read holds.
fn read_id(line: &str) -> Option<String> {
    Line::parse(line.as_bytes()).tags().id.map(lossy)
}

/// The refusal names every task of the path, by its line in the list
/// `read` unless the write added it, and in its `path` by the id the line
/// was read with: a refused write gives no line an id. No line moves, and
/// an add appends, so a step numbered past `read` is an added line.
fn check_path_names(at: &str, err: &Error, path: &[u32], read: &[&str]) {
    let names = names(err.said().expect("names the path"));
    assert_eq!(names.len(), path.len(), "{at} names");
    let Some(Field::Refs(refs)) = err.field("path") else {
        panic!("{at} no path");
    };
    for ((n, r), &p) in names.into_iter().zip(refs).zip(path) {
        let line = read.get(p as usize - 1);
        let want = line.map(|_| Place::Read(Nr::new(p).unwrap()));
        assert!(n.place == want, "{at} {n:?}");
        if let Some(line) = line {
            assert_eq!(r.id, read_id(line), "{at} {r:?}");
        }
    }
}

fn run_case(case: &Case) {
    let dir = folder(case.todo, case.done);
    let ids = Sequence::letters();
    for (n, step) in case.steps.iter().enumerate() {
        let mut env = dir.env();
        env.ids = &ids;
        env.actor = Actor::named(step.actor).expect("actor");
        let before = dir.todo();
        let at = format!("{} step {n}", case.name);
        match (call(&env, step.call), &step.want) {
            (Ok(out), Want::Done(want)) => {
                check_done(&at, &out, want, &dir.todo());
            }
            (Err(err), Want::Refused(want)) => {
                check_refused(&at, &err, want, &before);
                assert_eq!(dir.todo(), before, "{at}: the file changed");
            }
            (Ok(out), Want::Refused(_)) => {
                panic!("{at}: succeeded: {:?}", out.messages())
            }
            (Err(err), Want::Done(_)) => panic!("{at}: failed: {err:?}"),
        }
        if let Some(done) = case.done {
            assert_eq!(dir.done(), done, "{at}: the done file changed");
        }
    }
}

#[test]
fn dep_rows() {
    DEP_ROWS.iter().for_each(run_case);
}

#[test]
fn undep_rows() {
    UNDEP_ROWS.iter().for_each(run_case);
}

#[test]
fn del_rows() {
    DEL_ROWS.iter().for_each(run_case);
}

#[test]
fn claim_and_cascade_rows() {
    CLAIM_ROWS.iter().for_each(run_case);
}

#[test]
fn the_cascade_keeps_line_endings_and_bytes_it_does_not_touch() {
    let dir = folder("", None);
    let todo = b"A id:a\r\nB dep:a caf\xe9\r\nC dep:z\xff\r\n";
    std::fs::write(&dir.found.todo, todo).expect("write");
    let out =
        del(&dir.env(), &parse_refs("1").expect("refs"), PLAIN).expect("del");
    let got = std::fs::read(&dir.found.todo).expect("read");
    assert_eq!(got, b"\r\nB caf\xe9\r\nC dep:z\xff\r\n");
    assert_eq!(out.messages(), said(&["1 deleted; unblocked 2"]));
}

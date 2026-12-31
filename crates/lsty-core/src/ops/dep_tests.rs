use super::{
    Actor, AddParams, ClaimOpts, Env, Outcome, add, append, del, dep, id,
    parse_refs, prepend, reopen, replace, tag,
    test_util::{
        Counted, Sequence, counted, folder, grows_linearly, parts, said,
    },
    undep, untag,
};
use crate::{
    errs::{Code, Error, Field, Id, Msg, Name, Place, Source, lossy},
    todotxt::Line,
};

mod loop_rows;
mod many_links;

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
    /// Text, above this task (the top when none), and the task it blocks.
    AddAbove(&'static str, Option<&'static str>, Option<&'static str>),
    Prepend(&'static str, &'static str),
    /// Targets, chosen id.
    Id(&'static str, Option<&'static str>),
    /// Any other write.
    Run(Write),
}

type Write = fn(&Env<'_>) -> Result<Outcome, Error>;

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
    /// The line the task the write would add would have.
    added: Option<u32>,
}

const REFUSED: Refused = Refused {
    code: Code::Usage,
    hint: None,
    message: None,
    path: None,
    added: None,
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

/// [`said_ok`], and the write changes the lines `changed` besides the task it
/// is about.
const fn said_beside(
    changed: &'static [u32],
    file: &'static str,
    msgs: &'static [&'static str],
) -> Want {
    Want::Done(Done {
        file,
        msgs: Some(msgs),
        changed: Some(changed),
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

/// A loop a link of which the todo file held, which `hint` cuts.
const fn cut(
    message: &'static str,
    path: &'static [u32],
    hint: &'static str,
) -> Want {
    Want::Refused(Refused {
        code: Code::Cycle,
        message: Some(message),
        path: Some(path),
        hint: Some(hint),
        ..REFUSED
    })
}

/// A loop through the task the write would add at line `added`.
const fn cycle_added(
    message: &'static str,
    path: &'static [u32],
    added: u32,
) -> Want {
    Want::Refused(Refused {
        code: Code::Cycle,
        message: Some(message),
        path: Some(path),
        added: Some(added),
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
        ..REFUSED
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
const TODO_D2: Want = twinned(
    "id:d is on 2 lines",
    "use lsty id 1 --expect 'A' to give one a new id",
);
const D2: &str = "x 2026-09-28 D id:d\nx 2026-09-28 E id:d\n";
const SELF_WAIT: Want = cycle("1 → 1 would be a dependency cycle", &[1, 1]);
const GONE1_NL: &str = "x 2026-09-28 A id:a\n";
const HELD2: &str = "A id:a started:2026-09-29T0800Z owner:agent2\n";
const HELD1_DEP: &str =
    "A id:a started:2026-09-29T0800Z owner:agent1\nB dep:a\n";

const ONE_FILE_AT_A_TIME: Want = Want::Refused(Refused {
    message: Some(
        "repair the ids of the todo file and of the done file in separate \
         calls",
    ),
    ..REFUSED
});

/// The refusal of a write to task 1, on a cycle with task 2.
const HELD: Want = cut(
    "1 → 2 → 1 is a dependency cycle",
    &[1, 2, 1],
    "use lsty undep 1 on 2 first",
);

/// The refusal of an id that makes the wait of task 2 for it close a loop.
const CLOSED: Want = cut(
    "1 → 2 → 1 would be a dependency cycle",
    &[1, 2, 1],
    "use lsty undep 1 on 2 first",
);

/// The refusal of a write that makes the wait of task 3 lead to task 2.
const TWIN: Want = cut(
    "2 → 3 → 2 would be a dependency cycle",
    &[2, 3, 2],
    "use lsty undep 2 on 3 first",
);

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
            said_beside(
                &[],
                "A id:parser\nB dep:parser\n",
                &["2 now waits for 1"],
            ),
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
        name: "of a held link and a new one on loops as short, the first given \
               is named",
        todo: "A id:a dep:b\nB id:b dep:a\nC id:c dep:a\n",
        done: None,
        steps: &[
            step(
                Call::Dep("1", "2,3", None),
                cycle("1 → 2 → 1 is a dependency cycle", &[1, 2, 1]),
            ),
            step(
                Call::Dep("1", "3,2", None),
                cycle("1 → 3 → 1 would be a dependency cycle", &[1, 3, 1]),
            ),
        ],
    },
    Case {
        name: "dep again on no cycle with a new dep",
        todo: "A id:a dep:c\nB id:b dep:a\nC id:c\nD id:d\n",
        done: None,
        steps: &[
            step(
                Call::Dep("1", "3,2", None),
                cycle("1 → 2 → 1 would be a dependency cycle", &[1, 2, 1]),
            ),
            step(
                Call::Dep("1", "3,4", None),
                said_ok(
                    "A id:a dep:c dep:d\nB id:b dep:a\nC id:c\nD id:d\n",
                    &["1 already waits for 3", "1 now waits for 4"],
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
        name: "a loop of the second task is said when the first holds a dep",
        todo: "P id:p dep:t\nQ id:q\nT1 dep:p\nT2 id:t dep:q\nX id:p\n",
        done: None,
        steps: &[step(
            Call::Dep("3,4", "1,2", None),
            cycle("4 → 1 → 4 would be a dependency cycle", &[4, 1, 4]),
        )],
    },
    Case {
        name: "dep on itself again is refused as the cycle",
        todo: "A id:a dep:a\n",
        done: None,
        steps: &[step(
            Call::Dep("1", "1", None),
            cycle("1 → 1 is a dependency cycle", &[1, 1]),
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
        name: "a walk is shared by the tasks that gain the same prerequisites",
        todo: "A id:a dep:b dep:c\nB id:b dep:a\nC id:c\nD id:d\nE\nF id:a\n",
        done: None,
        steps: &[
            step(
                Call::Dep("3,2", "1,4", None),
                cycle("3 → 1 → 3 would be a dependency cycle", &[3, 1, 3]),
            ),
            // the first task has no loop; the second holds a prerequisite
            // that leads to it, said before the twin
            step(
                Call::Dep("5,2", "1,4", None),
                cycle("2 → 1 → 2 is a dependency cycle", &[2, 1, 2]),
            ),
        ],
    },
    Case {
        name: "the first task by place names its loop across sets",
        todo: "A id:a dep:x\nC id:c dep:y\nX id:x dep:c\nY id:y dep:a\n",
        done: None,
        steps: &[
            step(
                Call::Dep("1,2", "3,4", None),
                cycle("1 → 4 → 1 would be a dependency cycle", &[1, 4, 1]),
            ),
            // the prerequisite that loops to the second task given last
            step(
                Call::Dep("1,2", "4,3", None),
                cycle("1 → 4 → 1 would be a dependency cycle", &[1, 4, 1]),
            ),
            // a task holding some is named before one holding none
            step(
                Call::Dep("2,3", "3,4", None),
                cycle("2 → 3 → 2 would be a dependency cycle", &[2, 3, 2]),
            ),
        ],
    },
    Case {
        // Z, on no loop, is given first; then a task holding none is named
        // before one holding some
        name: "the first task by place names its loop, read past one",
        todo: "A id:a\nB id:b dep:x\nX id:x dep:a\nY id:y dep:b\nZ\n",
        done: None,
        steps: &[
            step(
                Call::Dep("1,2", "3,4", None),
                cycle("1 → 3 → 1 would be a dependency cycle", &[1, 3, 1]),
            ),
            step(
                Call::Dep("5,1,2", "3,4", None),
                cycle("1 → 3 → 1 would be a dependency cycle", &[1, 3, 1]),
            ),
        ],
    },
    Case {
        // the first task holds P, which alone reaches the second
        name: "the tasks after the first are reached from every prerequisite",
        todo: "A id:a dep:p\nB id:b\nP id:p dep:b\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2", "3", None),
            cycle("2 → 3 → 2 would be a dependency cycle", &[2, 3, 2]),
        )],
    },
    Case {
        // A holds C, given last: its loop is named before B's
        name: "a held prerequisite given after others closes its loop",
        todo: "A id:a dep:c\nB id:b\nC id:c dep:a\nD id:d dep:b\nE id:e\nZ\n",
        done: None,
        steps: &[step(
            Call::Dep("6,1,2", "5,4,3", None),
            cycle("1 → 3 → 1 is a dependency cycle", &[1, 3, 1]),
        )],
    },
    Case {
        // Z is on no loop; T0, T1 and T2 each hold others and close one
        name: "the first task by place names its loop through the one it lacks",
        todo: "T0 id:t0 dep:p0 dep:p2\nT1 id:t1 dep:p0\nT2 id:t2 dep:p0 dep:p1\n\
               P0 id:p0 dep:t2\nP1 id:p1 dep:t1\nP2 id:p2\nP3 id:p3 dep:t0\n\
               P4 id:p4\nZ\n",
        done: None,
        steps: &[step(
            Call::Dep("9,1,2,3", "4,5,6,7,8", None),
            cycle("1 → 7 → 1 would be a dependency cycle", &[1, 7, 1]),
        )],
    },
    Case {
        // T holds P0 and P1 reaches it; U, holding none, is reached too
        name: "every prerequisite is walked from for the tasks lacking it",
        todo: "W id:w\nT id:t dep:p0\nU id:u\nP0 id:p0 dep:u\nP1 id:p1 dep:t\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "4,5", None),
            cycle("2 → 5 → 2 would be a dependency cycle", &[2, 5, 2]),
        )],
    },
    Case {
        // R0 lacks P0, which leads to it; R1 lacks P1, which leads to it
        name: "of two tasks each lacking the other's, the first is named",
        todo: "W id:w\nR0 id:r0 dep:p1\nR1 id:r1 dep:p0\nP0 id:p0 dep:r0\n\
               P1 id:p1 dep:r1\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "4,5", None),
            cycle("2 → 4 → 2 would be a dependency cycle", &[2, 4, 2]),
        )],
    },
    Case {
        // P1 leads to R0, and P2, given after it, to R1
        name: "the first task is named though a later prerequisite loops too",
        todo: "W id:w\nR0 id:r0 dep:p0\nR1 id:r1 dep:p1\nP0 id:p0\n\
               P1 id:p1 dep:r0\nP2 id:p2 dep:r1\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "4,5,6", None),
            cycle("2 → 5 → 2 would be a dependency cycle", &[2, 5, 2]),
        )],
    },
    Case {
        // R0 closes a loop through P0, which it holds, and a longer one
        // through P1, the second prerequisite; U closes one of its own
        name: "a task names the shorter loop, through one it holds",
        todo: "W id:w\nR0 id:r0 dep:p0\nU id:u\nM id:m dep:r0\n\
               P0 id:p0 dep:r0\nP1 id:p1 dep:m dep:u\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "5,6", None),
            cycle("2 → 5 → 2 is a dependency cycle", &[2, 5, 2]),
        )],
    },
    Case {
        // R, reached from P0, which it holds, is on a loop already: it is
        // named before S, which lacks P0
        name: "a task on a loop already is named before one a new link loops",
        todo: "W id:w\nR id:r dep:p0\nS id:s dep:p1\nM id:m dep:s\n\
               P0 id:p0 dep:r dep:m\nP1 id:p1 dep:s\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "5,6", None),
            cycle("2 → 5 → 2 is a dependency cycle", &[2, 5, 2]),
        )],
    },
    Case {
        // both are reached first from Q, which both hold
        name: "two tasks holding the prerequisite that reaches both",
        todo: "W id:w\nR1 id:r1 dep:q dep:p1\nR2 id:r2 dep:q dep:p0\n\
               Q id:q dep:r1 dep:r2\nP0 id:p0 dep:r1\nP1 id:p1 dep:r2\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "4,5,6", None),
            cycle("2 → 4 → 2 is a dependency cycle", &[2, 4, 2]),
        )],
    },
    Case {
        // both are reached first from Q, which both hold, and each closes a
        // loop through one it lacks
        name: "a loop through the one held is named before a new one",
        todo: "W id:w\nR0 id:r0 dep:q\nR1 id:r1 dep:q dep:p1\n\
               Q id:q dep:r0 dep:r1\nP0 id:p0 dep:r0\nP1 id:p1\n\
               P2 id:p2 dep:r1\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "4,5,6,7", None),
            cycle("2 → 4 → 2 is a dependency cycle", &[2, 4, 2]),
        )],
    },
    Case {
        // the first task is reached only through the one it holds
        name: "the first task by place names its loop through one it holds",
        todo: "T1 id:t1 dep:p0\nT2 id:t2 dep:p1\nP0 id:p0 dep:t1\n\
               P1 id:p1 dep:t2\nW id:w dep:t2\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2", "3,4,5", None),
            cycle("1 → 3 → 1 is a dependency cycle", &[1, 3, 1]),
        )],
    },
    Case {
        // all three close a loop through W, which each lacks
        name: "the first task by place names its loop of three through one",
        todo: "T1 id:t1 dep:p1\nT2 id:t2 dep:p2\nT3 id:t3 dep:p0\nP0 id:p0\n\
               P1 id:p1\nP2 id:p2\nW id:w dep:t1 dep:t2 dep:t3\n",
        done: None,
        steps: &[step(
            Call::Dep("1,2,3", "4,5,6,7", None),
            cycle("1 → 7 → 1 would be a dependency cycle", &[1, 7, 1]),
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
    // Only `lsty id` puts an id in place of one lsty may not write.
    Case {
        name: "dep with a chosen id, on an id lsty may not write",
        todo: "A id:old/key\nB\n",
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
        todo: "A id:a dep:b\nB id:b dep:x\nC id:a\nX id:x\n",
        done: None,
        steps: &[
            step(
                Call::Dep("2", "1", None),
                cycle("2 → 1 → 2 would be a dependency cycle", &[2, 1, 2]),
            ),
            // An agent reads each task by the id that finds it.
            as_agent(
                "agent1",
                Call::Dep("2", "1", None),
                cycle(
                    "id:b → 1 → id:b would be a dependency cycle",
                    &[2, 1, 2],
                ),
            ),
            // beside a prerequisite it waits for already
            step(
                Call::Dep("2", "4,1", None),
                cycle("2 → 1 → 2 would be a dependency cycle", &[2, 1, 2]),
            ),
        ],
    },
    Case {
        name: "a loop over a done task and a twin is said before the twin",
        todo: "A id:a dep:d\nB id:b\nC id:a\n",
        done: Some("x 2026-01-01 D id:d dep:b\n"),
        steps: &[step(
            Call::Dep("2", "1", None),
            cycle(
                "2 → 1 → done:1 → 2 would be a dependency cycle",
                &[2, 1, 1, 2],
            ),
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
        steps: &[
            step(Call::Dep("3", "1", None), X2),
            // Before a chosen id that differs, after one that is not an id.
            step(Call::Dep("3", "1", Some("other")), X2),
            step(
                Call::Dep("3", "1", Some("Bad!")),
                refused(Code::InvalidValue),
            ),
        ],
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
        steps: &[
            step(
                Call::Dep("3", "done:2", None),
                twinned(
                    "id:d is on 4 lines, also on 1, 2, done:1",
                    "use lsty id done:2 --expect 'E' to give one a new id",
                ),
            ),
            // A typed dep: names the todo lines only.
            step(Call::Tag("3", "dep:d"), TODO_D2),
        ],
    },
    Case {
        name: "a dep names the one todo line over done twins",
        todo: "A id:d\nC\n",
        done: Some(D2),
        steps: &[step(Call::Dep("2", "1", None), ok("A id:d\nC dep:d\n"))],
    },
    Case {
        name: "dep on an id lsty may not write is refused with the renewal",
        todo: "A id:old/key\nC\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            Want::Refused(Refused {
                code: Code::InvalidValue,
                message: Some("id old/key is not a valid id"),
                hint: Some("use lsty id 1 --expect 'A' to give it a new id"),
                path: None,
                added: None,
            }),
        )],
    },
    Case {
        name: "which gives no renewal known to close a loop",
        todo: "A id:a/k dep:nazm\nC\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            Want::Refused(Refused {
                code: Code::InvalidValue,
                message: Some("id a/k is not a valid id"),
                hint: Some(""),
                ..REFUSED
            }),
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
        name: "a typed dep finds the edited todo line before done twins",
        todo: "A id:d\n",
        done: Some(D2),
        steps: &[step(Call::Tag("1", "dep:d"), SELF_WAIT)],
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
        steps: &[
            // a dep it holds on the cycle is refused as the cycle
            step(
                Call::Dep("1", "2", None),
                cycle("1 → 2 → 1 is a dependency cycle", &[1, 2, 1]),
            ),
            // beside a new dep that closes none
            step(
                Call::Dep("1", "3,2", None),
                cycle("1 → 2 → 1 is a dependency cycle", &[1, 2, 1]),
            ),
            step(Call::Dep("1", "3", None), HELD),
        ],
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
            cycle_added(
                "2 → 1 → 2 would be a dependency cycle",
                &[2, 1, 2],
                2,
            ),
        )],
    },
    Case {
        // nothing is written: the lines of both files are as read
        name: "add above other lines that closes a loop",
        todo: "T\nA id:a dep:x\n",
        done: Some("x 2026-09-01 B id:b dep:a\n"),
        steps: &[
            step(
                Call::AddAbove("X id:x dep:b", None, None),
                cycle_added(
                    "1 → done:1 → 2 → 1 would be a dependency cycle",
                    &[1, 1, 2, 1],
                    1,
                ),
            ),
            step(
                Call::AddAbove("X id:x dep:b", Some("2"), None),
                cycle_added(
                    "2 → done:1 → 2 → 2 would be a dependency cycle",
                    &[2, 1, 2, 2],
                    2,
                ),
            ),
        ],
    },
    Case {
        name: "add above another line that a task it blocks closes a loop",
        todo: "T\nA id:a\n",
        done: None,
        steps: &[step(
            Call::AddAbove("X id:x dep:a", None, Some("2")),
            cycle_added(
                "2 → 1 → 2 would be a dependency cycle",
                &[2, 1, 2],
                1,
            ),
        )],
    },
    Case {
        name: "an id a dep: named already brings in a loop: it is refused",
        todo: "A dep:b\nB id:b dep:parser\n",
        done: None,
        steps: &[
            step(Call::Replace("1", "A dep:b id:parser"), CLOSED),
            step(Call::Append("1", "id:parser"), CLOSED),
        ],
    },
    Case {
        name: "an id lsty id puts in place that a dep: named: refused",
        todo: "A id:old/key dep:b\nB id:b dep:new\n",
        done: None,
        steps: &[step(Call::Id("1", Some("new")), CLOSED)],
    },
    Case {
        name: "an id lsty id gives that a dep: named: refused",
        todo: "A dep:b\nB id:b dep:new\n",
        done: None,
        steps: &[step(Call::Id("1", Some("new")), CLOSED)],
    },
    // A task made to wait for itself is refused, whatever writes the id.
    Case {
        name: "an id its own dep: names makes a task wait for itself",
        todo: "A dep:new\n",
        done: None,
        steps: &[
            step(Call::Id("1", Some("new")), SELF_WAIT),
            step(Call::Append("1", "id:new"), SELF_WAIT),
            step(Call::Replace("1", "A dep:new id:new"), SELF_WAIT),
            step(Call::Tag("1", "id:new"), SELF_WAIT),
            step(Call::Prepend("1", "id:new"), SELF_WAIT),
        ],
    },
    Case {
        name: "a first id put in place that its own dep: names",
        todo: "A id:a/k dep:new id:b\n",
        done: None,
        steps: &[step(Call::Id("1", Some("new")), SELF_WAIT)],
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
        // A would close a loop, but a done task is refused first
        name: "an archived task cannot wait",
        todo: "B id:b dep:a\n",
        done: Some("x 2026-09-28 A id:a\n"),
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
    // Each repair writes the file of its dependents first, so that a
    // retry finishes a write stopped between the files: a call whose
    // repairs need each file first is refused, in either order.
    Case {
        name: "repairs whose dependents are each in the other file",
        todo: "A id:old/key\nG dep:bad/x\n",
        done: Some("x 2026-01-01 E dep:old/key\nx 2026-01-01 F id:bad/x\n"),
        steps: &[
            step(Call::Id("1,done:2", None), ONE_FILE_AT_A_TIME),
            step(Call::Id("done:2,1", None), ONE_FILE_AT_A_TIME),
        ],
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
        name: "undep, keeping a tab",
        todo: "A id:a\nB dep:a dep:c\n(A)\tdep:a W\n",
        done: None,
        steps: &[
            step(
                Call::Undep("2", "1"),
                said_ok(
                    "A id:a\nB dep:c\n(A)\tdep:a W\n",
                    &["2 no longer waits for 1"],
                ),
            ),
            step(
                Call::Undep("3", "1"),
                said_ok(
                    "A id:a\nB dep:c\n(A)\tW\n",
                    &["3 no longer waits for 1"],
                ),
            ),
        ],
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
        name: "del cascades, keeping white space, and a retry by id finds nothing",
        todo: "A id:a\nB dep:a\tb\nC dep:a dep:x\n(A)\tdep:a W\n\u{3000} dep:a\n",
        done: None,
        steps: &[
            step(
                Call::Del("1", PLAIN),
                said_beside(
                    &[2, 3, 4, 5],
                    "\nB\tb\nC dep:x\n(A)\tW\n\u{3000}\n",
                    &["1 deleted; unblocked 2, 3, 4, 5"],
                ),
            ),
            step(Call::Del("id:a", PLAIN), refused(Code::NoTask)),
        ],
    },
    Case {
        name: "an agent's del names whom it unblocked by the id that finds them",
        todo: "A id:a\nB id:b dep:a\nC dep:a\nD id:d dep:a\nE id:d\n",
        done: None,
        steps: &[as_agent(
            "agent1",
            Call::Del("id:a", PLAIN),
            said_ok(
                "\nB id:b\nC\nD id:d\nE id:d\n",
                &[
                    "a deleted; unblocked id:b, 3, 4",
                    "id:d is on 2 lines of todo.txt",
                ],
            ),
        )],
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
        name: "a first twin is not taken off its id when a loop its \
               dependent's move to the other closes",
        todo: "A id:a\nx 2026-09-28 A2 id:a dep:b\nB dep:a id:b\n",
        done: None,
        steps: &[
            step(Call::Del("1", PLAIN), TWIN),
            step(
                Call::Run(|e| untag(e, &parse_refs("1")?, &["id:a".into()])),
                TWIN,
            ),
        ],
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
        name: "agent dep on a claimed task",
        todo: "A id:a started:2026-09-29T0800Z owner:agent2\n\
               B id:b\n",
        done: None,
        steps: &[as_agent(
            "agent1",
            Call::Dep("id:a", "id:b", None),
            said_ok(
                "A id:a dep:b\nB id:b\n",
                &[
                    "a now waits for b",
                    "id:a stopped: waits for id:b (was claimed by agent2)",
                ],
            ),
        )],
    },
    Case {
        name: "a replace that stops its task names the claim it held, and \
               says a like one that is not stopped with its claim",
        todo: "A id:a\nB started:2026-09-29T0800Z owner:agent2\nC dep:a started:2026-09-29T0900Z owner:a3\n",
        done: None,
        steps: &[step(
            Call::Replace("2,3", "B dep:a started:2026-09-29T0900Z owner:a3"),
            said_ok(
                "A id:a\nB dep:a\nB dep:a started:2026-09-29T0900Z owner:a3\n",
                &[
                    "2 B dep:a",
                    "2 stopped: waits for 1 (was claimed by agent2)",
                    "3 B dep:a started:2026-09-29T0900Z owner:a3",
                ],
            ),
        )],
    },
    Case {
        name: "a replace that gives a blocked task a new claim is refused, \
               one that keeps it or ends it is written",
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
            // and its stamp.
            step(
                Call::Replace(
                    "2",
                    "B dep:a started:2026-09-29T0900Z owner:agent2",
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
                    &["2 B more owner:agent2 dep:a started:2026-09-29T0800Z"],
                ),
            ),
            // An end starts nothing.
            step(
                Call::Replace(
                    "2",
                    "B more owner:agent2 dep:a started:2026-09-29T0800Z \
                     ended:2026-09-29T0900Z",
                ),
                said_ok(
                    "A id:a\nB more owner:agent2 dep:a \
                     started:2026-09-29T0800Z ended:2026-09-29T0900Z\n",
                    &["2 B more owner:agent2 dep:a \
                         started:2026-09-29T0800Z ended:2026-09-29T0900Z"],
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
            said_beside(
                &[2],
                "\nB started:2026-09-29T0800Z owner:agent2\n",
                &["a deleted; unblocked 2"],
            ),
        )],
    },
    Case {
        name: "a dependent whose text would start like a stamp is dated when its dep goes",
        todo: "A id:a\ndep:a x marks spot\n",
        done: None,
        steps: &[step(
            Call::Del("1", PLAIN),
            said_beside(
                &[2],
                "\n2026-09-29 x marks spot\n",
                &["1 deleted; unblocked 2"],
            ),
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
            said_beside(
                &[3],
                "\nx dep:a 2026-01-01 B\nx C\n",
                &["1 deleted; unblocked 3"],
            ),
        )],
    },
    Case {
        name: "a write that blocks a started task stops it",
        todo: "A id:a\nB id:b started:2026-09-29T0800Z\n",
        done: None,
        steps: &[step(
            Call::Dep("2", "1", None),
            said_beside(
                &[],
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
                    &["3 C dep:a", "3 stopped: waits for id:a"],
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
            said_beside(
                &[2, 3],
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
        Call::AddAbove(text, before, blocks) => add(
            env,
            &AddParams {
                texts: vec![text.to_owned()],
                place: before.map_or(Ok(super::Place::Top), |b| {
                    Ok::<_, Error>(super::Place::Before(refs(b)?.remove(0)))
                })?,
                blocks: blocks.map(refs).transpose()?.map(|mut t| t.remove(0)),
                ..AddParams::default()
            },
        ),
        Call::Prepend(targets, text) => prepend(env, &refs(targets)?, text),
        Call::Id(targets, chosen) => id(env, &refs(targets)?, chosen),
        Call::Run(write) => write(env),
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
        check_path_names(at, err, (path, want.added), &read);
    }
}

/// The tasks a message names.
fn names(msg: &Msg) -> Vec<Name> {
    let mut msg = msg.clone();
    msg.names_mut().into_iter().map(|n| n.clone()).collect()
}

/// A refusal names a line of todo.txt read by no id, or by the one it was
/// read with: the write that would have given it another is refused.
fn check_read_ids(at: &str, err: &Error, read: &[&str]) {
    let msgs = std::iter::once(err.said()).chain(err.hint_said());
    for n in msgs.flat_map(names) {
        if let (Source::Todo, Some(Place::Read(nr))) = (n.source, n.place) {
            let had = read_id(read[nr.index()]);
            let id = n.id.as_ref().map(crate::list::FoundId::as_str);
            assert!(id.is_none() || id == had.as_deref(), "{at} {n:?}");
        }
    }
}

/// The id a line of the list read holds, if lsty may write it.
fn read_id(line: &str) -> Option<String> {
    let line = Line::parse(line.as_bytes());
    line.tags().id.filter(|id| Id::is_valid(id)).map(lossy)
}

/// The refusal names every task of the path by its line in the list
/// `read` and in its `path` by the id the line was read with when no other
/// line read has it: a refused write gives no line an id and moves none.
/// The task the write would add is in neither file: it alone has no line,
/// and is numbered `added`. A done task is named by its message only.
fn check_path_names(
    at: &str,
    err: &Error,
    (path, added): (&[u32], Option<u32>),
    read: &[&str],
) {
    let names = names(err.said());
    assert_eq!(names.len(), path.len(), "{at} names");
    let Some(Field::Refs(refs)) = err.field("path") else {
        panic!("{at} no path");
    };
    for ((n, r), &p) in names.into_iter().zip(refs).zip(path) {
        // A done task is not a line of the todo file read.
        if r.source == Source::Done {
            continue;
        }
        let Some(Place::Read(nr)) = n.place else {
            assert_eq!(Some(p), added, "{at} {n:?}");
            assert_eq!(r.id, None, "{at} {r:?}");
            continue;
        };
        assert_eq!(nr.get(), p, "{at} {n:?}");
        let id = read_id(read[nr.index()]);
        let twin = read.iter().filter(|l| read_id(l) == id).count() > 1;
        assert_eq!(r.id, id.filter(|_| !twin), "{at} {r:?}");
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
    let rows = DEP_ROWS.iter().chain(many_links::DEP);
    rows.chain(loop_rows::ROWS).for_each(run_case);
}

#[test]
fn undep_rows() {
    let rows = UNDEP_ROWS.iter().chain(many_links::UNDEP);
    rows.for_each(run_case);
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

/// The rows `n` tasks waiting for `A id:a` are on, from 2.
fn waiting(n: usize) -> String {
    let rows: Vec<String> = (2..n + 2).map(|nr| nr.to_string()).collect();
    rows.join(",")
}

/// A todo file of `first` and `n` rows, `row` with its count for `#`; a
/// write over them; and how the last thing it says starts.
type Sought = (&'static str, &'static str, Over, fn(usize) -> String);

/// A write over `n` rows.
type Over = fn(&Env<'_>, usize) -> Result<Outcome, Error>;

/// Writes whose every row says a clause that a later step finds again by
/// its row: a reopen that stops each task waiting for it (`say_stop`), an
/// append that writes and stops each (`restate` of `stop_blocked`), and new
/// ids that each `dep:` follows (`restate` of `unlink`).
const SOUGHT_ROWS: &[Sought] = &[
    (
        "x 2026-09-01 A id:a\n",
        "T# dep:a started:2026-09-29T0800Z owner:agent2",
        |env, _| reopen(env, &parse_refs("1")?, PLAIN),
        |n| format!("{} stopped: waits for 1 (was claimed by agent2)", n + 1),
    ),
    (
        "A id:a\n",
        "T# dep:a started:2026-09-29T0800Z owner:agent2",
        |env, n| {
            let tags = ["owner:agent2".to_owned()];
            untag(env, &parse_refs(&waiting(n))?, &tags)
        },
        |n| format!("{} stopped: waits for 1 (was claimed by agent2)", n + 1),
    ),
    (
        "A id:old/key\n",
        "T# dep:old/key",
        |env, n| id(env, &parse_refs(&format!("1,{}", waiting(n)))?, None),
        |n| format!("{} is id:", n + 1),
    ),
];

/// What the write of `row` over `n` rows indexes or looks at to find a
/// message again by its row, having checked what it says last.
fn sought((first, row, write, says): Sought, n: usize) -> Counted {
    let each = |i: usize| row.replace('#', &i.to_string()) + "\n";
    let rows: Vec<String> = (0..n).map(each).collect();
    let dir = folder(format!("{first}{}", rows.concat()), None);
    let mut out = None;
    let counts = counted(|| out = Some(write(&dir.env(), n).expect("write")));
    let out = out.expect("written");
    let last = out.messages().last().cloned().unwrap_or_default();
    let last = String::from_utf8_lossy(&last).into_owned();
    assert!(last.starts_with(&says(n)), "over {n}: {last}");
    counts
}

/// A write finds each message it says again by the row of its task, at a
/// cost that does not grow with the others: four times the rows look at
/// about four times the messages, not sixteen.
#[test]
fn a_message_is_found_again_by_its_row() {
    for &row in SOUGHT_ROWS {
        grows_linearly(row.1, |n| sought(row, n));
    }
}

/// A write over `n` rows by its name, the lines it looks at for an id per
/// row, the lines it builds from parts per row, and the parses it keeps per
/// row for a check that reads them again.
type Parsed = (&'static str, Over, [usize; 2], usize, usize);

/// The writes a person makes over every row of a list: `do`, `start`,
/// `rm` and `append`, the lines each looks at for an id per row, on plain
/// and on claimed rows (the ids of the edited rows are gathered only when a
/// row has a new id or an origin, so a write that has none does not look
/// at every row one more time; `id` gathers them once for every row it
/// gives an id), the lines it builds per row (only the done line is built;
/// a claim is made on the line as it stands), and the parses it keeps (only
/// `id`, whose id check reads the row again).
const PARSED_ROWS: &[Parsed] = &[
    (
        "do",
        |env, n| {
            let refs = parse_refs(&rows(n))?;
            super::finish(env, &refs, super::DoOpts::default())
        },
        [2, 4],
        1,
        0,
    ),
    (
        "start",
        |env, n| super::start(env, &parse_refs(&rows(n))?, PLAIN),
        [2, 3],
        0,
        0,
    ),
    (
        "rm",
        |env, n| del(env, &parse_refs(&rows(n))?, PLAIN),
        [3, 5],
        0,
        0,
    ),
    (
        "append",
        |env, n| append(env, &parse_refs(&rows(n))?, "x"),
        [3, 3],
        0,
        0,
    ),
    (
        "id",
        |env, n| id(env, &parse_refs(&rows(n))?, None),
        [7, 7],
        0,
        1,
    ),
];

/// The refs `1,2,..n`.
fn rows(n: usize) -> String {
    let rows: Vec<String> = (1..=n).map(|nr| nr.to_string()).collect();
    rows.join(",")
}

/// The work a write does, counted.
struct Work {
    /// Staged rows' texts parsed.
    parses: usize,
    /// Parses a row kept for the next check that reads it.
    kept: usize,
    /// Rows that still held a parse when their file was sealed.
    held: usize,
    /// Lines looked at for an id.
    looked: usize,
    /// Lines built from parts.
    built: usize,
    /// Times the clock's stamp was formatted.
    formatted: usize,
    /// Lines cut.
    cuts: usize,
    /// Hints built.
    hinted: usize,
    /// Targets asked whether they name a done line reopening would empty.
    asked: usize,
}

/// The work `write` does over `first` and `n` rows that are `row`.
fn parsed(first: &str, row: &str, write: Over, n: usize) -> Work {
    let each = |i: usize| row.replace('#', &i.to_string()) + "\n";
    let rows = (0..n).map(each).collect::<String>();
    let dir = folder(format!("{first}{rows}"), None);
    let env = dir.env();
    let counters = [
        &super::staged::PARSED,
        &super::staged::KEPT,
        &super::staged::HELD,
        &crate::list::LOOKED,
        &crate::todotxt::BUILT,
        &crate::dates::FORMATTED,
        &crate::todotxt::CUT,
        &super::tx::HINTED,
        &super::tx::EMPTIED_ASKED,
    ];
    for counter in counters {
        counter.set(0);
    }
    write(&env, n).expect("write");
    let [
        parses,
        kept,
        held,
        looked,
        built,
        formatted,
        cuts,
        hinted,
        asked,
    ] = counters.map(std::thread::LocalKey::get);
    Work {
        parses,
        kept,
        held,
        looked,
        built,
        formatted,
        cuts,
        hinted,
        asked,
    }
}

/// A write parses the text of a staged row once, whatever checks read it:
/// at most a parse per row, at each size, kept in the row only for a
/// check that reads it again (only `id`'s) and never past the checks; and
/// gathers no ids it
/// has no use for. It builds a task's new line from its parts at most
/// once, formats the time once, builds no hint for a refusal it does not
/// make, and asks no line of the todo file whether reopening would empty
/// it.
#[test]
fn a_staged_row_is_parsed_once_per_write() {
    let kinds = ["T#", "T# started:2026-09-29T0800Z owner:agent2"];
    for (kind, row) in kinds.into_iter().enumerate() {
        for &(name, write, looked, built, kept) in PARSED_ROWS {
            for n in [25, 100] {
                let at = format!("{name} over {n} {row:?}");
                let work = parsed("", row, write, n);
                assert!(work.parses <= n, "{at}: {} parses", work.parses);
                let most = looked[kind] * n;
                assert!(work.looked <= most, "{at}: {} looked", work.looked);
                let most = built * n;
                assert!(work.built <= most, "{at}: {} built", work.built);
                assert!(work.formatted <= 1, "{at}: {}", work.formatted);
                let most = kept * n;
                assert!(work.kept <= most, "{at}: {} kept", work.kept);
                let none = (work.held, work.hinted, work.asked);
                assert_eq!(none, (0, 0, 0), "{at}");
            }
        }
    }
    a_cascade_reads_and_cuts_each_dependent_once();
}

/// Removing a task its n dependents wait for, or blocking n claimed
/// tasks, reads each once, keeps no parse, cuts each line once, written
/// or not, and builds a line from parts only for a line it dates (and
/// the target's own). So does a reopen of texts that start like a mark.
fn a_cascade_reads_and_cuts_each_dependent_once() {
    let gone: Over = |env, _| del(env, &parse_refs("1")?, PLAIN);
    let back: Over = |env, _| reopen(env, &parse_refs("1")?, PLAIN);
    let all: Over = |env, n| reopen(env, &parse_refs(&rows(n))?, PLAIN);
    let (open, done) = ("A id:k3\n", "x 2026-09-28 A id:k3\n");
    let claimed = "dep:k3 T# started:2026-09-29T0800Z owner:agent2";
    let cascades = [
        (open, gone, "dep:k3 T#", 0),
        (open, gone, "x 2026-09-28 dep:k3 2026-01-01 T#", 1),
        (open, gone, "x dep:k3 T#", 0),
        (open, gone, "x dep:k3 2026-01-01 T#", 0),
        (done, back, claimed, 0),
        ("", all, "x 2026-09-28 x T# wontdo:true", 2),
    ];
    for (first, write, row, built) in cascades {
        for n in [25, 100] {
            let work = parsed(first, row, write, n);
            let at = format!("over {n} {row:?}");
            assert!(work.parses <= n + 1, "{at}: {} parses", work.parses);
            assert!(work.cuts <= n, "{at}: {} cuts", work.cuts);
            let most = built * n + 1;
            assert!(work.built <= most, "{at}: {} built", work.built);
            assert_eq!((work.kept, work.held), (0, 0), "{at}");
        }
    }
}

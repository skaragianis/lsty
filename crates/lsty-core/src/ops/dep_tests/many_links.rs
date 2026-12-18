//! The rows of a task with many links, which are read once for a call.

use super::{Call, Case, SELF_WAIT, cycle, ok, said_ok, step};

pub(super) const DEP: &[Case] = &[
    Case {
        name: "a typed line that waits for many tasks is refused for the loop it closes",
        todo: "W id:w\nA id:a\nB id:b dep:w\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\nI id:i\nJ id:j\n",
        done: None,
        steps: &[step(
            Call::Replace(
                "1",
                "W id:w dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:j",
            ),
            cycle("1 → 3 → 1 would be a dependency cycle", &[1, 3, 1]),
        )],
    },
    Case {
        name: "a loop through one of many old links is not said again",
        todo: "W id:w dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:i\nA id:a\nB id:b dep:w\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\nI id:i\nJ id:j\n",
        done: None,
        steps: &[step(
            Call::Replace(
                "1",
                "W id:w dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:j",
            ),
            said_ok(
                "W id:w dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:j\nA id:a\nB id:b dep:w\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\nI id:i\nJ id:j\n",
                &[
                    "1 W id:w dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:j",
                ],
            ),
        )],
    },
    Case {
        name: "dep on many prerequisites, some already waited for",
        todo: "A id:a\nB id:b\nC\nD\nE\nF\nG\nH\nI\nJ dep:a dep:b\n",
        done: None,
        steps: &[step(
            Call::Dep("10", "1,2,3,4,5,6,7,8,9", None),
            ok("A id:a
B id:b
C id:aaaa
D id:bbbb
E id:cccc
F id:dddd
G id:eeee
H id:ffff
I id:gggg
J dep:a dep:b dep:aaaa dep:bbbb dep:cccc dep:dddd dep:eeee dep:ffff dep:gggg
"),
        )],
    },
    Case {
        name: "dep closing a loop through the last of many prerequisites",
        todo: "W id:w\nA\nB\nC\nD\nE\nF\nG\nH\nI id:i dep:w\n",
        done: None,
        steps: &[step(
            Call::Dep("1", "2,3,4,5,6,7,8,9,10", None),
            cycle("1 → 10 → 1 would be a dependency cycle", &[1, 10, 1]),
        )],
    },
    Case {
        name: "a task that gets the id its own dep names, among many new deps",
        todo: "A dep:new\nB id:b\n",
        done: None,
        steps: &[step(
            Call::Replace(
                "1",
                "A dep:new id:new dep:b dep:b dep:b dep:b dep:b dep:b dep:b dep:b dep:b",
            ),
            SELF_WAIT,
        )],
    },
    Case {
        name: "an id a task of many links names brings in a loop: it is said",
        todo: "T dep:w\nW id:w dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:new dep:y\nA id:a\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\n",
        done: Some("x 2026-09-28 Y id:y dep:w\n"),
        steps: &[step(
            Call::Id("1", Some("new")),
            said_ok(
                "T dep:w id:new\nW id:w dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:new dep:y\nA id:a\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\n",
                &["1 is id:new", "2 → 1 → 2 is now a dependency cycle"],
            ),
        )],
    },
    Case {
        name: "ids given to many twins a task of many links waits for: the loops it had are not new",
        todo: "A1 id:x1 dep:w\nB1 id:x1\nA2 id:x2 dep:w\nB2 id:x2\nA3 id:x3 dep:w\nB3 id:x3\nA4 id:x4 dep:w\nB4 id:x4\nA5 id:x5 dep:w\nB5 id:x5\nA6 id:x6 dep:w\nB6 id:x6\nA7 id:x7 dep:w\nB7 id:x7\nA8 id:x8 dep:w\nB8 id:x8\nA9 id:x9 dep:w\nB9 id:x9\nW id:w dep:x1 dep:x2 dep:x3 dep:x4 dep:x5 dep:x6 dep:x7 dep:x8 dep:x9\n",
        done: None,
        steps: &[step(
            Call::Id("1,3,5,7,9,11,13,15,17", None),
            ok(
                "A1 id:exb0 dep:w\nB1 id:x1\nA2 id:es5s dep:w\nB2 id:x2\nA3 id:c8hq dep:w\nB3 id:x3\nA4 id:d8qg dep:w\nB4 id:x4\nA5 id:d3yp dep:w\nB5 id:x5\nA6 id:zsg1 dep:w\nB6 id:x6\nA7 id:3f47 dep:w\nB7 id:x7\nA8 id:3b5z dep:w\nB8 id:x8\nA9 id:7bgj dep:w\nB9 id:x9\nW id:w dep:exb0 dep:es5s dep:c8hq dep:d8qg dep:d3yp dep:zsg1 dep:3f47 dep:3b5z dep:7bgj\n",
            ),
        )],
    },
];

pub(super) const UNDEP: &[Case] = &[
    Case {
        name: "undep of many prerequisites, one not waited for",
        todo: "A id:a\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\nI id:i\nJ dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:z\n",
        done: None,
        steps: &[step(
            Call::Undep("10", "1,2,3,4,5,6,7,8,9"),
            ok(
                "A id:a\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\nI id:i\nJ dep:z\n",
            ),
        )],
    },
    Case {
        name: "undep of many prerequisites, one named twice, the first without an id",
        todo: "A id:a\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\nI\nJ dep:a dep:b dep:c dep:d dep:e dep:f dep:g dep:h dep:z\n",
        done: None,
        steps: &[step(
            Call::Undep("10", "9,1,2,3,4,5,6,7,8,1"),
            said_ok(
                "A id:a\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\nG id:g\nH id:h\nI\nJ dep:z\n",
                &[
                    "10 does not wait for 9",
                    "10 no longer waits for 1",
                    "10 no longer waits for 2",
                    "10 no longer waits for 3",
                    "10 no longer waits for 4",
                    "10 no longer waits for 5",
                    "10 no longer waits for 6",
                    "10 no longer waits for 7",
                    "10 no longer waits for 8",
                ],
            ),
        )],
    },
];

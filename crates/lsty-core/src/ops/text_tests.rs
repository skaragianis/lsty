use super::{
    Actor, ClaimOpts, Outcome, append, del_term, due, parse_refs, prepend,
    replace, tag,
    test_util::{folder, parts, said, strings},
    untag,
};
use crate::{
    errs::{Code, Error},
    list::State,
};

/// One call of an operation.
#[derive(Clone, Copy)]
enum Op {
    Append(&'static str),
    Prepend(&'static str),
    Replace(&'static str),
    Del(&'static str),
    Tag(&'static [&'static str]),
    Untag(&'static [&'static str]),
    Due(&'static str),
}

/// What a call gives: the file and the messages after it, a no-op with
/// its messages, or a refusal (code, message, hint) that leaves the file.
#[derive(Clone, Copy)]
enum Want {
    Done(&'static str, &'static [&'static str]),
    NoOp(&'static [&'static str]),
    Refused(Code, &'static str, &'static str),
}

/// References, the call and the expectation.
type Step = (&'static str, Op, Want);

/// Name, file at the start, the agent (empty for the human), steps.
type Case = (&'static str, &'static str, &'static str, &'static [Step]);

fn call(env: &super::Env<'_>, refs: &str, op: Op) -> Result<Outcome, Error> {
    let targets = parse_refs(refs)?;
    match op {
        Op::Append(t) => append(env, &targets, t),
        Op::Prepend(t) => prepend(env, &targets, t),
        Op::Replace(t) => replace(env, &targets, t, ClaimOpts::default()),
        Op::Del(t) => del_term(env, &targets, t),
        Op::Tag(t) => tag(env, &targets, &strings(t)),
        Op::Untag(t) => untag(env, &targets, &strings(t)),
        Op::Due(t) => due(env, &targets, t),
    }
}

fn run_case(case: &Case) {
    let (name, todo, agent, steps) = case;
    let dir = folder(todo, Some("x 2026-09-01 Old\n"));
    let mut env = dir.env();
    env.actor = Actor::named(agent).expect("actor");
    for (n, (refs, op, want)) in steps.iter().enumerate() {
        let before = dir.todo();
        let got = call(&env, refs, *op);
        let at = format!("{name} step {n}");
        check(&at, &got, want, &before, &dir.todo());
    }
}

fn check(
    at: &str,
    got: &Result<Outcome, Error>,
    want: &Want,
    before: &str,
    now: &str,
) {
    match (want, got) {
        (Want::Done(file, msgs), Ok(out)) => {
            assert_eq!(now, *file, "{at}");
            assert_eq!(out.messages(), said(msgs), "{at}");
            assert!(!out.no_op(), "{at}");
        }
        (Want::NoOp(msgs), Ok(out)) => {
            assert_eq!(now, before, "{at}");
            assert_eq!(out.messages(), said(msgs), "{at}");
            assert!(out.no_op(), "{at}");
        }
        (Want::Refused(code, msg, hint), Err(err)) => {
            assert_eq!(parts(err), (*code, *msg, *hint), "{at}");
            assert_eq!(now, before, "{at}");
        }
        (_, Ok(out)) => panic!("{at}: succeeded: {:?}", out.messages()),
        (_, Err(err)) => panic!("{at}: failed: {err:?}"),
    }
}

const WS: Code = Code::WrongState;
const IV: Code = Code::InvalidValue;
const ID_KEPT: Want = Want::Refused(WS, "1: an id is never changed", "");
const PRI_TAG: Want =
    Want::Refused(WS, "1: a priority isn't set by tag", "use lsty pri 1 B");
const NO_LETTER: Want =
    Want::Refused(IV, "priority zz is not a letter from A to Z", "");
const NO_DEP: Want = Want::Refused(Code::NoTask, "no task id:nope", "");

const APPEND: &[Case] = &[
    (
        "append a word",
        "Call client\n",
        "",
        &[(
            "1",
            Op::Append("about Q3"),
            Want::Done("Call client about Q3\n", &["1 Call client about Q3"]),
        )],
    ),
    (
        "append starting with punctuation",
        "Call client\n",
        "",
        &[
            (
                "1",
                Op::Append(", then invoice"),
                Want::Done(
                    "Call client, then invoice\n",
                    &["1 Call client, then invoice"],
                ),
            ),
            (
                "1",
                Op::Append("; later"),
                Want::Done(
                    "Call client, then invoice; later\n",
                    &["1 Call client, then invoice; later"],
                ),
            ),
        ],
    ),
    (
        "append goes before a trailing id",
        "buy milk\tid:ab12\nbuy id:cd34 milk\nbuy due:2026-10-02\nid:ef56\n",
        "",
        &[
            (
                "1",
                Op::Append(", then eggs"),
                Want::Done(
                    "buy milk, then eggs\tid:ab12\nbuy id:cd34 milk\nbuy due:2026-10-02\nid:ef56\n",
                    &["1 buy milk, then eggs\tid:ab12"],
                ),
            ),
            (
                "1",
                Op::Append("and bread"),
                Want::Done(
                    "buy milk, then eggs and bread\tid:ab12\nbuy id:cd34 milk\nbuy due:2026-10-02\nid:ef56\n",
                    &["1 buy milk, then eggs and bread\tid:ab12"],
                ),
            ),
            (
                "2",
                Op::Append(", then eggs"),
                Want::Done(
                    "buy milk, then eggs and bread\tid:ab12\nbuy id:cd34 milk, then eggs\nbuy due:2026-10-02\nid:ef56\n",
                    &["2 buy id:cd34 milk, then eggs"],
                ),
            ),
            (
                "3",
                Op::Append("and bread"),
                Want::Done(
                    "buy milk, then eggs and bread\tid:ab12\nbuy id:cd34 milk, then eggs\nbuy due:2026-10-02 and bread\nid:ef56\n",
                    &["3 buy due:2026-10-02 and bread"],
                ),
            ),
            (
                "4",
                Op::Append("more"),
                Want::Done(
                    "buy milk, then eggs and bread\tid:ab12\nbuy id:cd34 milk, then eggs\nbuy due:2026-10-02 and bread\nmore id:ef56\n",
                    &["4 more id:ef56"],
                ),
            ),
        ],
    ),
    (
        "append a fuzzy due",
        "Call\n",
        "",
        &[
            (
                "1",
                Op::Append("due:fri"),
                Want::Done(
                    "Call due:2026-10-02\n",
                    &["1 Call due:2026-10-02"],
                ),
            ),
            (
                "1",
                Op::Append("due:fri"),
                Want::Done(
                    "Call due:2026-10-02 due:2026-10-02\n",
                    &[
                        "1 Call due:2026-10-02 due:2026-10-02",
                        "1 already has due:2026-10-02; the first one counts",
                    ],
                ),
            ),
        ],
    ),
    (
        "append a bad due refused",
        "Call\n",
        "",
        &[
            (
                "1",
                Op::Append("due:soon"),
                Want::Refused(
                    IV,
                    "not a date: soon — today, tomorrow (tom), \
                 yesterday; a weekday: monday … sunday, mon … sun; an \
                 offset: 3d, +2w, -1m, 1y, 5b; a date: YYYY-MM-DD",
                    "",
                ),
            ),
            (
                "1",
                Op::Append("rec:1x"),
                Want::Refused(
                    IV,
                    "not a recurrence: 1x — 3d, 2w, 1m, 1y, 5b, +1m",
                    "",
                ),
            ),
        ],
    ),
    (
        "prepend after the priority and date",
        "(A) 2026-09-20 Call\n",
        "",
        &[(
            "1",
            Op::Prepend("URGENT"),
            Want::Done(
                "(A) 2026-09-20 URGENT Call\n",
                &["1 (A) 2026-09-20 URGENT Call"],
            ),
        )],
    ),
    (
        "second due prepended",
        "Call due:2026-10-02\n",
        "",
        &[(
            "1",
            Op::Prepend("due:2026-10-03"),
            Want::Done(
                "due:2026-10-03 Call due:2026-10-02\n",
                &[
                    "1 due:2026-10-03 Call due:2026-10-02",
                    "1 already has due:2026-10-03; the first one counts",
                ],
            ),
        )],
    ),
    (
        "prepend a priority",
        "Call\n",
        "",
        &[(
            "1",
            Op::Prepend("(A) urgent"),
            Want::Done("(A) urgent Call\n", &["1 (A) urgent Call"]),
        )],
    ),
    (
        "prepend a done mark refused, a date kept as text",
        "Call\n",
        "",
        &[
            (
                "1",
                Op::Prepend("x"),
                Want::Refused(
                    WS,
                    "1: a text edit can't change a stamp",
                    "use lsty do 1",
                ),
            ),
            (
                "1",
                Op::Prepend("2026-01-01 note"),
                Want::Done(
                    "2026-01-01 note Call\n",
                    &["1 2026-01-01 note Call"],
                ),
            ),
        ],
    ),
    (
        "date-like text on a dated task",
        "(A) 2026-09-20 Call\n",
        "",
        &[(
            "1",
            Op::Prepend("2026-01-01 note"),
            Want::Done(
                "(A) 2026-09-20 2026-01-01 note Call\n",
                &["1 (A) 2026-09-20 2026-01-01 note Call"],
            ),
        )],
    ),
    (
        "date-like text on priority-only lines",
        "(A) Call\n(B)\n",
        "agent1",
        &[
            (
                "1",
                Op::Prepend("2026-01-01 note"),
                Want::Done(
                    "(A) 2026-01-01 note Call\n(B)\n",
                    &["1 (A) 2026-01-01 note Call"],
                ),
            ),
            (
                "2",
                Op::Append("2026-01-01 note"),
                Want::Done(
                    "(A) 2026-01-01 note Call\n(B) 2026-01-01 note\n",
                    &["2 (B) 2026-01-01 note"],
                ),
            ),
        ],
    ),
    (
        "date-like text on done tasks",
        "x 2026-09-28 Fix\nx Fix\n",
        "",
        &[
            (
                "1",
                Op::Prepend("2026-01-01 note"),
                Want::Done(
                    "x 2026-09-28 2026-01-01 note Fix\nx Fix\n",
                    &["1 x 2026-09-28 2026-01-01 note Fix"],
                ),
            ),
            (
                "2",
                Op::Prepend("2026-01-01 note"),
                Want::Done(
                    "x 2026-09-28 2026-01-01 note Fix\nx 2026-01-01 note Fix\n",
                    &["2 x 2026-01-01 note Fix"],
                ),
            ),
        ],
    ),
    (
        "append to a done task",
        "x 2026-09-28 Fix\n",
        "",
        &[(
            "1",
            Op::Append("(late)"),
            Want::Done(
                "x 2026-09-28 Fix (late)\n",
                &["1 x 2026-09-28 Fix (late)"],
            ),
        )],
    ),
    (
        "append of nothing or a break refused",
        "Call\n",
        "",
        &[
            (
                "1",
                Op::Append("  "),
                Want::Refused(Code::Usage, "append needs text", ""),
            ),
            (
                "1",
                Op::Append("a\nb"),
                Want::Refused(IV, "a task is one line", ""),
            ),
        ],
    ),
    (
        "append to several",
        "A\nB\n",
        "",
        &[(
            "1,2",
            Op::Append("more"),
            Want::Done("A more\nB more\n", &["1 A more", "2 B more"]),
        )],
    ),
    (
        "append to several with an id taken",
        "A\nB\n",
        "",
        &[(
            "1,2",
            Op::Append("x id:k"),
            Want::Refused(Code::IdTaken, "id:k is taken by 2", ""),
        )],
    ),
    (
        "text edits of an archived task refused",
        "A\n",
        "",
        &[
            (
                "done:1",
                Op::Append("x"),
                Want::Refused(
                    WS,
                    "done:1 is archived",
                    "use lsty reopen done:1 first",
                ),
            ),
            (
                "done:1",
                Op::Due("fri"),
                Want::Refused(
                    WS,
                    "done:1 is archived",
                    "use lsty reopen done:1 first",
                ),
            ),
        ],
    ),
];

const CLAIM: &str =
    "Call +w id:k3f9 dep:a rec:1w started:2026-09-29T0800Z owner:agent1\n";

const REPLACE: &[Case] = &[
    (
        "replace keeps priority and date",
        "(A) 2026-09-20 Call client +work @phone color:red\n",
        "",
        &[(
            "1",
            Op::Replace("Ring client +sales"),
            Want::Done(
                "(A) 2026-09-20 Ring client +sales\n",
                &["1 (A) 2026-09-20 Ring client +sales"],
            ),
        )],
    ),
    (
        "second due",
        "Call due:2026-10-02\n",
        "",
        &[(
            "1",
            Op::Replace("Ring due:2026-10-03 due:2026-10-04"),
            Want::Done(
                "Ring due:2026-10-03 due:2026-10-04\n",
                &[
                    "1 Ring due:2026-10-03 due:2026-10-04",
                    "1 already has due:2026-10-03; the first one counts",
                ],
            ),
        )],
    ),
    (
        "replace with two priorities and a date",
        "Call\n",
        "",
        &[(
            "1",
            Op::Replace("(A) (B) 2026-01-01 Ring"),
            Want::Done(
                "(A) (B) 2026-01-01 Ring\n",
                &["1 (A) (B) 2026-01-01 Ring"],
            ),
        )],
    ),
    (
        "replace with a priority",
        "(A) 2026-09-20 Call client +work\n",
        "",
        &[(
            "1",
            Op::Replace("(B) Ring"),
            Want::Done("(B) 2026-09-20 Ring\n", &["1 (B) 2026-09-20 Ring"]),
        )],
    ),
    (
        "replace keeps the claim",
        CLAIM,
        "",
        &[(
            "1",
            Op::Replace("Ring"),
            Want::Done(
                "Ring started:2026-09-29T0800Z owner:agent1 id:k3f9\n",
                &[
                    "1 Ring started:2026-09-29T0800Z owner:agent1 id:k3f9",
                    "1 is claimed by agent1",
                ],
            ),
        )],
    ),
    (
        "replace with rec and dep keeps the claim",
        CLAIM,
        "",
        &[(
            "1",
            Op::Replace("Ring rec:2w dep:a"),
            Want::Done(
                "Ring rec:2w dep:a started:2026-09-29T0800Z owner:agent1 id:k3f9\n",
                &[
                    "1 Ring rec:2w dep:a started:2026-09-29T0800Z owner:agent1 id:k3f9",
                    "1 is claimed by agent1",
                ],
            ),
        )],
    ),
    (
        "replace naming the own id",
        CLAIM,
        "",
        &[(
            "1",
            Op::Replace("Ring id:k3f9 now"),
            Want::Done(
                "Ring id:k3f9 now started:2026-09-29T0800Z owner:agent1\n",
                &[
                    "1 Ring id:k3f9 now started:2026-09-29T0800Z owner:agent1",
                    "1 is claimed by agent1",
                ],
            ),
        )],
    ),
    (
        "replace naming another id",
        CLAIM,
        "",
        &[("1", Op::Replace("Ring id:other"), ID_KEPT)],
    ),
    (
        "replace starting with a date",
        "Call\n",
        "",
        &[(
            "1",
            Op::Replace("2026-01-01 Ring"),
            Want::Done("2026-01-01 Ring\n", &["1 2026-01-01 Ring"]),
        )],
    ),
    (
        "replace the date, keep the priority",
        "(A) 2026-09-20 Call\n",
        "",
        &[(
            "1",
            Op::Replace("2026-01-01 Ring"),
            Want::Done("(A) 2026-01-01 Ring\n", &["1 (A) 2026-01-01 Ring"]),
        )],
    ),
    (
        "replace the priority and date",
        "(A) 2026-09-20 Call\n",
        "",
        &[(
            "1",
            Op::Replace("(B) 2026-01-01 Ring"),
            Want::Done("(B) 2026-01-01 Ring\n", &["1 (B) 2026-01-01 Ring"]),
        )],
    ),
    (
        "replace the date of a done task",
        "x 2026-09-28 2026-09-20 Fix\n",
        "",
        &[(
            "1",
            Op::Replace("2026-01-01 Mend"),
            Want::Done(
                "x 2026-09-28 2026-01-01 Mend\n",
                &["1 x 2026-09-28 2026-01-01 Mend"],
            ),
        )],
    ),
    (
        "replace with extra spaces after the priority",
        "(A) Call\n",
        "",
        &[(
            "1",
            Op::Replace("(A)  2026-01-01 Ring"),
            Want::Done("(A) 2026-01-01 Ring\n", &["1 (A) 2026-01-01 Ring"]),
        )],
    ),
    (
        "replace with a done mark refused",
        "Call\n",
        "",
        &[(
            "1",
            Op::Replace("x Ring"),
            Want::Refused(
                WS,
                "1: a text edit can't change a stamp",
                "use lsty do 1",
            ),
        )],
    ),
    (
        "replace of a done task",
        "x 2026-09-28 2026-09-20 Fix +w pri:B\n",
        "",
        &[
            (
                "1",
                Op::Replace("Mend"),
                Want::Done(
                    "x 2026-09-28 2026-09-20 Mend pri:B\n",
                    &["1 x 2026-09-28 2026-09-20 Mend pri:B"],
                ),
            ),
            ("1", Op::Replace("(B) Mend"), Want::NoOp(&["1 unchanged"])),
            (
                "1",
                Op::Replace("(A) Mend"),
                Want::Refused(WS, "1 is done", "use lsty reopen 1 first"),
            ),
        ],
    ),
    (
        "a pri: tag of an open task is replaced with the text",
        "Fix pri:B\n",
        "",
        &[("1", Op::Replace("Mend"), Want::Done("Mend\n", &["1 Mend"]))],
    ),
    (
        "replace with the same words",
        "(A) Call +w\n",
        "",
        &[("1", Op::Replace("Call +w"), Want::NoOp(&["1 unchanged"]))],
    ),
    (
        "replace changing the owner refused",
        "Call started:2026-09-29T0800Z owner:agent1\n",
        "agent1",
        &[(
            "1",
            Op::Replace("Ring owner:agent2"),
            Want::Refused(
                WS,
                "1: a text edit can't change a claim",
                "use lsty stop",
            ),
        )],
    ),
];

const DEL: &[Case] = &[
    (
        "a word that ends inside a quoted span stays",
        "go ` a` c\n",
        "",
        &[("1", Op::Del("`"), Want::NoOp(&["1 has no \"`\""]))],
    ),
    (
        "a word that starts inside a quoted span stays",
        "go `a b` c\n",
        "",
        &[("1", Op::Del("b`"), Want::NoOp(&["1 has no \"b`\""]))],
    ),
    (
        "only whole words are deleted",
        "repay the pay\n",
        "",
        &[(
            "1",
            Op::Del("pay"),
            Want::Done("repay the\n", &["1 repay the"]),
        )],
    ),
    (
        "a nul byte in the description is text",
        "a \0 b pay c\n",
        "",
        &[(
            "1",
            Op::Del("pay"),
            Want::Done("a \0 b c\n", &["1 a \0 b c"]),
        )],
    ),
    (
        "a unicode space after a word is not a boundary",
        "a pay\u{3000}\n",
        "",
        &[("1", Op::Del("pay"), Want::NoOp(&["1 has no \"pay\""]))],
    ),
    (
        "a unicode space before a word is not a boundary",
        "\u{3000}pay pay b\n",
        "",
        &[(
            "1",
            Op::Del("pay"),
            Want::Done("\u{3000}pay b\n", &["1 \u{3000}pay b"]),
        )],
    ),
    (
        "a word inside a tag stays",
        "pay +pay ab\n",
        "",
        &[("1", Op::Del("pay"), Want::Done("+pay ab\n", &["1 +pay ab"]))],
    ),
    (
        "a term with a space is a run of whole words",
        "pay rent and prepay rent now pay rent\n",
        "",
        &[(
            "1",
            Op::Del("pay rent"),
            Want::Done("and prepay rent now\n", &["1 and prepay rent now"]),
        )],
    ),
    (
        "white space at the start stays",
        " (B) pay ab plan\n",
        "",
        &[(
            "1",
            Op::Del("pay"),
            Want::Done(" (B) ab plan\n", &["1  (B) ab plan"]),
        )],
    ),
    (
        "white space at the start stays in front of the next word",
        " pay (B) ab\n",
        "",
        &[("1", Op::Del("pay"), Want::Done(" (B) ab\n", &["1  (B) ab"]))],
    ),
    (
        "white space after the priority stays",
        "(Z)  x 2025-12-31 call 2025-12-31\n",
        "",
        &[(
            "1",
            Op::Del("2025-12-31"),
            Want::Done("(Z)  x call\n", &["1 (Z)  x call"]),
        )],
    ),
    (
        "words left over do not become a priority",
        "pay (B) ab\n(A) pay (B) cd\n",
        "",
        &[
            (
                "1",
                Op::Del("pay"),
                Want::Refused(
                    WS,
                    "1: a text edit can't change a stamp",
                    "the text would start with a stamp-like word; reword it first",
                ),
            ),
            (
                "2",
                Op::Del("pay"),
                Want::Done("pay (B) ab\n(A) (B) cd\n", &["2 (A) (B) cd"]),
            ),
        ],
    ),
    (
        "white space alone is not left behind",
        "x 2026-09-29  ab\n",
        "",
        &[(
            "1",
            Op::Del("ab"),
            Want::Refused(WS, "1 would be empty", "use lsty del 1"),
        )],
    ),
    (
        "words left over do not become a done mark",
        "pay x ab\n",
        "",
        &[(
            "1",
            Op::Del("pay"),
            Want::Refused(
                WS,
                "1: a text edit can't change a stamp",
                "the text would start with a stamp-like word; reword it first",
            ),
        )],
    ),
    (
        "words left over do not become a date",
        "pay 2025-01-01 ab\n",
        "",
        &[(
            "1",
            Op::Del("pay"),
            Want::Refused(
                WS,
                "1: a text edit can't change a stamp",
                "the text would start with a stamp-like word; reword it first",
            ),
        )],
    ),
    (
        "a priority with only white space left is empty",
        "(A)  +x\n",
        "",
        &[(
            "1",
            Op::Untag(&["+x"]),
            Want::Refused(WS, "1 would be empty", "use lsty del 1"),
        )],
    ),
    (
        "del a word",
        "Call the client now\n",
        "",
        &[(
            "1",
            Op::Del("the"),
            Want::Done("Call client now\n", &["1 Call client now"]),
        )],
    ),
    (
        "del every occurrence",
        "a b a b\n",
        "",
        &[("1", Op::Del("a"), Want::Done("b b\n", &["1 b b"]))],
    ),
    (
        "del no match, then the whole text",
        "Call\n",
        "",
        &[
            ("1", Op::Del("zzz"), Want::NoOp(&["1 has no \"zzz\""])),
            (
                "1",
                Op::Del("Call"),
                Want::Refused(WS, "1 would be empty", "use lsty del 1"),
            ),
        ],
    ),
    (
        "del of an id",
        "Call id:k3f9\n",
        "",
        &[
            ("1", Op::Del("id:k3f9"), ID_KEPT),
            ("1", Op::Del("3f"), Want::NoOp(&["1 has no \"3f\""])),
        ],
    ),
    (
        "del is case sensitive",
        "Call call\n",
        "",
        &[("1", Op::Del("call"), Want::Done("Call\n", &["1 Call"]))],
    ),
];

const TAG: &[Case] = &[
    (
        "tag several, then again",
        "Call\n",
        "",
        &[
            (
                "1",
                Op::Tag(&["+work", "@phone", "color:red"]),
                Want::Done(
                    "Call +work @phone color:red\n",
                    &[
                        "1 tagged +work",
                        "1 tagged @phone",
                        "1 tagged color:red",
                    ],
                ),
            ),
            (
                "1",
                Op::Tag(&["+work", "@phone", "color:red"]),
                Want::NoOp(&[
                    "1 already has +work",
                    "1 already has @phone",
                    "1 already has color:red",
                ]),
            ),
        ],
    ),
    (
        "tag due replaces the due",
        "Call due:2026-10-01 +w\n",
        "",
        &[(
            "1",
            Op::Tag(&["due:fri"]),
            Want::Done(
                "Call due:2026-10-02 +w\n",
                &["1 due:2026-10-01 is now due:2026-10-02"],
            ),
        )],
    ),
    (
        "tag t replaces the first",
        "Call t:2026-10-01 t:2026-11-01\n",
        "",
        &[(
            "1",
            Op::Tag(&["t:tom"]),
            Want::Done(
                "Call t:2026-09-30 t:2026-11-01\n",
                &["1 t:2026-10-01 is now t:2026-09-30"],
            ),
        )],
    ),
    (
        "tag rec",
        "Call rec:1w\n",
        "",
        &[
            (
                "1",
                Op::Tag(&["rec:+2w"]),
                Want::Done("Call rec:+2w\n", &["1 rec:1w is now rec:+2w"]),
            ),
            (
                "1",
                Op::Tag(&["rec:often"]),
                Want::Refused(
                    IV,
                    "not a recurrence: often — 3d, 2w, 1m, 1y, 5b, +1m",
                    "",
                ),
            ),
        ],
    ),
    (
        "tag file adds another",
        "Call file:a.pdf\n",
        "",
        &[(
            "1",
            Op::Tag(&["file:b.pdf"]),
            Want::Done(
                "Call file:a.pdf file:b.pdf\n",
                &["1 tagged file:b.pdf"],
            ),
        )],
    ),
    (
        "tag word without a sigil refused",
        "Call\n",
        "",
        &[(
            "1",
            Op::Tag(&["work"]),
            Want::Refused(
                Code::Usage,
                "\"work\" is not a tag",
                "use +name, @name or key:value",
            ),
        )],
    ),
    (
        "tag with an empty value refused",
        "Call\n",
        "",
        &[(
            "1",
            Op::Tag(&["due:"]),
            Want::Refused(
                Code::Usage,
                "\"due:\" is not a tag",
                "use +name, @name or key:value",
            ),
        )],
    ),
    (
        "tag with two colons refused",
        "Call\n",
        "",
        &[(
            "1",
            Op::Tag(&["a:b:c"]),
            Want::Refused(
                Code::Usage,
                "\"a:b:c\" is not a tag",
                "use +name, @name or key:value",
            ),
        )],
    ),
    (
        "untag a tag, then a key",
        "Call +work +work @phone due:2026-10-01\n",
        "",
        &[
            (
                "1",
                Op::Untag(&["+work"]),
                Want::Done(
                    "Call @phone due:2026-10-01\n",
                    &["1 untagged +work"],
                ),
            ),
            (
                "1",
                Op::Untag(&["due:"]),
                Want::Done("Call @phone\n", &["1 untagged due:"]),
            ),
        ],
    ),
    (
        "untag is case sensitive",
        "Call +work\n",
        "",
        &[("1", Op::Untag(&["+Work"]), Want::NoOp(&["1 has no +Work"]))],
    ),
    (
        "tag on a done task refused",
        "x 2026-09-28 Fix pri:B\n",
        "",
        &[
            (
                "1",
                Op::Tag(&["pri:A"]),
                Want::Refused(WS, "1 is done", "use lsty reopen 1 first"),
            ),
            (
                "1",
                Op::Untag(&["pri:"]),
                Want::Refused(WS, "1 is done", "use lsty reopen 1 first"),
            ),
            (
                "1",
                Op::Tag(&["pri:B"]),
                Want::NoOp(&["1 already has pri:B"]),
            ),
        ],
    ),
    (
        "tag a bad priority",
        "Fix\nMore\n",
        "",
        &[
            ("1,2", Op::Tag(&["pri:b"]), PRI_TAG),
            ("1", Op::Tag(&["pri:zz"]), NO_LETTER),
        ],
    ),
    (
        "a dep naming no task",
        "Fix\n",
        "",
        &[
            ("1", Op::Tag(&["dep:nope"]), NO_DEP),
            ("1", Op::Append("dep:nope"), NO_DEP),
            ("1", Op::Prepend("dep:nope"), NO_DEP),
            ("1", Op::Replace("Fix dep:nope"), NO_DEP),
        ],
    ),
];

const START: &str = "started:2026-09-29T0900Z";

const CLAIMS: &[Case] = &[
    (
        "add started by tag refused",
        "Call\n",
        "agent1",
        &[(
            "1",
            Op::Tag(&[START]),
            Want::Refused(
                WS,
                "1: a text edit can't change a claim",
                "use lsty start",
            ),
        )],
    ),
    (
        "remove owner by tag refused",
        "Call started:2026-09-29T0800Z owner:agent2\n",
        "agent1",
        &[(
            "1",
            Op::Untag(&["owner:agent2"]),
            Want::Refused(
                WS,
                "1: a text edit can't change a claim",
                "use lsty stop",
            ),
        )],
    ),
    (
        "start and owner by tag",
        "Call\n",
        "",
        &[(
            "1",
            Op::Tag(&[START, "owner:agent1"]),
            Want::Done(
                "Call started:2026-09-29T0900Z owner:agent1\n",
                &[
                    "1 tagged started:2026-09-29T0900Z",
                    "1 tagged owner:agent1",
                ],
            ),
        )],
    ),
    (
        "an agent can't add ended:",
        "Call started:2026-09-29T0800Z owner:agent1\n",
        "agent1",
        &[(
            "1",
            Op::Tag(&["ended:2026-09-29T0900Z"]),
            Want::Refused(
                WS,
                "1: a text edit can't change a claim",
                "ended: is written by lsty do",
            ),
        )],
    ),
    (
        "an agent can't remove ended:",
        "x 2026-09-29 Call started:2026-09-29T0800Z ended:2026-09-29T0900Z\n",
        "agent1",
        &[(
            "1",
            Op::Untag(&["ended:"]),
            Want::Refused(
                WS,
                "1: a text edit can't change a claim",
                "ended: is written by lsty do",
            ),
        )],
    ),
    (
        "a human can set and remove ended:",
        "Call started:2026-09-29T0800Z\n",
        "",
        &[
            (
                "1",
                Op::Tag(&["ended:2026-09-29T0900Z"]),
                Want::Done(
                    "Call started:2026-09-29T0800Z ended:2026-09-29T0900Z\n",
                    &["1 tagged ended:2026-09-29T0900Z"],
                ),
            ),
            (
                "1",
                Op::Untag(&["ended:"]),
                Want::Done(
                    "Call started:2026-09-29T0800Z\n",
                    &["1 untagged ended:"],
                ),
            ),
        ],
    ),
    (
        "a blocked claim stops with its last owners, naming the first",
        "A id:a\nB dep:a started:2026-09-29T0800Z owner:a1 owner:a2 owner:a3\n",
        "",
        &[
            (
                "2",
                Op::Untag(&["owner:a3"]),
                Want::Done(
                    "A id:a\nB dep:a started:2026-09-29T0800Z owner:a1 owner:a2\n",
                    &["2 untagged owner:a3", "2 is claimed by a1"],
                ),
            ),
            (
                "2",
                Op::Untag(&["owner:"]),
                Want::Done(
                    "A id:a\nB dep:a\n",
                    &[
                        "2 untagged owner:",
                        "2 stopped: waits for 1 (was claimed by a1)",
                    ],
                ),
            ),
        ],
    ),
    (
        "untag started releases the claim",
        "A started:2026-09-29T0800Z owner:agent1\n",
        "",
        &[(
            "1",
            Op::Untag(&["started:"]),
            Want::Done(
                "A\n",
                &["1 untagged started:", "1 was claimed by agent1"],
            ),
        )],
    ),
    (
        "untag owner hands over the claim",
        "A started:2026-09-29T0800Z owner:agent1\n",
        "",
        &[(
            "1",
            Op::Untag(&["owner:"]),
            Want::Done(
                "A started:2026-09-29T0800Z\n",
                &["1 untagged owner:", "1 was claimed by agent1; now yours"],
            ),
        )],
    ),
];

const DUE: &[Case] = &[
    (
        "due set, again, cleared",
        "Call\n",
        "",
        &[
            (
                "1",
                Op::Due("fri"),
                Want::Done("Call due:2026-10-02\n", &["1 due 2026-10-02"]),
            ),
            (
                "1",
                Op::Due("fri"),
                Want::NoOp(&["1 is already due 2026-10-02"]),
            ),
            (
                "1",
                Op::Due(""),
                Want::Done("Call\n", &["1 due date cleared"]),
            ),
            ("1", Op::Due(""), Want::NoOp(&["1 has no due date"])),
        ],
    ),
    (
        "due on several",
        "A\nB\n",
        "",
        &[(
            "1,2",
            Op::Due("+3d"),
            Want::Done(
                "A due:2026-10-02\nB due:2026-10-02\n",
                &["1 due 2026-10-02", "2 due 2026-10-02"],
            ),
        )],
    ),
    (
        "due with a bad date refused",
        "A\n",
        "",
        &[(
            "1",
            Op::Due("someday"),
            Want::Refused(
                IV,
                "not a date: someday — today, tomorrow (tom), \
             yesterday; a weekday: monday … sunday, mon … sun; an \
             offset: 3d, +2w, -1m, 1y, 5b; a date: YYYY-MM-DD",
                "",
            ),
        )],
    ),
];

const TAGHINT: &str = "use +name, @name or key:value";
const EMPTY_HINT: &str = "use lsty del 1";
const ARCHIVED: &str = "use lsty reopen done:1 first";
const ARCHIVED_MSG: &str = "done:1 is archived";

const ARCHIVED_OPS: [Op; 7] = [
    Op::Append("x"),
    Op::Prepend("x"),
    Op::Replace("x"),
    Op::Del("x"),
    Op::Tag(&["+x"]),
    Op::Untag(&["+x"]),
    Op::Due("fri"),
];

const OWN_ID: Want = Want::Refused(
    IV,
    "lsty gives agents their ids",
    "leave the id out; read it back with --print-id or --json",
);

/// An agent's text may not bring an id; the human's may.
const AGENT_IDS: &[Case] = &[
    (
        "an agent text that brings an id",
        "A\nB id:b1\n",
        "agent1",
        &[
            ("1", Op::Append("id:x1"), OWN_ID),
            ("1", Op::Prepend("id:x1"), OWN_ID),
            ("1", Op::Replace("A id:x1"), OWN_ID),
            ("1", Op::Tag(&["id:x1"]), OWN_ID),
            ("2", Op::Replace("B id:x1"), OWN_ID),
            ("2", Op::Append("id:x1"), OWN_ID),
        ],
    ),
    (
        "an agent text that keeps the id",
        "B id:b1\n",
        "agent1",
        &[
            (
                "1",
                Op::Replace("C id:b1"),
                Want::Done("C id:b1\n", &["1 C id:b1"]),
            ),
            (
                "1",
                Op::Replace("D"),
                Want::Done("D id:b1\n", &["1 D id:b1"]),
            ),
        ],
    ),
    (
        "the human's text may bring an id",
        "A\n",
        "",
        &[(
            "1",
            Op::Append("id:x1"),
            Want::Done("A id:x1\n", &["1 A id:x1"]),
        )],
    ),
];

#[test]
fn agent_id_rows() {
    run_all(AGENT_IDS);
}

const MORE: &[Case] = &[
    (
        "replace done with priority prefix",
        "x (A) 2026-09-28 Fix\n",
        "",
        &[(
            "1",
            Op::Replace("(A) Mend"),
            Want::Done(
                "x (A) 2026-09-28 Mend\n",
                &["1 x (A) 2026-09-28 Mend"],
            ),
        )],
    ),
    (
        "a term inside a word is not deleted",
        "(A) abc\n",
        "",
        &[("1", Op::Del("b"), Want::NoOp(&["1 has no \"b\""]))],
    ),
    (
        "del term with a double quote",
        "Call\n",
        "",
        &[("1", Op::Del("a\"b"), Want::NoOp(&["1 has no \"a\\\"b\""]))],
    ),
    (
        "empty term",
        "A\n",
        "",
        &[(
            "1",
            Op::Del(" "),
            Want::Refused(Code::Usage, "del needs a term", ""),
        )],
    ),
    (
        "untag value",
        "Call due:2026-10-01 due:2026-11-01\n",
        "",
        &[(
            "1",
            Op::Untag(&["due:2026-11-01"]),
            Want::Done(
                "Call due:2026-10-01\n",
                &["1 untagged due:2026-11-01"],
            ),
        )],
    ),
    (
        "untag by key or by value does not remove the id",
        "Call id:k3f9\n",
        "",
        &[
            ("1", Op::Untag(&["id:"]), ID_KEPT),
            ("1", Op::Untag(&["id:k3f9"]), ID_KEPT),
        ],
    ),
    (
        "untag plain word",
        "A\n",
        "",
        &[(
            "1",
            Op::Untag(&["work"]),
            Want::Refused(Code::Usage, "\"work\" is not a tag", TAGHINT),
        )],
    ),
    (
        "untag two colons",
        "A\n",
        "",
        &[(
            "1",
            Op::Untag(&["a:b:"]),
            Want::Refused(Code::Usage, "\"a:b:\" is not a tag", TAGHINT),
        )],
    ),
    (
        "untag a project with a colon",
        "A\n",
        "",
        &[(
            "1",
            Op::Untag(&["+p:"]),
            Want::Refused(Code::Usage, "\"+p:\" is not a tag", TAGHINT),
        )],
    ),
    (
        "untag the only tag",
        "+work\n",
        "",
        &[(
            "1",
            Op::Untag(&["+work"]),
            Want::Refused(WS, "1 would be empty", EMPTY_HINT),
        )],
    ),
    (
        "untag started on a line made only of the claim",
        "started:2026-09-29T0800Z owner:agent1\n",
        "",
        &[(
            "1",
            Op::Untag(&["started:"]),
            Want::Refused(WS, "1 would be empty", EMPTY_HINT),
        )],
    ),
    (
        "del the description of a claimed task",
        "Call started:2026-09-29T0800Z owner:agent1\n",
        "",
        &[(
            "1",
            Op::Del("Call started:2026-09-29T0800Z"),
            Want::Refused(WS, "1 would be empty", EMPTY_HINT),
        )],
    ),
    (
        "clear the only due token",
        "due:2026-10-02\n",
        "",
        &[(
            "1",
            Op::Due(""),
            Want::Refused(WS, "1 would be empty", EMPTY_HINT),
        )],
    ),
    (
        "id is never changed by tag",
        "A id:k\n",
        "",
        &[(
            "1",
            Op::Tag(&["id:z"]),
            Want::Refused(WS, "1 already has id:k", "a task has one id"),
        )],
    ),
    (
        "replace naming started keeps the typed one",
        "Call started:2026-09-29T0800Z owner:agent1\n",
        "",
        &[(
            "1",
            Op::Replace("Ring started:2026-09-30T0800Z"),
            Want::Done(
                "Ring started:2026-09-30T0800Z owner:agent1\n",
                &[
                    "1 Ring started:2026-09-30T0800Z owner:agent1",
                    "1 is claimed by agent1",
                ],
            ),
        )],
    ),
    (
        "replace keeps ended: unless the text names it",
        "Call started:2026-09-29T0800Z ended:2026-09-29T0900Z\n",
        "",
        &[
            (
                "1",
                Op::Replace("Ring"),
                Want::Done(
                    "Ring started:2026-09-29T0800Z ended:2026-09-29T0900Z\n",
                    &["1 Ring started:2026-09-29T0800Z \
                         ended:2026-09-29T0900Z"],
                ),
            ),
            (
                "1",
                Op::Replace("Ring ended:2026-09-30T0900Z"),
                Want::Done(
                    "Ring ended:2026-09-30T0900Z started:2026-09-29T0800Z\n",
                    &[
                        "1 Ring ended:2026-09-30T0900Z started:2026-09-29T0800Z",
                    ],
                ),
            ),
        ],
    ),
    (
        "del leaves the owner behind",
        "Call started:2026-09-29T0800Z owner:agent1\n",
        "",
        &[(
            "1",
            Op::Del("started:2026-09-29T0800Z"),
            Want::Done("Call\n", &["1 Call", "1 was claimed by agent1"]),
        )],
    ),
    (
        "due replaces the first of two due tags",
        "Call due:2026-10-01 due:2026-10-02\n",
        "",
        &[(
            "1",
            Op::Due("fri"),
            Want::Done(
                "Call due:2026-10-02 due:2026-10-02\n",
                &["1 due 2026-10-02"],
            ),
        )],
    ),
    (
        "tag replaces the first of two due tags",
        "Call due:2026-10-01 due:2026-10-02\n",
        "",
        &[(
            "1",
            Op::Tag(&["due:2026-10-02"]),
            Want::Done(
                "Call due:2026-10-02 due:2026-10-02\n",
                &["1 due:2026-10-01 is now due:2026-10-02"],
            ),
        )],
    ),
];

#[test]
fn more_rows() {
    run_all(MORE);
}

#[test]
fn every_operation_refuses_an_archived_task() {
    for op in ARCHIVED_OPS {
        let dir =
            folder("A\n", Some("x 2026-09-28 B\nx 2026-09-28 wontdo:true\n"));
        let env = dir.env();
        for target in ["done:1", "done:1,done:2"] {
            let err = call(&env, target, op).expect_err("refused");
            assert_eq!(
                parts(&err),
                (WS, ARCHIVED_MSG, ARCHIVED),
                "{} {target}",
                op_name(op)
            );
        }
    }
}

fn op_name(op: Op) -> &'static str {
    match op {
        Op::Append(_) => "append",
        Op::Prepend(_) => "prepend",
        Op::Replace(_) => "replace",
        Op::Del(_) => "del",
        Op::Tag(_) => "tag",
        Op::Untag(_) => "untag",
        Op::Due(_) => "due",
    }
}

#[test]
fn a_human_claim_by_text_is_doing_and_owned() {
    let dir = folder("Call\n", None);
    let env = dir.env();
    let out =
        call(&env, "1", Op::Tag(&[START, "owner:agent1"])).expect("allowed");
    let after = out.after();
    let task = out.tasks_after().next().expect("task");
    assert_eq!(task.state(), State::Doing);
    assert_eq!(after.tags(task).owner, Some(b"agent1".as_slice()));
}

#[test]
fn a_bad_due_input_lists_the_accepted_forms() {
    let dir = folder("A\n", None);
    let env = dir.env();
    let err = call(&env, "1", Op::Due("someday")).expect_err("refused");
    assert_eq!(err.text("field"), Some("due"));
    assert!(err.field("accepted").is_some());
}

#[test]
fn an_invalid_agent_name_is_refused() {
    for name in ["a b", "a:b", "a\u{3000}b"] {
        let err = Actor::named(name).expect_err("refused");
        assert_eq!(
            parts(&err),
            (IV, "an agent name has no whitespace or colon", "")
        );
        assert_eq!(err.text("field"), Some("owner"));
    }
    assert_eq!(Actor::named("").expect("human"), Actor::Human);
}

/// Name, file bytes, call, file bytes after.
type Bytes = (&'static str, &'static [u8], Op, &'static [u8]);

const NON_UTF8: [Bytes; 5] = [
    (
        "prepend trims a unicode space at the end",
        b"caf\xe9 x\xe3\x80\x80\n",
        Op::Prepend("X"),
        b"X caf\xe9 x\n",
    ),
    (
        "del trims a unicode space at the end",
        b"caf\xe9 a \xe3\x80\x80\n",
        Op::Del("a"),
        b"caf\xe9\n",
    ),
    (
        "prepend keeps a space before an invalid byte",
        b"a\xe3\x80\x80\xe9\n",
        Op::Prepend("X"),
        b"X a\xe3\x80\x80\xe9\n",
    ),
    (
        "prepend keeps a unicode space inside",
        b"\xe3\x80\x80caf\xe9\n",
        Op::Prepend("X"),
        b"X \xe3\x80\x80caf\xe9\n",
    ),
    (
        "del trims a unicode space at the start",
        b"z \xe3\x80\x80\xffq\n",
        Op::Del("z"),
        b"\xffq\n",
    ),
];

#[test]
fn non_utf8_lines_are_trimmed_up_to_the_invalid_byte() {
    for (name, before, op, after) in NON_UTF8 {
        let dir = folder("", None);
        std::fs::write(&dir.found.todo, before).expect("write");
        let env = dir.env();
        call(&env, "1", op).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = std::fs::read(&dir.found.todo).expect("read");
        assert_eq!(got, after, "{name}");
    }
}

fn run_all(cases: &[Case]) {
    for case in cases {
        run_case(case);
    }
}

#[test]
fn append_and_prepend_rows() {
    run_all(APPEND);
}

#[test]
fn replace_rows() {
    run_all(REPLACE);
}

#[test]
fn del_term_rows() {
    run_all(DEL);
}

#[test]
fn tag_and_untag_rows() {
    run_all(TAG);
}

#[test]
fn claim_rows() {
    run_all(CLAIMS);
}

#[test]
fn due_rows() {
    run_all(DUE);
}

#[test]
fn refusals_name_the_field() {
    let dir = folder("Call\n", None);
    let env = dir.env();
    let targets = parse_refs("1").expect("refs");
    let err = append(&env, &targets, "due:soon").expect_err("refused");
    assert_eq!(err.text("field"), Some("due"));
    let err = append(&env, &targets, "rec:1x").expect_err("refused");
    assert_eq!(err.text("field"), Some("rec"));
    let err = append(&env, &targets, "a\nb").expect_err("refused");
    assert_eq!(err.text("field"), Some("text"));
    let err = due(&env, &targets, "someday").expect_err("refused");
    assert_eq!(err.text("field"), Some("due"));
    for c in crate::todotxt::BREAKS {
        let text = format!("a{c}b");
        let refused = |err: Error, what: &str| {
            assert_eq!(err.code(), Code::InvalidValue, "{c:?}");
            assert_eq!(err.message(), format!("{what} is one line"), "{c:?}");
            assert_eq!(err.text("field"), Some("text"), "{c:?}");
        };
        let one = std::slice::from_ref(&text);
        let key = [format!("k{c}:")];
        refused(
            append(&env, &targets, &text).expect_err("refused"),
            "a task",
        );
        refused(tag(&env, &targets, one).expect_err("refused"), "a tag");
        refused(untag(&env, &targets, one).expect_err("refused"), "a tag");
        refused(untag(&env, &targets, &key).expect_err("refused"), "a tag");
        refused(
            del_term(&env, &targets, &text).expect_err("refused"),
            "a term",
        );
        let beside = [b"\xff".as_slice(), text.as_bytes()].concat();
        refused(
            super::edit_typed(&env, &super::Target::todo(1), &beside, &[])
                .expect_err("refused"),
            "a task",
        );
    }
    assert_eq!(dir.todo(), "Call\n");
}

#[test]
fn only_the_first_rec_of_a_text_is_checked() {
    let dir = folder("Call\n", None);
    let env = dir.env();
    let targets = parse_refs("1").expect("refs");
    append(&env, &targets, "rec:1w rec:often").expect("kept as typed");
    assert_eq!(dir.todo(), "Call rec:1w rec:often\n");
}

#[test]
fn a_claimed_task_edit_by_an_agent_keeps_text_edits_allowed() {
    let dir = folder("Call started:2026-09-29T0800Z owner:agent1\n", None);
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let targets = parse_refs("1").expect("refs");
    append(&env, &targets, "more").expect("allowed");
    assert_eq!(
        dir.todo(),
        "Call started:2026-09-29T0800Z owner:agent1 more\n"
    );
}

/// A description and what it is after `del 1 X`.
const GAPS: &[(&str, &str)] = &[
    ("a X X b", "a b"),
    ("a X b", "a b"),
    ("X a", "a"),
    ("a X", "a"),
    ("X a X", "a"),
    ("a X  X b", "a b"),
    ("a  X  X  b", "a b"),
    ("a\tX\tb", "a b"),
    ("aX X Xb X", "aX Xb"),
];

#[test]
fn the_blanks_around_a_removed_term_become_one_space() {
    for (before, after) in GAPS {
        let dir = folder(format!("{before}\n"), None);
        let env = dir.env();
        call(&env, "1", Op::Del("X")).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(dir.todo(), format!("{after}\n"), "{before:?}");
    }
}

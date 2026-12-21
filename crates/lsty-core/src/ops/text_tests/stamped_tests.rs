//! Stamps typed in front of a text, which take the place of the task's
//! own, and the texts that leave a task with tags alone.

use super::{Case, Op, STAMP_1, WS, Want};
use crate::errs::Code;

const NEEDS_TEXT: Want = Want::Refused(Code::Usage, "replace needs text", "");
const EMPTY_1: Want = Want::Refused(WS, "1 would be empty", "use lsty del 1");
const DO_1: Want =
    Want::Refused(WS, "1: a text edit can't change a stamp", "use lsty do 1");
const DO_2: Want =
    Want::Refused(WS, "2: a text edit can't change a stamp", "use lsty do 2");

pub(super) const STAMPED: &[Case] = &[
    (
        "append to tags alone",
        "+b\n",
        "",
        &[("1", Op::Append("+a"), Want::Done("+b +a\n", &["1 +b +a"]))],
    ),
    (
        "append that makes the only word a tag",
        "gym id:k\n",
        "",
        &[("1", Op::Append(":book"), EMPTY_1)],
    ),
    (
        "append to a line of the done mark alone",
        "x\n",
        "",
        &[("1", Op::Append("foo"), STAMP_1)],
    ),
    (
        "append to a line of a date alone",
        "2026-12-01\n",
        "",
        &[("1", Op::Append("+a"), STAMP_1)],
    ),
    (
        "append to a priority alone",
        "(B)\n",
        "",
        &[("1", Op::Append("(B)"), STAMP_1)],
    ),
    (
        "append to a done mark and a date alone",
        "x 2026-01-01\n",
        "",
        &[("1", Op::Append("2026-01-01"), STAMP_1)],
    ),
    (
        "append of a date to an id alone",
        "id:k\n",
        "",
        &[("1", Op::Append("2026-01-01 note"), STAMP_1)],
    ),
    (
        "append to a done mark and a priority alone",
        "x (B)\n",
        "",
        &[("1", Op::Append("more"), STAMP_1)],
    ),
    (
        "replace that moves a word in front sets it as typed",
        "Pay (B)\nPay x\n",
        "",
        &[
            (
                "1",
                Op::Replace("(B) Pay"),
                Want::Done("(B) Pay\nPay x\n", &["1 (B) Pay"]),
            ),
            ("2", Op::Replace("x Pay"), DO_2),
        ],
    ),
    (
        "replace that leaves tags alone over words",
        "foo +b id:f\n",
        "",
        &[("1", Op::Replace("+a"), EMPTY_1)],
    ),
    (
        "replace with a priority and tags alone over words",
        "foo\n",
        "",
        &[("1", Op::Replace("(A) +a"), EMPTY_1)],
    ),
    (
        "replace of tags alone with tags",
        "+b id:f\n",
        "",
        &[(
            "1",
            Op::Replace("+a"),
            Want::Done("+a id:f\n", &["1 +a id:f"]),
        )],
    ),
    (
        "a passing mention is a word",
        "foo\n",
        "",
        &[("1", Op::Replace("`+a`"), Want::Done("`+a`\n", &["1 `+a`"]))],
    ),
    (
        "del of the last word before tags",
        "foo +a id:f\n",
        "",
        &[("1", Op::Del("foo"), EMPTY_1)],
    ),
    (
        "untag one of two tags alone",
        "+a +b\n",
        "",
        &[(
            "1",
            Op::Untag(&["+a"]),
            Want::Done("+b\n", &["1 untagged +a"]),
        )],
    ),
    (
        "a date or priority in front replaces the task's own",
        "(A) 2026-09-20 Call\n",
        "",
        &[
            (
                "1",
                Op::Prepend("2026-01-01 note"),
                Want::Done(
                    "(A) 2026-01-01 note Call\n",
                    &["1 (A) 2026-01-01 note Call"],
                ),
            ),
            (
                "1",
                Op::Prepend("(B)"),
                Want::Done(
                    "(B) 2026-01-01 note Call\n",
                    &["1 (B) 2026-01-01 note Call"],
                ),
            ),
            ("1", Op::Prepend("(b)"), Want::NoOp(&["1 unchanged"])),
            (
                "1",
                Op::Replace("(A) \t2026-01-01 Ring"),
                Want::Done(
                    "(A) 2026-01-01 Ring\n",
                    &["1 (A) 2026-01-01 Ring"],
                ),
            ),
        ],
    ),
    (
        "stamps typed in front of a done task's text replace its own",
        "x 2026-12-10 2026-12-10 Body id:f\n",
        "",
        &[
            (
                "1",
                Op::Replace("x 2026-12-10 2026-12-10 Body"),
                Want::NoOp(&["1 unchanged"]),
            ),
            ("1", Op::Replace("x"), NEEDS_TEXT),
            ("1", Op::Replace("x 2026-12-10"), NEEDS_TEXT),
            (
                "1",
                Op::Replace("x Body2"),
                Want::Done(
                    "x 2026-12-10 2026-12-10 Body2 id:f\n",
                    &["1 x 2026-12-10 2026-12-10 Body2 id:f"],
                ),
            ),
            (
                "1",
                Op::Replace("x 2026-12-11 Body"),
                Want::Done(
                    "x 2026-12-11 2026-12-10 Body id:f\n",
                    &["1 x 2026-12-11 2026-12-10 Body id:f"],
                ),
            ),
            (
                "1",
                Op::Replace("x 2026-12-11 2026-12-09 Body"),
                Want::Done(
                    "x 2026-12-11 2026-12-09 Body id:f\n",
                    &["1 x 2026-12-11 2026-12-09 Body id:f"],
                ),
            ),
        ],
    ),
    (
        "a done task without a completion date",
        "x Body id:f\n",
        "",
        &[
            ("1", Op::Replace("2026-01-02 2026-01-03 New"), STAMP_1),
            (
                "1",
                Op::Replace("x 2026-01-02 New"),
                Want::Done(
                    "x 2026-01-02 New id:f\n",
                    &["1 x 2026-01-02 New id:f"],
                ),
            ),
        ],
    ),
    (
        "a done mark typed on an open dated task",
        "2026-12-01 Body id:f\n",
        "",
        &[("1", Op::Replace("x 2026-12-11 Body"), DO_1)],
    ),
    (
        "a text of stamps alone",
        "foo 2026-01-01 id:f\n",
        "",
        &[
            ("1", Op::Replace("2026-01-02"), NEEDS_TEXT),
            ("1", Op::Replace("(A)"), NEEDS_TEXT),
            ("1", Op::Replace("(a)  2026-01-02"), NEEDS_TEXT),
        ],
    ),
    (
        "a text of stamps alone on another's claim",
        "foo owner:bob started:2026-12-01T0800Z id:f\n",
        "",
        &[("1", Op::Replace("2026-01-02"), NEEDS_TEXT)],
    ),
    (
        "untag leaves the marks on the word before",
        "Call first @a; then\nAsk (Bo) @a.\nAsk  @a, then\nAsk +b@a. Now\n\
         Ask @a, @a; then\n",
        "",
        &[(
            "1,2,3,4,5",
            Op::Untag(&["@a"]),
            Want::Done(
                "Call first; then\nAsk (Bo).\nAsk, then\nAsk +b. Now\n\
                 Ask, then\n",
                &[
                    "1 untagged @a",
                    "2 untagged @a",
                    "3 untagged @a",
                    "4 untagged @a",
                    "5 untagged @a",
                ],
            ),
        )],
    ),
    (
        "untag takes marks that no word or a wrong one would get",
        "(A) @a; Call\na, @a, b. @a. c; @a; d! @a! e? @a? f\nAsk due:2026-10-01 @a; now\n\
         Ask foo @a:/ now\n(A @a) rest\nAsk @a,+b now\n",
        "",
        &[(
            "1,2,3,4,5,6",
            Op::Untag(&["@a"]),
            Want::Done(
                "(A) Call\na, b. c; d! e? f\nAsk due:2026-10-01 now\n\
                 Ask foo now\n(A rest\nAsk +b now\n",
                &[
                    "1 untagged @a",
                    "2 untagged @a",
                    "3 untagged @a",
                    "4 untagged @a",
                    "5 untagged @a",
                    "6 untagged @a",
                ],
            ),
        )],
    ),
];

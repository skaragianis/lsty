use super::{
    Outcome, PasteLine, Place, Relink, Target, del, parse_one, parse_refs,
    paste,
    test_util::{Dir, folder, parts, said},
};
use crate::errs::{Code, Lsty, Nr, Result};

fn own(raw: &str) -> PasteLine {
    own_with(raw, Vec::new())
}

fn own_with(raw: &str, relink: Vec<Relink>) -> PasteLine {
    PasteLine::Own {
        raw: raw.as_bytes().into(),
        relink,
        older: Vec::new(),
        had: 1,
    }
}

fn foreign(raw: &str) -> PasteLine {
    PasteLine::Foreign(raw.as_bytes().to_vec())
}

fn relink(nr: u32, before: &str, after: &str) -> Relink {
    Relink {
        nr: Nr::new(nr),
        lost: false,
        loose: false,
        before: before.as_bytes().into(),
        after: after.as_bytes().into(),
        older: None,
    }
}

fn anchor(nr: &str) -> Target {
    parse_one("paste", nr).expect("target")
}

fn paste_at(dir: &Dir, lines: &[PasteLine], place: &Place) -> Result<Outcome> {
    paste(&dir.env(), lines, place)
}

fn messages(out: &Outcome) -> Vec<String> {
    out.messages()
        .iter()
        .map(|m| String::from_utf8_lossy(m).into_owned())
        .collect()
}

/// One paste: the file before, the lines, where, and what comes out.
struct Case {
    name: &'static str,
    todo: &'static str,
    /// Each line, and `None` for foreign text, `Some(had)` for an own line.
    lines: &'static [(&'static str, Option<usize>)],
    below: Option<&'static str>,
    file: &'static str,
    said: &'static [&'static str],
}

const CASES: [Case; 24] = [
    Case {
        name: "a copy goes below the task",
        todo: "A\nB\n",
        lines: &[("A", Some(1))],
        below: Some("2"),
        file: "A\nB\n2026-09-29 A\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a copy has no id and no claim",
        todo: "A id:a started:2026-09-29T0800Z owner:agent1\nB\n",
        lines: &[("A id:a started:2026-09-29T0800Z owner:agent1", Some(1))],
        below: Some("2"),
        file: "A id:a started:2026-09-29T0800Z owner:agent1\nB\n\
               2026-09-29 A\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a copy of a done task is open again",
        todo: "x 2026-09-28 2026-09-20 Fix pri:B\n",
        lines: &[("x 2026-09-28 2026-09-20 Fix pri:B", Some(1))],
        below: Some("1"),
        file: "x 2026-09-28 2026-09-20 Fix pri:B\n(B) 2026-09-29 Fix\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a move keeps its line exactly",
        todo: "\nB\n",
        lines: &[("A due:2026-09-30 due:2026-10-01", Some(1))],
        below: Some("2"),
        file: "\nB\nA due:2026-09-30 due:2026-10-01\n",
        said: &["moved 1 task"],
    },
    Case {
        name: "a moved task that gives a dangling dep its id stops the claim",
        todo: "\nB dep:a started:2026-09-29T0800Z\n",
        lines: &[("A id:a", Some(1))],
        below: Some("2"),
        file: "\nB dep:a\nA id:a\n",
        said: &["moved 1 task", "2 stopped: waits for 3"],
    },
    Case {
        name: "an identical line in the file makes a copy",
        todo: "A\n\nB\n",
        lines: &[("A", Some(1))],
        below: Some("3"),
        file: "A\n\nB\n2026-09-29 A\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a cut line whose twin is left moves",
        todo: "x 2026-09-28 Fix\nB\n",
        lines: &[("x 2026-09-28 Fix", Some(2))],
        below: Some("2"),
        file: "x 2026-09-28 Fix\nB\nx 2026-09-28 Fix\n",
        said: &["moved 1 task"],
    },
    Case {
        name: "an archived line is a copy, and lets no more twins move",
        todo: "x 2026-09-01 Old\nB\n",
        lines: &[
            ("x 2026-09-01 Old", Some(0)),
            ("x 2026-09-01 Old", Some(2)),
            ("x 2026-09-01 Old", Some(0)),
            ("x 2026-09-01 Old", Some(2)),
        ],
        below: Some("2"),
        file: "x 2026-09-01 Old\nB\n2026-09-29 Old\nx 2026-09-01 Old\n\
               2026-09-29 Old\n2026-09-29 Old\n",
        said: &["pasted 4 tasks (1 task moved)"],
    },
    Case {
        name: "two identical cut lines both move",
        todo: "\nB\n",
        lines: &[("A", Some(2)), ("A", Some(2))],
        below: Some("2"),
        file: "\nB\nA\nA\n",
        said: &["moved 2 tasks"],
    },
    Case {
        name: "two lines of a text that count one each both move",
        todo: "\nB\n",
        lines: &[("A", Some(1)), ("A", Some(1))],
        below: Some("2"),
        file: "\nB\nA\nA\n",
        said: &["moved 2 tasks"],
    },
    Case {
        name: "the first of two own lines with one id moves",
        todo: "\nB\n",
        lines: &[("A id:a", Some(1)), ("A id:a", Some(1))],
        below: Some("2"),
        file: "\nB\nA id:a\n2026-09-29 A\n",
        said: &["pasted 2 tasks (1 task moved)"],
    },
    Case {
        name: "foreign text is a copy",
        todo: "A\n",
        lines: &[("Buy milk", None)],
        below: None,
        file: "A\n2026-09-29 Buy milk\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "several lines of foreign text are one task",
        todo: "A\n",
        lines: &[(
            "one\ntwo\r\nthree\t four\u{2028}b\u{2029}c\u{85}d\u{b}e\u{c}f\n",
            None,
        )],
        below: None,
        file: "A\n2026-09-29 one two three  four b c d e f\n",
        said: &["pasted 1 task (joined from 8 lines)"],
    },
    Case {
        name: "foreign stamps are dropped",
        todo: "A\n",
        lines: &[(
            "x 2026-01-01 Old id:zz started:2026-09-29T0800Z owner:a",
            None,
        )],
        below: None,
        file: "A\n2026-09-29 Old\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "foreign stamps are read, then spawned",
        todo: "A\n",
        lines: &[("x (b)  2026-01-02 Call", None)],
        below: None,
        file: "A\n(B) 2026-09-29 Call\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "foreign fuzzy dates are expanded",
        todo: "A\n",
        lines: &[("(b) Call due:fri", None)],
        below: None,
        file: "A\n(B) 2026-09-29 Call due:2026-10-02\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "bad dates are kept with one warning",
        todo: "A\n",
        lines: &[("Call due:soon t:later due:fri class:a class:b", None)],
        below: None,
        file: "A\n2026-09-29 Call due:soon t:later due:2026-10-02 class:a \
               class:b\n",
        said: &[
            "pasted 1 task",
            "2 has due:soon, t:later, which are not dates",
            "2 already has due:soon; the first one counts",
        ],
    },
    Case {
        name: "an empty file is filled",
        todo: "",
        lines: &[("First", None)],
        below: None,
        file: "2026-09-29 First\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a foreign text that forges a stamp is a copy first",
        todo: "A\n",
        lines: &[("2026-01-01 Old", None)],
        below: None,
        file: "A\n2026-09-29 Old\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a copy of a copy keeps the priority",
        todo: "(A) Call +work\n",
        lines: &[("(A) Call +work", Some(1))],
        below: Some("1"),
        file: "(A) Call +work\n(A) 2026-09-29 Call +work\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a copy of a line with a dangling dep is kept",
        todo: "A id:x dep:zz\nB dep:zz\n",
        lines: &[("A id:x dep:zz", Some(1)), ("B dep:zz", Some(1))],
        below: Some("2"),
        file: "A id:x dep:zz\nB dep:zz\n\
               2026-09-29 A dep:zz\n2026-09-29 B dep:zz\n",
        said: &["pasted 2 tasks"],
    },
    Case {
        name: "the dangling dep of the first of twins is kept",
        todo: "A id:x dep:zz\nB id:x\n",
        lines: &[("A id:x dep:zz", Some(1))],
        below: Some("1"),
        file: "A id:x dep:zz\n2026-09-29 A dep:zz\nB id:x\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a copy of a line with a pri tag is kept",
        todo: "A pri:B\n",
        lines: &[("A pri:B", Some(1))],
        below: Some("1"),
        file: "A pri:B\n2026-09-29 A pri:B\n",
        said: &["pasted 1 task"],
    },
    Case {
        name: "a block cut together keeps the dep it carries",
        todo: "C\n",
        lines: &[("B id:b dep:a", Some(1)), ("A id:a", Some(1))],
        below: None,
        file: "C\nB id:b dep:a\nA id:a\n",
        said: &["moved 2 tasks"],
    },
];

#[test]
fn lines_are_pasted_as_moves_or_copies() {
    for c in CASES {
        let dir = folder(c.todo, None);
        let lines: Vec<PasteLine> = c
            .lines
            .iter()
            .map(|&(raw, had)| match had {
                Some(had) => PasteLine::Own {
                    raw: raw.as_bytes().into(),
                    relink: Vec::new(),
                    older: Vec::new(),
                    had,
                },
                None => foreign(raw),
            })
            .collect();
        let place = c.below.map_or(Place::End, |nr| Place::After(anchor(nr)));
        let out = paste_at(&dir, &lines, &place).expect(c.name);
        assert_eq!(dir.plain_todo(), c.file, "{}", c.name);
        assert_eq!(out.messages(), said(c.said), "{}", c.name);
    }
}

#[test]
fn the_lines_go_above_the_task() {
    let dir = folder("A\nB\n", None);
    let place = Place::Before(anchor("2"));
    paste_at(&dir, &[own("A")], &place).expect("paste");
    assert_eq!(dir.plain_todo(), "A\n2026-09-29 A\nB\n");
}

#[test]
fn a_block_goes_in_order_in_one_write() {
    let dir = folder("\n\nC\n", None);
    let lines = [own("A"), own("B")];
    let out = paste_at(&dir, &lines, &Place::After(anchor("3"))).expect("p");
    assert_eq!(dir.todo(), "\n\nC\nA\nB\n");
    assert_eq!(out.tasks().len(), 2);
    let record = out.undo().expect("a record");
    assert_eq!(record.files.len(), 1);
}

#[test]
fn the_creation_date_follows_the_option() {
    let mut dir = folder("A\n", None);
    dir.config.include_creation = false;
    paste_at(&dir, &[own("A")], &Place::End).expect("paste");
    assert_eq!(dir.plain_todo(), "A\nA\n");
}

#[test]
fn no_lines_is_refused() {
    let dir = folder("A\n", None);
    let err = paste_at(&dir, &[], &Place::End).expect_err("refused");
    assert_eq!(parts(&err), (Code::Usage, "nothing to paste", ""));
}

#[test]
fn text_with_no_description_is_refused() {
    let dir = folder("A\n", None);
    for text in [
        " \n ",
        "(A)",
        "x",
        "2026-01-02",
        "(b) 2026-01-02",
        "id:z",
        "+a",
        "(b) @c k:1",
        "+a \u{a0} +b",
    ] {
        let err =
            paste_at(&dir, &[foreign(text)], &Place::End).expect_err(text);
        assert_eq!(err.code(), Code::InvalidValue, "{text}");
        assert_eq!(err.message(), "empty task", "{text}");
        assert_eq!(dir.todo(), "A\n", "{text}");
    }
}

#[test]
fn a_copy_that_would_start_with_a_stamp_keeps_its_text() {
    let held = "owner:z x 2026-09-01 foo\n2026-01-01\n\
                2026-01-01 2026-01-02 owner:z\n";
    let mut dir = folder(held, None);
    dir.config.include_creation = false;
    let lines = [
        foreign("B"),
        own("owner:z x 2026-09-01 foo"),
        own("2026-01-01"),
        own("2026-01-01 2026-01-02 owner:z"),
    ];
    paste_at(&dir, &lines, &Place::End).expect("pasted");
    assert_eq!(
        dir.todo(),
        format!(
            "{held}B id:aaaa\n2026-09-29 x 2026-09-01 foo id:bbbb\n\
             2026-09-29 2026-01-01 id:cccc\n\
             2026-09-29 2026-01-02 id:dddd\n"
        )
    );
}

#[test]
fn a_missing_anchor_is_refused_and_nothing_is_written() {
    let dir = folder("A\n", None);
    let err = paste_at(&dir, &[own("B")], &Place::After(anchor("9")))
        .expect_err("refused");
    assert_eq!(err.code(), Code::NoTask);
    assert_eq!(dir.todo(), "A\n");
}

fn delete(dir: &Dir, nr: &str) -> Outcome {
    del(
        &dir.env(),
        &parse_refs(nr).expect("refs"),
        super::ClaimOpts::default(),
    )
    .expect("del")
}

#[test]
fn a_move_gives_its_dependents_their_link_back() {
    let dir = folder("A id:a\nB dep:a\nC\n", None);
    delete(&dir, "1");
    assert_eq!(dir.todo(), "\nB\nC\n");
    let line = own_with("A id:a", vec![relink(2, "B dep:a", "B")]);
    let out = paste_at(&dir, &[line], &Place::After(anchor("3"))).expect("p");
    assert_eq!(dir.todo(), "\nB dep:a\nC\nA id:a\n");
    assert_eq!(messages(&out), ["moved 1 task", "relinked 2"]);
    assert_eq!(out.changed().len(), 1);
}

// Each is given only the links that the messages say, in place, whatever
// the order the dependents come in and the twins without any.
#[test]
fn a_dependent_of_two_moves_is_named_once() {
    let dir = folder("\n\nC +x\nD +x\nE +x\nF +x\n", None);
    let both = |nr, name: &str| {
        let before = format!("{name} dep:a dep:b +x");
        relink(nr, &before, &format!("{name} +x"))
    };
    let a = vec![both(3, "C"), both(4, "D"), both(5, "E"), both(6, "F")];
    let lost = Relink {
        lost: true,
        ..both(6, "F")
    };
    let b = vec![
        lost,
        both(4, "D"),
        both(3, "C"),
        relink(5, "E dep:b +y", "E +y"),
    ];
    let lines = [
        own_with("A id:a", a),
        own_with("B id:b", b),
        own_with("B id:b", vec![]),
    ];
    let out = paste_at(&dir, &lines, &Place::End).expect("p");
    assert_eq!(
        dir.todo(),
        "\n\nC dep:a dep:b +x\nD dep:a dep:b +x\nE dep:a +x\nF dep:a +x\n\
         A id:a\nB id:b\n2026-09-29 B id:aaaa\n"
    );
    assert_eq!(
        messages(&out),
        [
            "pasted 3 tasks (2 tasks moved)",
            "relinked 3, 4, 5, 6",
            "a dependent of b changed since; 5 changed since; \
             dep:b not restored",
        ]
    );
}

#[test]
fn a_dependent_that_changed_is_left_alone() {
    let dir = folder("\nB +y\nC dep:a +x\n", None);
    let line = own_with(
        "A id:a",
        vec![relink(2, "B dep:a", "B"), relink(3, "C dep:a +x", "C +x")],
    );
    let out = paste_at(&dir, &[line], &Place::After(anchor("3"))).expect("p");
    assert_eq!(dir.todo(), "\nB +y\nC dep:a +x\nA id:a\n");
    assert_eq!(
        messages(&out),
        ["moved 1 task", "2 changed since; dep:a not restored"]
    );
}

#[test]
fn a_dependent_that_is_gone_is_reported() {
    let dir = folder("\n\nC\n", None);
    let line = own_with(
        "A id:a",
        vec![
            relink(2, "B dep:a", "B"),
            relink(0, "Y dep:a", "Y"),
            relink(9, "Z dep:a", "Z"),
        ],
    );
    let out = paste_at(&dir, &[line], &Place::After(anchor("3"))).expect("p");
    assert_eq!(
        messages(&out),
        ["moved 1 task", "3 dependents of a are gone"]
    );
}

// For each id in the order of the lines: the gone, the changed the list
// lost, the rows changed, and the `dep:` once.
#[test]
fn dependents_not_given_back_are_counted_by_id() {
    let dir = folder("\nB +x\nC +x\nE\n", None);
    let lost = |before| Relink {
        lost: true,
        ..relink(4, before, "E")
    };
    let a = vec![
        relink(2, "B dep:a", "B"),
        lost("E dep:a"),
        relink(0, "Y dep:a", "Y"),
        relink(3, "C dep:a dep:p", "C"),
        lost("F dep:a"),
        relink(9, "Z dep:a", "Z"),
    ];
    let p = vec![relink(3, "C dep:a dep:p", "C"), relink(0, "W dep:p", "W")];
    let lines = [
        own_with("A id:a", a),
        own_with("P id:p", p),
        own_with("A id:a", vec![]),
    ];
    let out = paste_at(&dir, &lines, &Place::End).expect("p");
    assert_eq!(
        messages(&out),
        [
            "pasted 3 tasks (2 tasks moved)",
            "2 dependents of a are gone; 2 dependents of a changed since; \
             2, 3 changed since; dep:a not restored; a dependent of p is \
             gone; 3 changed since; dep:p not restored",
        ]
    );
}

/// A line `raw` whose cut took the `dep:` tags from the line `nr`, which
/// read `before`.
fn unlinked_by(raw: &str, nr: u32, before: &str) -> PasteLine {
    let after = before.split(" dep:").next().unwrap_or_default();
    own_with(raw, vec![relink(nr, before, after)])
}

/// The list, the lines pasted and where, the loop they would leave, and the
/// `undep` the hint names.
type Looped = (
    &'static str,
    Vec<PasteLine>,
    Place,
    &'static str,
    &'static str,
);

fn looped_pastes() -> Vec<Looped> {
    let a = |waits| own_with("A id:a dep:k", vec![relink(3, waits, "K id:k")]);
    let b = |waits| own_with("B id:b", vec![relink(3, waits, "K id:k")]);
    let copy = || unlinked_by("A id:a dep:x", 2, "B id:b dep:a");
    let moved = || unlinked_by("M id:m dep:b", 3, "X id:x dep:m");
    let end = |list, lines, looped| (list, lines, Place::End, looped, "");
    vec![
        end("A id:a\n", vec![own("B id:b dep:b")], "2 → 2"),
        end("A id:a dep:b\n", vec![own("B id:b dep:a")], "2 → 1 → 2"),
        (
            "\nB id:b\nC id:c dep:b\n",
            vec![unlinked_by("A id:a dep:c", 2, "B id:b dep:a")],
            Place::After(anchor("3")),
            "2 → 4 → 3 → 2",
            "3 on 2",
        ),
        end(
            "A id:a\nB id:b\n",
            vec![unlinked_by("A id:a dep:b", 2, "B id:b dep:a")],
            "2 → 3 → 2",
        ),
        end(
            "A id:a\nB id:b\nX id:x\nY id:y\n",
            vec![copy(), moved()],
            "2 → 5 → 3 → 6 → 2",
        ),
        (
            "\n\nX id:x\nY id:y\n",
            vec![
                unlinked_by("A id:a dep:y", 3, "X id:x dep:a"),
                unlinked_by("B id:b dep:x", 4, "Y id:y dep:b"),
            ],
            Place::After(anchor("4")),
            "3 → 5 → 4 → 6 → 3",
            "",
        ),
        end(
            "\n\nK id:k\nD\nB id:b\n",
            vec![a("K id:k dep:a dep:b"), b("K id:k dep:a dep:b")],
            "3 → 6 → 3",
        ),
        end(
            "\n\nK id:k\nD\n",
            vec![b("K id:k dep:a dep:b"), a("K id:k dep:a dep:b")],
            "3 → 6 → 3",
        ),
        // one with a loose link beside it
        end(
            "\n\nK id:k\n",
            vec![a("K id:k dep:a dep:b"), loose(b("K id:k dep:a dep:b"))],
            "3 → 4 → 3",
        ),
        // a second loop on a task that was on one
        end(
            "A id:a dep:b\nB id:b dep:a\n",
            vec![own_with(
                "C id:c dep:b",
                vec![relink(2, "B id:b dep:a dep:c", "B id:b dep:a")],
            )],
            "3 → 2 → 3",
        ),
    ]
}

fn check_looped((list, lines, place, looped, hint): Looped) {
    let dir = folder(list, None);
    let err = paste_at(&dir, &lines, &place).expect_err(list);
    assert_eq!(err.code(), Code::Cycle, "{list:?}");
    let want = format!("{looped} would be a dependency cycle");
    assert_eq!(err.message(), want, "{list:?}");
    let want =
        (!hint.is_empty()).then(|| format!("use lsty undep {hint} first"));
    assert_eq!(err.hint(&Lsty::CLI), want, "{list:?}");
    assert_eq!(dir.todo(), list, "wrote");
}

/// `line` with each of its links loose.
fn loose(mut line: PasteLine) -> PasteLine {
    if let PasteLine::Own { relink, .. } = &mut line {
        for link in relink {
            link.loose = true;
        }
    }
    line
}

/// The list, the line of done.txt, the lines pasted and where, the list
/// after, and what the paste says past the count.
type Loose = (
    &'static str,
    Option<&'static str>,
    Vec<PasteLine>,
    Place,
    &'static str,
    &'static [&'static str],
);

const fn at_end(
    list: &'static str,
    lines: Vec<PasteLine>,
    after: &'static str,
    said: &'static [&'static str],
) -> Loose {
    (list, None, lines, Place::End, after, said)
}

/// Pastes of one line with a loose link.
fn one_loose() -> Vec<Loose> {
    let a_on_b = || loose(unlinked_by("A id:a dep:b", 2, "B id:b dep:a"));
    let a_on_c = || unlinked_by("A id:a dep:c", 2, "B id:b dep:a");
    vec![
        at_end(
            "\nB id:b\n",
            vec![a_on_b()],
            "\nB id:b\nA id:a dep:b\n",
            &["2 → 3 → 2 would be a dependency cycle; dep:a not restored"],
        ),
        // below it the numbers move on
        (
            "\nB id:b\nC id:c dep:b\n",
            None,
            vec![loose(a_on_c())],
            Place::After(anchor("2")),
            "\nB id:b\nA id:a dep:c\nC id:c dep:b\n",
            &["2 → 3 → 4 → 2 would be a dependency cycle; dep:a not restored"],
        ),
        // through an archived task
        (
            "\nB id:b\n",
            Some("x 2026-09-01 D id:d dep:b\n"),
            vec![loose(unlinked_by("A id:a dep:d", 2, "B id:b dep:a"))],
            Place::End,
            "\nB id:b\nA id:a dep:d\n",
            &[
                "2 → 3 → done:1 → 2 would be a dependency cycle; dep:a not restored",
            ],
        ),
        // to a copy
        at_end(
            "A id:a\nB id:b\n",
            vec![a_on_b()],
            "A id:a\nB id:b\n2026-09-29 A dep:b id:aaaa\n",
            &["2 → 3 → 2 would be a dependency cycle; dep:a not restored"],
        ),
        // to a copy, whose `dep:` the line it copies has too
        at_end(
            "A id:a dep:b\nB id:b\n",
            vec![a_on_b()],
            "A id:a dep:b\nB id:b\n2026-09-29 A dep:b id:aaaa\n",
            &["2 → 3 → 2 would be a dependency cycle; dep:a not restored"],
        ),
        // to the one of two that is moved
        at_end(
            "\nB id:b\n",
            vec![own("A id:a dep:b"), a_on_b()],
            "\nB id:b\nA id:a dep:b\n2026-09-29 A dep:b id:aaaa\n",
            &["2 → 3 → 2 would be a dependency cycle; dep:a not restored"],
        ),
        // through the other line pasted
        at_end(
            "\n\nD id:d\n",
            vec![
                loose(unlinked_by("A id:a dep:b", 3, "D id:d dep:a")),
                own("B id:b dep:d"),
            ],
            "\n\nD id:d\nA id:a dep:b\nB id:b dep:d\n",
            &["3 → 4 → 5 → 3 would be a dependency cycle; \
               dep:a not restored"],
        ),
    ]
}

/// A paste of one line with several loose links: the first row is said with
/// its loop, in whatever order the yank has them.
fn many_loose() -> Vec<Loose> {
    vec![at_end(
        "\n\nX id:x\nY id:y\nZ id:z\n",
        vec![loose(own_with(
            "A id:a dep:x dep:y dep:z",
            vec![
                relink(5, "Z id:z dep:a", "Z id:z"),
                relink(3, "X id:x dep:a", "X id:x"),
                relink(4, "Y id:y dep:a", "Y id:y"),
            ],
        ))],
        "\n\nX id:x\nY id:y\nZ id:z\nA id:a dep:x dep:y dep:z\n",
        &["3 → 6 → 3 would be a dependency cycle; \
               4, 5 would be on one too; dep:a not restored"],
    )]
}

/// Pastes of lines whose links are on a loop together, or on one each.
fn several_loose() -> Vec<Loose> {
    let a_on_y = || loose(unlinked_by("A id:a dep:y", 3, "X id:x dep:a"));
    let b_on_x = || unlinked_by("B id:b dep:x", 4, "Y id:y dep:b");
    let k = |raw| {
        loose(own_with(
            raw,
            vec![relink(3, "K id:k dep:a dep:b", "K id:k")],
        ))
    };
    vec![
        // only together on a loop: both, or the one that is loose
        at_end(
            "\n\nX id:x\nY id:y\n",
            vec![a_on_y(), loose(b_on_x())],
            "\n\nX id:x\nY id:y\nA id:a dep:y\nB id:b dep:x\n",
            &["3 → 5 → 4 → 6 → 3 would be a dependency cycle; \
               dep:a not restored; \
               4 would be on one too; dep:b not restored"],
        ),
        at_end(
            "\n\nX id:x\nY id:y\n",
            vec![a_on_y(), b_on_x()],
            "\n\nX id:x\nY id:y dep:b\nA id:a dep:y\nB id:b dep:x\n",
            &[
                "relinked 4",
                "3 → 5 → 4 → 6 → 3 would be a dependency cycle; \
                 dep:a not restored",
            ],
        ),
        // on two loops: the one named is of the first line
        at_end(
            "\n\nX id:x\nY id:y\n",
            vec![
                loose(unlinked_by("B id:b dep:y", 4, "Y id:y dep:b")),
                loose(unlinked_by("A id:a dep:x", 3, "X id:x dep:a")),
            ],
            "\n\nX id:x\nY id:y\nB id:b dep:y\nA id:a dep:x\n",
            &[
                "4 → 5 → 4 would be a dependency cycle; dep:b not restored; \
               3 would be on one too; dep:a not restored",
            ],
        ),
        // one dependent on two loops, and on one of two lines
        at_end(
            "\n\nK id:k\n",
            vec![k("B id:b dep:k"), k("A id:a dep:k")],
            "\n\nK id:k\nB id:b dep:k\nA id:a dep:k\n",
            &[
                "3 → 4 → 3 would be a dependency cycle; dep:b not restored; \
               3 would be on one too; dep:a not restored",
            ],
        ),
        at_end(
            "\n\nK id:k\n",
            vec![k("B id:b"), k("A id:a dep:k")],
            "\n\nK id:k dep:b\nB id:b\nA id:a dep:k\n",
            &[
                "relinked 3",
                "3 → 5 → 3 would be a dependency cycle; dep:a not restored",
            ],
        ),
    ]
}

/// Pastes whose links close no loop, or one with a link the list has again.
fn loose_past_others() -> Vec<Loose> {
    let a_on_c = || unlinked_by("A id:a dep:c", 2, "B id:b dep:a");
    let m_on_b = || loose(unlinked_by("M id:m dep:b", 3, "C id:c dep:m"));
    vec![
        // on no loop: one the list has is none of its own
        at_end(
            "\nB id:b\n",
            vec![loose(unlinked_by("A id:a", 2, "B id:b dep:a"))],
            "\nB id:b dep:a\nA id:a\n",
            &["relinked 2"],
        ),
        at_end(
            "D id:d dep:b\nB id:b dep:d\n",
            vec![loose(own_with(
                "A id:a",
                vec![relink(2, "B id:b dep:d dep:a", "B id:b dep:d")],
            ))],
            "D id:d dep:b\nB id:b dep:d dep:a\nA id:a\n",
            &["relinked 2"],
        ),
        // nothing waits for the second, so no loop is looked for there
        at_end(
            "\n\nX id:x\nY id:y\nW dep:x\n",
            vec![
                loose(unlinked_by("A id:a", 3, "X id:x dep:a")),
                loose(unlinked_by("B id:b", 4, "Y id:y dep:b")),
            ],
            "\n\nX id:x dep:a\nY id:y dep:b\nW dep:x\nA id:a\nB id:b\n",
            &["relinked 3, 4"],
        ),
        // past a task with no link, with one given to the task after it
        at_end(
            "\n\nX id:x\nN\nD id:d\n",
            vec![
                loose(unlinked_by("P id:p dep:x", 5, "D id:d dep:p")),
                unlinked_by("Q id:q dep:d", 4, "N dep:q"),
            ],
            "\n\nX id:x\nN dep:q\nD id:d dep:p\nP id:p dep:x\nQ id:q dep:d\n",
            &["relinked 4, 5"],
        ),
        // through a link that the paste does not give: one to a copy of what
        // is waited for, and one of a task that changed
        at_end(
            "A id:a\nB id:b dep:a\nC id:c\n",
            vec![a_on_c(), m_on_b()],
            "A id:a\nB id:b dep:a\nC id:c dep:m\n\
             2026-09-29 A dep:c id:aaaa\nM id:m dep:b\n",
            &["relinked 3"],
        ),
        at_end(
            "\nB +y id:b\nC id:c\n",
            vec![a_on_c(), m_on_b()],
            "\nB +y id:b\nC id:c dep:m\nA id:a dep:c\nM id:m dep:b\n",
            &["relinked 3", "2 changed since; dep:a not restored"],
        ),
        // through one that the list has again
        at_end(
            "\nB id:b dep:a\nC id:c\n",
            vec![a_on_c(), m_on_b()],
            "\nB id:b dep:a\nC id:c\nA id:a dep:c\nM id:m dep:b\n",
            &["3 → 5 → 2 → 4 → 3 would be a dependency cycle; \
               dep:m not restored"],
        ),
    ]
}

/// Links a step refused for a loop cut are left off where they would be on
/// one, and said; the paste gives the others.
#[test]
fn a_loose_link_that_would_be_on_a_loop_is_left_off() {
    let all = [
        one_loose(),
        many_loose(),
        several_loose(),
        loose_past_others(),
    ];
    for (list, done, lines, place, after, said) in all.into_iter().flatten() {
        let dir = folder(list, done);
        let out = paste_at(&dir, &lines, &place).expect(list);
        assert_eq!(dir.todo(), after, "{list:?}");
        assert_eq!(messages(&out)[1..], *said, "{list:?}");
    }
}

/// A paste that would leave a loop, as a copy or a move, is refused and names
/// it, whatever the order of the lines cut; the hint cuts a link of it that
/// the list held, when it held one.
#[test]
fn a_paste_that_would_leave_a_loop_is_refused() {
    looped_pastes().into_iter().for_each(check_looped);
}

#[test]
fn copies_and_foreign_text_get_an_id_and_moves_keep_theirs() {
    let dir = folder("A id:a\nB\n", None);
    // The moved line keeps the id the draw would pick first.
    let lines = [foreign("one"), own("A id:a"), own("C id:aaaa")];
    paste_at(&dir, &lines, &Place::End).expect("paste");
    assert_eq!(
        dir.todo(),
        "A id:a\nB\n2026-09-29 one id:bbbb\n2026-09-29 A id:cccc\nC id:aaaa\n"
    );
}

/// The list, the lines pasted, their dependent on line 2 before the cut
/// took its `dep:` on them, the ids of the other lines of the cut, the list
/// after and what the paste says.
type Copied = (
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static [&'static str],
);

const COPIED: &[Copied] = &[
    (
        "A id:a\nB dep:c\n",
        &["A id:a"],
        "B dep:a dep:c",
        &[],
        "A id:a\nB dep:aaaa dep:c\n2026-09-29 A id:aaaa\n",
        &["pasted 1 task", "relinked 2"],
    ),
    // waiting for the line's id again, it gets no second link
    (
        "A id:a\nB dep:a\n",
        &["A id:a"],
        "B dep:a",
        &[],
        "A id:a\nB dep:a\n2026-09-29 A id:aaaa\n",
        &["pasted 1 task"],
    ),
    // gone since the cut, as for a move
    (
        "A id:a\n\n",
        &["A id:a"],
        "B dep:a",
        &[],
        "A id:a\n\n2026-09-29 A id:aaaa\n",
        &["pasted 1 task", "a dependent of a is gone"],
    ),
    (
        "A id:a\nB +y\n",
        &["A id:a"],
        "B dep:a",
        &[],
        "A id:a\nB +y\n2026-09-29 A id:aaaa\n",
        &["pasted 1 task", "2 changed since; dep:a not restored"],
    ),
    // a dependent of a copy and a move waits for the copy and the line moved
    (
        "A id:a\nC\n",
        &["A id:a", "B id:b"],
        "C dep:a dep:b",
        &[],
        "A id:a\nC dep:aaaa dep:b\n2026-09-29 A id:aaaa\nB id:b\n",
        &["pasted 2 tasks (1 task moved)", "relinked 2"],
    ),
    // of a line pasted twice, for the line moved
    (
        "X\nC\n",
        &["A id:a", "A id:a"],
        "C dep:a",
        &[],
        "X\nC dep:a\nA id:a\n2026-09-29 A id:aaaa\n",
        &["pasted 2 tasks (1 task moved)", "relinked 2"],
    ),
    // and of two copies, for both copies
    (
        "A id:a\nC\nB id:b\n",
        &["A id:a", "B id:b"],
        "C dep:a dep:b",
        &[],
        "A id:a\nC dep:aaaa dep:bbbb\nB id:b\n2026-09-29 A id:aaaa\n2026-09-29 B id:bbbb\n",
        &["pasted 2 tasks", "relinked 2"],
    ),
    // of a line moved, on a loop the paste has no part in
    (
        "A id:a dep:b\nB id:b dep:a\n",
        &["C id:c"],
        "B id:b dep:a dep:c",
        &[],
        "A id:a dep:b\nB id:b dep:a dep:c\nC id:c\n",
        &["moved 1 task", "relinked 2"],
    ),
    // of a line cut that is not pasted, not again
    (
        "A id:a\nH +x\n",
        &["A id:a", "C id:c"],
        "H dep:a dep:b dep:c +x",
        &["b"],
        "A id:a\nH dep:aaaa dep:c +x\n2026-09-29 A id:aaaa\nC id:c\n",
        &["pasted 2 tasks (1 task moved)", "relinked 2"],
    ),
];

#[test]
fn a_paste_gives_its_dependents_a_link_to_it() {
    for &(list, pasted, waited, others, after, said) in COPIED {
        let dir = folder(list, None);
        let ids = pasted
            .iter()
            .flat_map(|p| p.split(' '))
            .filter_map(|w| w.strip_prefix("id:"));
        let left = ids
            .chain(others.iter().copied())
            .fold(waited.to_owned(), |left, id| {
                left.replace(&format!(" dep:{id}"), "")
            });
        let lines: Vec<_> = (pasted.iter())
            .map(|p| own_with(p, vec![relink(2, waited, &left)]))
            .collect();
        let out = paste_at(&dir, &lines, &Place::End).expect("paste");
        assert_eq!(dir.todo(), after, "{list:?}");
        assert_eq!(messages(&out), said, "{list:?}");
    }
}

#[test]
fn an_id_held_in_the_done_file_makes_a_copy() {
    let dir = folder("B\n", Some("x 2026-09-01 A id:ab\n"));
    let out = paste_at(&dir, &[own("A id:ab")], &Place::End).expect("paste");
    assert_eq!(messages(&out), ["pasted 1 task"]);
}

#[test]
fn a_pasted_dep_must_name_a_task() {
    // A stale copy, and a cut line, with an id or none, whose target went
    // while it was held.
    for (todo, line) in [
        ("B id:b\n", "B id:b dep:a"),
        ("C\n", "B id:b dep:a"),
        ("C\n", "B dep:a"),
    ] {
        let dir = folder(todo, None);
        let lines = [own(line)];
        let err = paste_at(&dir, &lines, &Place::End).expect_err("refused");
        assert_eq!(err.code(), Code::NoTask);
        assert_eq!(dir.todo(), todo);
    }
}

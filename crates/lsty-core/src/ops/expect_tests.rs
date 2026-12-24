use super::{
    Actor, PriPair, Target,
    expect::Expect,
    parse_one, pri,
    test_util::{folder, parts},
};
use crate::{
    errs::{Code, Field, Nr, Source, lossy, squash_bytes},
    list::{expect_arg, seen_text},
    todotxt::Priority,
    visible::visible_bytes,
};

const FILE: &str =
    "Call client +work\nAdd CLI ls id:k3f9\nWrite docs\nid:n0n3\n";

/// Text and what squashing leaves.
const SQUASH: &[(&str, &str)] = &[
    ("", ""),
    ("   ", ""),
    ("a", "a"),
    (" a  b\t\tc\n", "a b c"),
    ("a\u{a0}b\u{3000}c", "a b c"),
];

#[test]
fn squash_collapses_whitespace_and_trims() {
    for (text, want) in SQUASH {
        assert_eq!(squash_bytes(text.as_bytes()), want.as_bytes(), "{text:?}");
    }
}

/// Guard text, exact, line, whether it holds.
type Row = (&'static str, bool, i64, bool);

const HOLDS: &[Row] = &[
    ("Call client", true, 1, true),
    ("Call  client", true, 1, true),
    ("  Call client ", true, 1, true),
    ("Call", true, 1, false),
    ("call client", true, 1, false),
    ("Callclient", true, 1, false),
    ("Call client +work", true, 1, false),
    ("Add CLI ls", true, 2, true),
    ("client", false, 1, true),
    ("client +work", false, 1, true),
    ("Call  client   +work", false, 1, true),
    ("CLIENT", false, 1, false),
    ("invoice", false, 1, false),
    ("id:k3f9", false, 2, true),
    ("docs", false, 3, true),
    // drawn as U+FFFD, so there is something to see
    ("\u{2028}", false, 4, false),
    ("\u{85}", false, 4, false),
];

/// Guards with nothing to see: white space, and the pictures of the
/// control characters that are.
const BLANK: [&str; 8] = [
    "", " \t ", "\u{3000}", "\u{2409}", "\u{240a}", "\u{240b}", "\u{240c}",
    "\u{240d}",
];

/// Line `nr` of the todo file, guarded.
fn guarded(nr: i64, text: &str, exact: bool) -> Target {
    let mut target = Target::todo(nr);
    target.set_expect(text, exact);
    target
}

fn set_a(target: Target) -> PriPair {
    PriPair {
        target,
        priority: Some(Priority::A),
    }
}

#[test]
fn the_guard_holds_as_the_rules_say() {
    // A blank guard is for a task with no text, and no other.
    let blank = BLANK.map(|t| [(t, false, 1, false), (t, false, 4, true)]);
    for (text, exact, nr, holds) in HOLDS.iter().chain(blank.as_flattened()) {
        let dir = folder(FILE, None);
        let target = guarded(*nr, text, *exact);
        let got = pri(&dir.env(), &[set_a(target)]);
        assert_eq!(got.is_ok(), *holds, "{text:?} exact={exact} on {nr}");
        if !holds {
            let err = got.unwrap_err();
            assert_eq!(err.code(), Code::ExpectMismatch);
            assert_eq!(dir.todo(), FILE, "nothing changed");
        }
    }
}

#[test]
fn a_mismatch_names_the_task_and_both_texts() {
    let dir = folder(FILE, None);
    let target = guarded(2, "Add", true);
    let err = pri(&dir.env(), &[set_a(target)]).unwrap_err();
    assert_eq!(
        parts(&err),
        (
            Code::ExpectMismatch,
            "task 2 is \"Add CLI ls\", expected \"Add\"",
            ""
        )
    );
    let task = err.task().unwrap();
    assert_eq!(
        (task.nr.get(), task.source, task.id.as_deref()),
        (2, Source::Todo, Some("k3f9"))
    );
    assert_eq!(err.text("expected"), Some("Add"));
    assert_eq!(err.text("actual"), Some("Add CLI ls"));
}

#[test]
fn a_guarded_line_past_the_end_or_blank_is_a_mismatch() {
    for (file, nr) in [(FILE, 9), ("Call\n\nDocs\n", 2)] {
        let dir = folder(file, None);
        let target = guarded(nr, "x", false);
        let err = pri(&dir.env(), &[set_a(target)]).unwrap_err();
        assert_eq!(
            err.message(),
            format!("task {nr} does not exist, expected \"x\"")
        );
        assert_eq!(err.field("actual"), Some(&Field::Null));
        assert_eq!(err.place(), Some((nr, Source::Todo)));
    }
}

#[test]
fn an_unguarded_blank_line_is_still_gone_or_missing() {
    let dir = folder("Call\n\nDocs\n", None);
    let out = pri(&dir.env(), &[set_a(Target::todo(2))]).unwrap();
    assert!(out.no_op());
    let err = pri(&dir.env(), &[set_a(Target::todo(9))]).unwrap_err();
    assert_eq!(err.code(), Code::NoTask);
}

#[test]
fn the_second_guard_failing_changes_nothing() {
    let dir = folder(FILE, None);
    let pairs = [
        set_a(guarded(1, "Call", false)),
        set_a(guarded(3, "nope", false)),
    ];
    let err = pri(&dir.env(), &pairs).unwrap_err();
    assert_eq!(err.code(), Code::ExpectMismatch);
    assert_eq!(dir.todo(), FILE);
}

#[test]
fn a_guard_works_for_an_agent_too() {
    let dir = folder(FILE, None);
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let ok = guarded(1, "Call client", true);
    assert!(pri(&env, &[set_a(ok)]).is_ok());
    let bad = guarded(3, "docs", true);
    assert_eq!(
        pri(&env, &[set_a(bad)]).unwrap_err().code(),
        Code::ExpectMismatch
    );
}

#[test]
fn bytes_that_are_not_utf8_stay_in_their_word() {
    assert_eq!(squash_bytes(b"  a\xff \t b\xfe\xfd  "), b"a\xff b\xfe\xfd");
    assert_eq!(squash_bytes(b"\xff"), b"\xff");
    assert_eq!(squash_bytes(b" \n "), b"");
}

#[test]
fn an_id_reference_takes_no_guard() {
    let mut target = parse_one("pri", "id:k3f9").expect("a reference");
    target.set_expect("Add", false);
    assert!(target.expect().is_none());
    assert_eq!(target.source(), None);
    let mut line = parse_one("pri", "done:2").expect("a reference");
    line.set_expect("Add", true);
    assert_eq!(line.reference(), "done:2");
    assert_eq!(line.expect(), Some(&Expect::new("Add", true)));
}

/// Lines whose text a command line cannot carry as it is, or has none.
const PRINTED: &[&[u8]] = &[
    b"id:k",
    b"+proj id:k",
    b"due:2026-10-01 id:k",
    b"caf\xe9 A id:k",
    b"Call \x1b[31mred\x1b[0m now id:k",
    b"a\0b id:k",
    b"say 'so' id:k",
    b"a\\'b\\ id:k",
    b"a\tb id:k",
    "a\u{2028}b id:k".as_bytes(),
    "a\u{85}b\u{202e}c id:k".as_bytes(),
    b"a\xe2\x80b\x0bc id:k",
];

#[test]
fn the_guard_printed_for_a_task_holds_on_it() {
    for raw in PRINTED {
        let file = [*raw, b"\nB\n"].concat();
        let dir = folder(&file, None);
        let snap = dir.env().load().unwrap();
        let task = snap.at(Source::Todo, Nr::new(1).unwrap()).unwrap();
        let arg = expect_arg(&snap, task);
        assert!(!arg.chars().any(char::is_control), "{arg:?}");
        let quoted = arg.strip_prefix("--expect '").unwrap();
        let printed = quoted.strip_suffix('\'').unwrap();
        let printed = printed.replace("'\\''", "'").replace("'\\\\'", "\\");
        // What an agent and a person read back, the true bytes of the
        // text, the text as the JSON and the list show it, and a fragment:
        // the line as a person saw it, and its bytes.
        let text = snap.line(task).text();
        let guards = [
            (lossy(&text).into_bytes(), true),
            (visible_bytes(&text).into_owned(), true),
            (printed.clone().into_bytes(), true),
            (printed.into_bytes(), false),
            (text, true),
            (seen_text(raw), false),
            (raw.to_vec(), false),
        ];
        for (guard, exact) in guards {
            let dir = folder(&file, None);
            let mut line = Target::todo(1);
            line.set_expect(guard.clone(), exact);
            let got = pri(&dir.env(), &[set_a(line)]);
            assert!(got.is_ok(), "{guard:?} {exact} on {raw:?}");
        }
    }
    // A refusal keeps the true bytes.
    let dir = folder(b"caf\xe9 A\nB\n", None);
    let mut stale = Target::todo(2);
    stale.set_expect(&b"caf\xe9 A"[..], true);
    let err = pri(&dir.env(), &[set_a(stale)]).unwrap_err();
    assert_eq!(err.code(), Code::ExpectMismatch);
    assert_eq!(err.message(), "task 2 is \"B\", expected \"caf\\xe9 A\"");
}

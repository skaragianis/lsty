use std::{
    fs,
    time::{Duration, SystemTime},
};

use super::{
    PriPair, Target, depri, parse_letter, pri,
    test_util::{folder, follow, pair, parts, said, shared},
};
use crate::{
    errs::{Code, Source},
    todotxt::Priority,
};

/// Name, file, pairs, file after, messages, whether nothing changed.
type Row = (
    &'static str,
    &'static str,
    &'static [(i64, Option<Priority>)],
    &'static str,
    &'static [&'static str],
    bool,
);

const PRI: &[Row] = &[
    (
        "set",
        "Buy milk\n",
        &[(1, Some(Priority::A))],
        "(A) Buy milk\n",
        &["1 prioritized (A)"],
        false,
    ),
    (
        "change",
        "(A) Buy\n",
        &[(1, Priority::new(b'B'))],
        "(B) Buy\n",
        &["1 re-prioritized from (A) to (B)"],
        false,
    ),
    (
        "already",
        "(A) Buy\n",
        &[(1, Some(Priority::A))],
        "(A) Buy\n",
        &["1 already has priority (A)"],
        true,
    ),
    (
        "gone line is skipped",
        "Buy\n\nCall\n",
        &[(2, Some(Priority::A)), (3, Priority::new(b'B'))],
        "Buy\n\n(B) Call\n",
        &["2 already gone", "3 prioritized (B)"],
        false,
    ),
    (
        "crlf and no final newline",
        "Buy\r\nCall\r\nMail",
        &[(1, Some(Priority::A))],
        "(A) Buy\r\nCall\r\nMail",
        &["1 prioritized (A)"],
        false,
    ),
    (
        "same target twice with one letter",
        "Buy\n",
        &[(1, Some(Priority::A)), (1, Some(Priority::A))],
        "(A) Buy\n",
        &["1 prioritized (A)"],
        false,
    ),
];

fn old_time() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000)
}

fn modified(path: &std::path::Path) -> SystemTime {
    fs::metadata(path).expect("stat").modified().expect("mtime")
}

#[test]
fn pri_rows() {
    for (name, todo, pairs, want, msgs, noop) in PRI {
        let dir = folder(todo, None);
        let file = fs::File::options()
            .write(true)
            .open(&dir.found.todo)
            .expect("open");
        file.set_modified(old_time()).expect("set mtime");
        drop(file);
        let pairs: Vec<PriPair> =
            pairs.iter().map(|(nr, l)| pair(*nr, *l)).collect();
        let out = pri(&dir.env(), &pairs).expect(name);
        assert_eq!(dir.todo(), *want, "{name}");
        assert_eq!(out.messages(), said(msgs), "{name}");
        assert_eq!(out.no_op(), *noop, "{name}");
        assert_eq!(out.undo().is_none(), *noop, "{name}");
        let untouched = modified(&dir.found.todo) == old_time();
        assert_eq!(untouched, *noop, "{name}: modification time");
    }
}

#[test]
fn result_tasks() {
    let dir = folder("Buy milk\n", None);
    let out = pri(&dir.env(), &[pair(1, Some(Priority::A))]).unwrap();
    let after: Vec<&[u8]> = out
        .tasks_after()
        .map(|i| out.after().line(i).raw())
        .collect();
    let before: Vec<&[u8]> = out
        .tasks_before()
        .map(|i| out.read().line(i).raw())
        .collect();
    assert_eq!(after, [b"(A) Buy milk".as_slice()], "tasks");
    assert_eq!(before, [b"Buy milk".as_slice()], "before");
    assert!(!out.renumbered());
}

/// Name, file, file after, message, whether nothing changed.
type DepriRow = (&'static str, &'static str, &'static str, &'static str, bool);

const DEPRI: &[DepriRow] = &[
    (
        "remove",
        "(A) 2026-09-20 Buy\n",
        "2026-09-20 Buy\n",
        "1 deprioritized",
        false,
    ),
    ("none", "Buy\n", "Buy\n", "1 has no priority", true),
    // text that would read as a stamp gets today in front and stays text
    (
        "x text",
        "(A) x Fix\n",
        "2026-09-29 x Fix\n",
        "1 deprioritized",
        false,
    ),
    (
        "x and a tag only",
        "(A) x +p\n",
        "2026-09-29 x +p\n",
        "1 deprioritized",
        false,
    ),
    (
        "second priority",
        "(A) (A) Fix\n",
        "2026-09-29 (A) Fix\n",
        "1 deprioritized",
        false,
    ),
    (
        "second priority, the last letter",
        "(A) (Z) Fix\n",
        "2026-09-29 (Z) Fix\n",
        "1 deprioritized",
        false,
    ),
    (
        "its own date stays the only one",
        "(A) 2026-01-01 x Fix\n",
        "2026-01-01 x Fix\n",
        "1 deprioritized",
        false,
    ),
    (
        "spaces keep their bytes",
        "(A)  Fix  two \n",
        " Fix  two \n",
        "1 deprioritized",
        false,
    ),
];

#[test]
fn depri_rows() {
    for (name, todo, want, msg, noop) in DEPRI {
        let dir = folder(todo, None);
        let out = depri(&dir.env(), &[Target::todo(1)]).expect(name);
        assert_eq!(dir.todo(), *want, "{name}");
        assert_eq!(out.messages(), said(&[msg]), "{name}");
        assert_eq!(out.no_op(), *noop, "{name}");
    }
}

#[test]
fn depri_twice_acts_once() {
    let dir = folder("(A) Buy\n", None);
    let targets = [Target::todo(1), Target::todo(1)];
    let out = depri(&dir.env(), &targets).unwrap();
    assert_eq!(out.messages(), said(&["1 deprioritized"]));
    assert_eq!(dir.todo(), "Buy\n");
}

#[test]
fn depri_done() {
    let dir = folder("x 2026-09-28 (A) Fix\n", None);
    let err = depri(&dir.env(), &[Target::todo(1)]).unwrap_err();
    assert_eq!(
        parts(&err),
        (Code::WrongState, "1 is done", "use lsty reopen 1 first")
    );
    assert_eq!(err.text("state"), Some("done"));
    // the hint repeats the whole call with the reopen, but where the half of
    // a line is beside a twin, which takes a new id first; and it is for the
    // refused line alone when the id is on more lines than a hint reads
    let half = "x 2026-09-28 (A) Fix id:k\n";
    let twin = format!("{half}x 2026-09-28 C id:k\nx 2026-09-28 D id:k\n");
    let records =
        |n| half.to_owned() + &"x 2026-09-27 (A) Fix id:k\n".repeat(n);
    let new_id = "use lsty id done:2 --expect 'C' to give one a new id";
    let twin_of_many =
        records(22).replacen('\n', "\nx 2026-09-28 C id:k\n", 1);
    let rows = [
        (None, "use lsty reopen 2 1 first"),
        (Some(twin), new_id),
        (Some(twin_of_many), new_id),
        (Some(records(21)), "use lsty reopen 2 1 first"),
        (Some(records(22)), "use lsty reopen 1 first"),
        (Some(records(44)), "use lsty reopen 1 first"),
        (Some(records(45)), "use lsty reopen 1 first"),
    ];
    for (done, hint) in rows {
        let dir = folder(format!("{half}(B) Plan\n"), done.as_deref());
        let err = depri(&dir.env(), &[Target::todo(2), Target::todo(1)]);
        assert_eq!(parts(&err.unwrap_err()).2, hint);
        let pairs = [pair(2, None), pair(1, None)];
        let err = pri(&dir.env(), &pairs).unwrap_err();
        assert_eq!(parts(&err).2, hint);
        follow(&dir.env(), hint);
    }
    // nor is a whole call judged of more words than that, a line named twice
    // counted once
    let short = "x 2026-09-25 C id:k\nx 2026-09-24 C id:k\n";
    let done = Target::at(Source::Done, 3);
    let calls = [
        (vec![Target::todo(3), done, Target::todo(2)], "3"),
        (vec![Target::todo(2), Target::todo(2)], "2 2"),
    ];
    for words in ["w ".repeat(34), "w".repeat(34 * 64) + " "] {
        let long = |day: i64| format!("x 2026-09-{day} {words}id:k\n");
        let todo = format!("Plan\n{}{}", long(27), long(28));
        for (call, hinted) in &calls {
            let dir = folder(&*todo, Some(&format!("{short}{}", long(28))));
            let err = depri(&dir.env(), call).unwrap_err();
            let hint = format!("use lsty reopen {hinted} first");
            assert_eq!(parts(&err).2, hint);
            follow(&dir.env(), &hint);
        }
    }
}

#[test]
fn conflicting_pairs() {
    let rows = [
        [pair(1, None), pair(1, Priority::new(b'B'))],
        [pair(1, Priority::new(b'B')), pair(1, None)],
        [pair(1, Some(Priority::A)), pair(1, Priority::new(b'B'))],
    ];
    for pairs in rows {
        let dir = folder("(A) Buy\n", None);
        let err = pri(&dir.env(), &pairs).unwrap_err();
        assert_eq!(err.code(), Code::Usage, "{pairs:?}");
        assert_eq!(dir.todo(), "(A) Buy\n", "{pairs:?}");
    }
}

#[test]
fn pairs_set_and_clear() {
    let dir = folder("(C) Buy\nCall\n", None);
    let out =
        pri(&dir.env(), &[pair(1, None), pair(2, Some(Priority::A))]).unwrap();
    assert_eq!(dir.todo(), "Buy\n(A) Call\n");
    assert_eq!(
        out.messages(),
        said(&["1 deprioritized", "2 prioritized (A)"])
    );
    let undo = out.undo().expect("undo");
    assert_eq!(undo.files.len(), 1);
    assert_eq!(undo.files[0].post(), shared(&["Buy", "(A) Call"]));
}

#[test]
fn an_empty_letter_is_invalid() {
    let err = parse_letter("").unwrap_err();
    assert_eq!(err.code(), Code::InvalidValue);
}

#[test]
fn letters_in_either_case() {
    assert_eq!(parse_letter("b").ok(), Priority::new(b'B'));
    assert_eq!(parse_letter("Z").ok(), Priority::new(b'Z'));
    for bad in ["1", "ab", "(A)", " A", "ı", "ſ"] {
        let err = parse_letter(bad).unwrap_err();
        let message = format!("priority {bad} is not a letter from A to Z");
        assert_eq!(parts(&err), (Code::InvalidValue, message.as_str(), ""));
        assert_eq!(err.text("field"), Some("priority"));
        assert_eq!(err.text("value"), Some(bad));
    }
}

/// Name, file, done file, target, priority, code, message, hint, state.
type ErrRow = (
    &'static str,
    &'static str,
    Option<&'static str>,
    (Source, i64),
    Option<Priority>,
    Code,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const ERRORS: &[ErrRow] = &[
    (
        "done task",
        "x 2026-09-28 Fix\n",
        None,
        (Source::Todo, 1),
        Some(Priority::A),
        Code::WrongState,
        "1 is done",
        "use lsty reopen 1 first",
        Some("done"),
    ),
    // a done task that reopening would empty goes by deleting it
    (
        "done task of a priority only",
        "x 2026-09-28 pri:A\n",
        None,
        (Source::Todo, 1),
        Some(Priority::A),
        Code::WrongState,
        "1 is done",
        "use lsty del 1",
        Some("done"),
    ),
    // the reopening would leave the twin, so the hint is its own
    (
        "done task, its half beside a twin",
        "x 2026-09-28 Fix id:k\n",
        Some("x 2026-09-28 Fix id:k\nx 2026-09-28 Plan id:k\n"),
        (Source::Todo, 1),
        Some(Priority::A),
        Code::WrongState,
        "1 is done",
        "use lsty id done:2 --expect 'Plan' to give one a new id",
        Some("done"),
    ),
    (
        "done file",
        "Buy\n",
        Some("x 2026-09-28 Fix\n"),
        (Source::Done, 1),
        Some(Priority::A),
        Code::WrongState,
        "done:1 is archived",
        "use lsty reopen done:1 first",
        Some("done"),
    ),
    (
        "nr zero",
        "Buy\n",
        None,
        (Source::Todo, 0),
        Some(Priority::A),
        Code::NoTask,
        "no task 0",
        "",
        None,
    ),
    (
        "past the end",
        "Buy\n",
        None,
        (Source::Todo, 2),
        Some(Priority::A),
        Code::NoTask,
        "no task 2",
        "",
        None,
    ),
];

#[test]
fn pri_errors() {
    for (name, todo, done, (source, nr), priority, code, msg, hint, state) in
        ERRORS
    {
        let dir = folder(todo, *done);
        let target = Target::at(*source, *nr);
        let pairs = [PriPair {
            target,
            priority: *priority,
        }];
        let err = pri(&dir.env(), &pairs).unwrap_err();
        assert_eq!(parts(&err), (*code, *msg, *hint), "{name}");
        assert_eq!(err.text("state"), *state, "{name}");
        assert_eq!(dir.todo(), *todo, "{name}: file");
        follow(&dir.env(), hint);
    }
}

#[test]
fn invalid_value_names_the_field() {
    let err = parse_letter("AB").unwrap_err();
    assert_eq!(err.text("field"), Some("priority"));
    assert_eq!(err.text("value"), Some("AB"));
}

#[test]
fn a_missing_later_target_changes_nothing() {
    let dir = folder("a\nb\nc\n", None);
    let err = pri(
        &dir.env(),
        &[pair(1, Some(Priority::A)), pair(9, Priority::new(b'B'))],
    )
    .unwrap_err();
    assert_eq!(parts(&err).0, Code::NoTask);
    assert_eq!(dir.todo(), "a\nb\nc\n");
}

#[test]
fn different_letters_for_one_target() {
    let dir = folder("Buy\n", None);
    let err = pri(
        &dir.env(),
        &[pair(1, Some(Priority::A)), pair(1, Priority::new(b'B'))],
    )
    .unwrap_err();
    assert_eq!(err.code(), Code::Usage);
    assert_eq!(dir.todo(), "Buy\n");
}

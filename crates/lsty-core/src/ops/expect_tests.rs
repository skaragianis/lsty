use std::io::ErrorKind;

use super::{
    Actor, PriPair, Target,
    expect::Expect,
    parse_one, pri,
    test_util::{folder, parts},
};
use crate::{
    errs::{Code, Field, Hint, Msg, Nr, Source, lossy},
    list::{expect_arg, seen_text},
    todotxt::Priority,
    visible::{is_gap, is_squashed, visible_bytes, write_seen},
};

/// `bytes` as a person sees them, a character at a time.
fn slow(bytes: &[u8]) -> Vec<u8> {
    let mut squashed = Vec::new();
    for chunk in bytes.utf8_chunks() {
        let chars = chunk.valid().chars();
        let one_gap = chars.map(|c| if is_gap(c) { ' ' } else { c });
        squashed.extend(one_gap.collect::<String>().bytes());
        squashed.extend_from_slice(chunk.invalid());
    }
    let words = squashed.split(|b| *b == b' ').filter(|w| !w.is_empty());
    visible_bytes(&words.collect::<Vec<_>>().join(&b' ')).into_owned()
}

const FILE: &str =
    "Call client +work\nAdd CLI ls id:k3f9\nWrite docs\nid:n0n3\n";

/// Text and what squashing leaves.
const SQUASH: &[(&str, &str)] = &[
    ("", ""),
    ("   ", ""),
    ("a", "a"),
    (" a  b\t\tc\n", "a b c"),
    ("a\u{a0}b\u{3000}c", "a b c"),
    ("a\u{b}b\u{c}c\rd", "a b c d"),
    ("\u{1680}a\u{2000}b\u{200a}c\u{202f}d\u{205f}", "a b c d"),
    (
        "a\u{2409}b\u{240a}c\u{240b}d\u{240c}e\u{240d}f",
        "a b c d e f",
    ),
];

#[test]
fn squash_collapses_whitespace_and_trims() {
    for (text, want) in SQUASH {
        assert_eq!(seen_text(text.as_bytes()), want.as_bytes(), "{text:?}");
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

/// ASCII that is seen as it is takes a way of its own: it gives what
/// squashing and drawing give, for every character wherever it stands, and
/// is taken by every ASCII text those leave as it is. A character in a long
/// word, and behind a space there, has no gap at an end beside it.
#[test]
fn seen_text_is_the_text_squashed_and_drawn() {
    let word = &"w".repeat(70);
    let around = [
        ("a ", " b"),
        ("", ""),
        ("ab", ""),
        ("", "ab"),
        ("wörd", " かな"),
        (word, word),
        (&format!("{word} "), word),
    ];
    for c in '\0'..='\u{ffff}' {
        // the last gap is U+3000: past it, one place stands for all
        let places = if c < '\u{3100}' { around.len() } else { 1 };
        for (before, after) in &around[..places] {
            let text = format!("{before}{c}{after}");
            let want = slow(text.as_bytes());
            assert_eq!(seen_text(text.as_bytes()), want, "{text:?}");
            let same = text.is_ascii() && want == text.as_bytes();
            assert_eq!(is_squashed(text.as_bytes()), same, "{text:?}");
        }
    }
}

/// Text that is not is drawn a block at a time and written by parts: what is
/// put together at each place around the end of a word, of a block and, for
/// bytes drawn one, two and three times as long, of a part.
#[test]
fn seen_text_is_the_same_wherever_a_part_ends() {
    let long_gap = "\u{a0}".repeat(300);
    let long_word = "\u{10ffff} \t".to_owned() + &"b".repeat(70);
    let pieces = [
        &b"\xff"[..],
        b"\xc2",
        b"\xe2\x80",
        b"\xed\xa0\x80",
        b"\xf0\x9f\x98",
        b"\x01~\x7f",
        "\u{85}é€😀\u{2028}かな".as_bytes(),
        long_gap.as_bytes(),
        long_word.as_bytes(),
    ];
    let fills = [&b"a"[..], b"\x01", "é".as_bytes(), b"\xe9a"];
    for (fill, piece) in fills.iter().flat_map(|f| pieces.map(|p| (f, p))) {
        for n in (0..=72)
            .chain(126..=130)
            .chain(189..=194)
            .chain(253..=258)
            .chain(505..=514)
        {
            for end in [&b""[..], "\u{a0}é".as_bytes()] {
                let text = [&fill.repeat(n), piece, end].concat();
                assert_eq!(seen_text(&text), slow(&text), "{text:?}");
            }
        }
    }
    // a write that fails is told, though the next would not
    let mut writes = 0;
    let got = write_seen("é".repeat(1000).as_bytes(), |_| {
        writes += 1;
        if writes > 1 {
            Ok(())
        } else {
            Err(ErrorKind::BrokenPipe.into())
        }
    });
    assert!(got.is_err());
}

#[test]
fn bytes_that_are_not_utf8_stay_in_their_word() {
    let drawn = |bytes: &[u8]| String::from_utf8(seen_text(bytes)).unwrap();
    let two = "a\u{fffd} b\u{fffd}\u{fffd}";
    assert_eq!(drawn(b"  a\xff \t b\xfe\xfd  "), two);
    assert_eq!(drawn(b"\xff"), "\u{fffd}");
    assert_eq!(drawn(b" \n "), "");
    // each first byte, with each edge of those behind it
    let edges = b"a\x7f\x80\x8f\x90\x9f\xa0\xbf\xc0";
    let two: Vec<_> =
        edges.iter().flat_map(|a| edges.map(|b| [*a, b])).collect();
    let first = (0x80..=0xff).flat_map(|a| edges.map(|b| [a, b]));
    for bytes in first.flat_map(|a| two.iter().map(move |b| [a, *b])) {
        let bytes = bytes.as_flattened();
        assert_eq!(seen_text(bytes), slow(bytes), "{bytes:x?}");
    }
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

/// Lines whose text a command line cannot carry as it is, or has none, and
/// the guard printed for each.
const PRINTED: &[(&[u8], &str)] = &[
    (b"id:k", ""),
    (b"+proj id:k", ""),
    (b"due:2026-10-01 id:k", ""),
    (b"caf\xe9 A id:k", "caf\u{fffd} A"),
    (
        b"Call \x1b[31mred\x1b[0m now id:k",
        "Call \u{241b}[31mred\u{241b}[0m now",
    ),
    (b"a\0b id:k", "a\u{2400}b"),
    (b"say 'so' id:k", "say 'so'"),
    (b"a\\'b\\ id:k", "a\\'b\\"),
    (b"a\tb id:k", "a b"),
    ("a\u{2028}b id:k".as_bytes(), "a\u{fffd}b"),
    (
        "a\u{85}b\u{202e}c\u{7f} id:k".as_bytes(),
        "a\u{fffd}b\u{fffd}c\u{2421}",
    ),
    (b"a\xe2\x80b\x0bc id:k", "a\u{fffd}\u{fffd}b c"),
    (
        "\u{b}a\rb\u{a0}c\u{2009}d\u{3000} id:k".as_bytes(),
        "a b c d",
    ),
    (
        "a\u{240a}b\u{1680}\u{c}\u{202f}\x01 id:k".as_bytes(),
        "a b \u{2401}",
    ),
];

#[test]
fn the_guard_printed_for_a_task_holds_on_it() {
    for (raw, want) in PRINTED {
        let file = [*raw, b"\nB\n"].concat();
        let dir = folder(&file, None);
        let snap = dir.env().load().unwrap();
        let task = snap.at(Source::Todo, Nr::new(1).unwrap()).unwrap();
        let name = snap.name(task, "1".into());
        let hint = Hint::RenewId(name, expect_arg(&snap, task));
        let hint = Msg::from(hint).text();
        assert!(!hint.chars().any(char::is_control), "{hint:?}");
        let quoted = hint.strip_prefix("use lsty id 1 --expect '").unwrap();
        let printed = quoted.strip_suffix("' to give it a new id").unwrap();
        let printed = printed.replace("'\\''", "'").replace("'\\\\'", "\\");
        assert_eq!(printed, *want, "{raw:?}");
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

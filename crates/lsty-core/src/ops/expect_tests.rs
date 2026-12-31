use std::{fs, io::ErrorKind};

use super::{
    Actor, PriPair, Target,
    expect::{Expect, drawn, is_part},
    parse_one, pri,
    test_util::{folder, parts},
};
use crate::{
    errs::{Code, Field, Hint, Msg, Nr, Source, lossy},
    list::expect_arg,
    todotxt::Priority,
    visible::{is_gap, is_raw, is_squashed, visible_bytes, write_seen},
};

fn seen_text(text: &[u8]) -> Vec<u8> {
    drawn::<false>(text).0
}

/// `bytes` as a person sees them and as the JSON gives them, a character at
/// a time.
fn slow(bytes: &[u8]) -> [Vec<u8>; 2] {
    let mut squashed = Vec::new();
    for chunk in bytes.utf8_chunks() {
        let chars = chunk.valid().chars();
        let one_gap = chars.map(|c| if is_gap(c) { ' ' } else { c });
        squashed.extend(one_gap.collect::<String>().bytes());
        squashed.extend_from_slice(chunk.invalid());
    }
    let words = squashed.split(|b| *b == b' ').filter(|w| !w.is_empty());
    let own = words.collect::<Vec<_>>().join(&b' ');
    [visible_bytes(&own).into_owned(), lossy(&own).into_bytes()]
}

/// Holds both forms of `text`, and what says how they differ, to [`slow`].
fn is_drawn_right(text: &[u8]) {
    let ((own, more), [seen, slow_own]) = (drawn::<true>(text), slow(text));
    let long = own.len() + more.unwrap_or_default();
    assert_eq!(long, seen.len(), "{text:?}");
    assert_eq!((seen_text(text), own), (seen, slow_own), "{text:?}");
    if let Ok(text) = str::from_utf8(text) {
        let any = text.chars().any(|c| is_raw(c) && !is_gap(c));
        assert_eq!(more.is_some(), any, "{text:?}");
    }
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

/// Task, guard, whether it holds as the whole text, and as a fragment.
type Drawn = (&'static [u8], &'static str, [bool; 2]);

/// Characters the list draws as a picture: a guard is the text as drawn, or
/// has the task's own characters, no other of the same picture and none
/// beside a picture of one.
const DRAWN: &[Drawn] = &[
    (b"a\xe2\x80\xaeb", "a\u{202d}b", [false, false]),
    (b"a\xe2\x80\xaeb", "a\u{202e}b", [true, true]),
    (b"a\xe2\x80\xaeb", "a\u{fffd}b", [true, true]),
    (b"a\xe2\x80\xaeb", "\u{202e}", [false, true]),
    // U+2028, U+2029 and U+0085, on a task that shows U+FFFD for another
    (b"a\xe2\x80\xaeb", "\u{2028}", [false, false]),
    (b"a\xe2\x80\xaeb", "\u{2029}", [false, false]),
    (b"a\xe2\x80\xaeb", "\u{85}", [false, false]),
    (b"a\xffb", "a\u{fffd}b", [true, true]),
    (b"a\xffb", "a\u{202e}b", [false, false]),
    // a bad byte is not the character of the same number
    (b"a\x85b", "a\u{85}b", [false, false]),
    (b"a\x85b", "\u{85}b", [false, false]),
    (b"a\xc2\x85b", "\u{85}b", [false, true]),
    (b"a\x1bb", "a\u{1b}b", [true, true]),
    (b"a\x1bb", "a\u{241b}b", [true, true]),
    // a fragment of the text, which the raw line has a project in
    (b"a\x1b +p b", "\u{1b} b", [false, true]),
    // the raw line starts with the bytes of the text, but goes on with one
    // character where the text ends in a bad byte
    (b"\x1b b\xc3\xa9:1 b\xc3", "\u{1b} b\u{fffd}", [true, true]),
    // gaps around it, which are squashed
    (b"a \xe2\x80\xaeb", "  a \t \u{202e}b ", [true, true]),
    // a gap drawn as a picture, in the task and in the guard
    (
        b"a\xe2\x90\x89\xe2\x80\xaeb",
        "a\u{b}\u{202e}b",
        [true, true],
    ),
    (b"a \xe2\x80\xaeb", "a\u{240a}\u{202e}b", [true, true]),
    // a gap that is a control character, beside a picture
    (b"a \x1bb", "a\t\u{241b}b", [true, true]),
    // a word before it, which the guard leaves out
    (b"k ab \xe2\x80\xaeb", "ab \u{202e}b", [false, true]),
    // the task's own character is the picture
    (b"a\xe2\x90\x9bb", "a\u{1b}b", [false, false]),
    // a character and the picture of another: the list shows no such text
    (
        b"\xe2\x80\xae\xe2\x80\xad\xe2\x80\xae",
        "\u{202e}\u{fffd}\u{202e}",
        [false, false],
    ),
    (b"\x1b\xe2\x80\xae", "\u{241b}\u{202d}", [false, false]),
    (b"\0\xe2\x80\xae", "\u{2400}\u{202e}", [false, false]),
    (
        b"\x1b\xc2\x85\xff\xe2\x80\xaeb",
        "\u{fffd}\u{fffd}\u{202e}",
        [false, false],
    ),
    // but the task has that picture, or the JSON gives it for a bad byte
    (
        b"a  \xe2\x80\xae\xef\xbf\xbdb",
        "a \u{202e}\u{fffd}b",
        [true, true],
    ),
    (b"a\xff\xe2\x80\xaeb", "a\u{fffd}\u{202e}b", [true, true]),
    // a run and a gap, another character at the first place drawn like it
    (
        "\u{202e}\u{202e}\u{2066} a \u{202e}\u{202e}\u{202d} a".as_bytes(),
        "\u{202e}\u{202e}\u{202d} a",
        [false, true],
    ),
    // each meets its own
    (b"\xe2\x80\xaeaa\xe2\x80\xaeb", "aa\u{202e}b", [false, true]),
    (
        b"\xe2\x80\xaea\xe2\x80\xad",
        "\u{202e}a\u{202e}",
        [false, false],
    ),
    (
        b"\x1b\xef\xbf\xbd\xe2\x80\xae",
        "\u{1b}\u{202e}",
        [false, false],
    ),
    // another letter beside one
    (b"a\xe2\x80\xaeb", "c\u{202e}b", [false, false]),
    // drawn in one place, its character in another
    (
        b"a\xe2\x80\xaeb c\xef\xbf\xbdb",
        "c\u{202e}b",
        [false, false],
    ),
    (
        b"a\xe2\x80\xae\xe2\x90\x9b c\xe2\x80\xad\xe2\x90\x9b",
        "c\u{202e}\u{241b}",
        [false, false],
    ),
    // a gap that is another one than the guard has
    (b"a\xc2\xa0\x1bb", "a \u{1b}b", [true, true]),
    // a gap the guard has not, and another second one beside a picture
    (b"a\x1b b", "a\u{1b}b", [false, false]),
    (
        b"a\xe2\x80\xaeb\xe2\x80\xae\x1b",
        "a\u{202e}b\u{202d}\u{241b}",
        [false, false],
    ),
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
    let rows = HOLDS.iter().chain(blank.as_flattened());
    let rows = rows.map(|(text, exact, nr, holds)| {
        (FILE.as_bytes(), *text, *exact, *nr, *holds)
    });
    let drawn = DRAWN.iter().flat_map(|&(task, text, [whole, part])| {
        [(task, text, true, 1, whole), (task, text, false, 1, part)]
    });
    for (file, text, exact, nr, holds) in rows.chain(drawn) {
        let dir = folder(file, None);
        let got = pri(&dir.env(), &[set_a(guarded(nr, text, exact))]);
        let row = format!(
            "\"{}\" exact={exact} on {nr} of \"{}\"",
            text.escape_debug(),
            file.escape_ascii()
        );
        assert_eq!(got.is_ok(), holds, "{row}");
        if !holds {
            assert_eq!(got.unwrap_err().code(), Code::ExpectMismatch, "{row}");
            assert_eq!(
                fs::read(&dir.found.todo).unwrap(),
                file,
                "nothing changed: {row}"
            );
        }
    }
}

/// Every text of up to `most` of `letters`, the shortest first.
fn words(letters: &[u8], most: usize) -> Vec<Vec<u8>> {
    let mut all = vec![vec![]];
    let mut from = 0;
    for _ in 0..most {
        let longer = all[from..].iter().flat_map(|text: &Vec<u8>| {
            letters.iter().map(|l| [&text[..], &[*l]].concat())
        });
        let longer: Vec<_> = longer.collect();
        from = all.len();
        all.extend(longer);
    }
    all
}

/// Each of `wants` is a part of `text` where a plain compare at each place
/// finds it.
fn found(text: &[u8], wants: &[Vec<u8>]) {
    for want in wants {
        let held = (0..=text.len()).any(|at| text[at..].starts_with(want));
        assert_eq!(is_part(text, want), held, "{want:?} in {text:?}");
    }
}

/// A guard is found where a plain compare at each place finds it: in every
/// text of five out of three letters and every one of eight out of two, alone
/// and amid others, across the end of what is looked at at once; and where
/// the guard repeats a unit of up to five letters, or of as many runs
/// of four, past the bytes that are looked at first, and the text has the
/// unit again and again before it, whole or cut; and where
/// it has the unit twice and NULs behind it, up to its end, or is longer than
/// the text.
#[test]
fn a_part_is_found_wherever_it_is() {
    for (letters, most) in [(&b"abc"[..], 5), (b"ab", 8)] {
        let all = words(letters, most);
        let whole = all.iter().filter(|text| text.len() == most);
        let other = [b'-'; 30];
        let amid = |text: &[u8]| [&other[..13], text, &other].concat();
        whole.for_each(|text| {
            found(text, &all);
            found(&amid(text), &all[..120]);
        });
    }
    let (units, cuts, ends) =
        (words(b"\0b", 5), words(b"\0b", 3), words(b"\0b", 2));
    let run = |letter: &u8| [0, 0, 0, *letter];
    let runs = units.iter().map(|unit| unit.iter().flat_map(run).collect());
    for unit in units.iter().cloned().chain(runs).filter(|u| !u.is_empty()) {
        let twice = [&unit[..], &unit, &[0; 9]].concat();
        let cut = &twice[..twice.len() - 1];
        found(&[cut, b"a", &twice].concat(), std::slice::from_ref(&twice));
        found(cut, std::slice::from_ref(&twice));
        let again = unit.repeat(64_usize.div_ceil(unit.len()));
        let wants = ends.iter().map(|end| [&again[..], end].concat());
        let wants: Vec<_> = wants.collect();
        for (cut, end) in
            cuts.iter().flat_map(|c| ends.iter().map(move |e| (c, e)))
        {
            let text = [&unit, &again, cut, &again, end].map(|part| &part[..]);
            found(&text.concat(), &wants);
        }
    }
}

/// A guard is found behind one that is as it up to a byte: where it is about
/// as long as what is looked at at once, at each place of a block; and where
/// it repeats a unit of a run again and again and then one of another length,
/// behind two such and that unit out of step.
#[test]
fn a_part_is_found_behind_one_almost_like_it() {
    for long in (1..=9).chain(54..=66) {
        let want: Vec<u8> = (b'0'..).cycle().take(long).collect();
        for (at, odd) in
            (0..17).flat_map(|at| [0, long / 2, long - 1].map(|odd| (at, odd)))
        {
            let mut near = want.clone();
            near[odd] = b'-';
            let text = [&[b'0'; 17][..at], &near, &want].concat();
            found(&text, &[want.clone(), near]);
            found(&text[..text.len() - 1], std::slice::from_ref(&want));
        }
    }
    let run = |long| [&vec![b'a'; long][..], b"b"].concat();
    let runs = [13, 20, 27].into_iter();
    let units = runs.flat_map(|l| (0..5).map(move |t| (l, t)));
    let units = units.flat_map(|(long, times)| {
        [long / 2, long - 1, long, long + 1].map(|other| {
            (long, [run(long).repeat(times), run(other)].concat())
        })
    });
    units.for_each(|(long, unit)| found_behind_two(long, &unit));
}

/// The guards are `unit` once or twice and more, up to a byte of its own.
fn found_behind_two(long: usize, unit: &[u8]) {
    let (one, all) = (unit.len(), unit.repeat(4));
    let upto = |cut: usize| [&all[..cut], b"c"].concat();
    for cut in [one, one + long, 2 * one - 1, 2 * one, 2 * one + long] {
        let near = [long + 57, 2 * one - 1].map(|n| upto(n.min(cut - 1)));
        let text = [&near.concat(), &all[one / 2..], &upto(cut)].concat();
        found(&text, &[upto(cut)]);
        found(&text[..text.len() - 1], &[upto(cut)]);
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
            is_drawn_right(text.as_bytes());
            let seen = seen_text(text.as_bytes());
            let same = text.is_ascii() && seen == text.as_bytes();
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
                is_drawn_right(&text);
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
        is_drawn_right(bytes);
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
    // the JSON gives the cut character as drawn and U+202E as it is
    (
        b"a\xe2\x80b\xe2\x80\xaec id:k",
        "a\u{fffd}\u{fffd}b\u{fffd}c",
    ),
];

#[test]
fn the_guard_printed_for_a_task_holds_on_it() {
    // each character the list draws as a picture, and a byte it does
    let pictured = ('\0'..='\u{ffff}').filter(|c| is_raw(*c) && !is_gap(*c));
    let pictured = pictured.map(|c| format!("a{c}b +p c id:k").into_bytes());
    let pictured = pictured.chain([b"a\x85b +p c id:k".to_vec()]).map(|raw| {
        let want = String::from_utf8(seen_text(&raw)).unwrap();
        (raw, want.replace(" +p c id:k", " c"))
    });
    let printed = PRINTED.iter().map(|(r, w)| (r.to_vec(), (*w).to_owned()));
    for (raw, want) in &printed.chain(pictured).collect::<Vec<_>>() {
        let file = [&raw[..], b"\nB\n"].concat();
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
        // What an agent and a person read back, the text as the JSON and
        // the list show it, and a fragment: the line as a person saw it,
        // and as the JSON gives it.
        let text = snap.line(task).text();
        let guards = [
            (lossy(&text), true),
            (lossy(&visible_bytes(&text)), true),
            (printed.clone(), true),
            (printed, false),
            (lossy(&seen_text(raw)), false),
            (lossy(&visible_bytes(raw)), false),
            (lossy(raw), false),
        ];
        for (guard, exact) in guards {
            let dir = folder(&file, None);
            let mut line = Target::todo(1);
            line.set_expect(guard.clone(), exact);
            let got = pri(&dir.env(), &[set_a(line)]);
            assert!(got.is_ok(), "{guard:?} {exact} on {raw:?}");
        }
    }
    // A refusal keeps the true bytes of the task.
    let dir = folder(b"caf\xe9 A\nB\n", None);
    let stale = guarded(1, "B", true);
    let err = pri(&dir.env(), &[set_a(stale)]).unwrap_err();
    assert_eq!(err.code(), Code::ExpectMismatch);
    assert_eq!(err.message(), "task 1 is \"caf\\xe9 A\", expected \"B\"");
}

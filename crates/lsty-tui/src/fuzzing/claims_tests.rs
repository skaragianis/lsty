//! The checks of the `hints` property: what a note of a claim says of the
//! lines it names.

use std::panic::catch_unwind;

use super::*;
use crate::fuzzing::{
    held_as, line_named,
    name::Name,
    said::{Move, clauses, moves},
};

const CLAIM: &str = "G started:2026-09-29T0700Z owner:agent2";

/// The note of a claim on line 0, as the check reads it against what
/// the write left of the line.
fn says(note: &str, yours: bool, before: &str, after: &str) -> bool {
    let rows = HashMap::from([(1, (0, 0))]);
    let press = Press {
        said: None,
        was: &rows,
        seen: &[],
        way: None,
        cut: false,
        name: "",
    };
    let mut claim = Claim::of(&press, &rows, "", note).unwrap();
    claim.yours = yours;
    claim.true_of(&Held::of(before.as_bytes()), &Held::of(after.as_bytes()))
}

const IS: &str = "1 is claimed by agent2";
const WAS: &str = "1 was claimed by agent2";
const OVER: &str = "1 taken over from agent2";

/// A note, whether `now yours` follows it, the line before, the line
/// after, and whether the note is true of them.
type Row = (&'static str, bool, &'static str, &'static str, bool);

/// A note of a claim is true of the lines the write left: kept only
/// when `started:` and the first `owner:` are, ended only when the line
/// before held the claim and the line after does not.
const ROWS: [Row; 26] = [
    // is: still the claim
    (
        IS,
        false,
        CLAIM,
        "H started:2026-09-29T0700Z owner:agent2",
        true,
    ),
    (IS, false, CLAIM, "H owner:agent2", false),
    (
        IS,
        false,
        CLAIM,
        "owner:agent3 H started:2026-09-29T0700Z owner:agent2",
        false,
    ),
    (IS, false, CLAIM, "H started:2026-09-29T0700Z", false),
    (IS, false, CLAIM, "H", false),
    (IS, false, CLAIM, "", false),
    // was: the claim went
    (
        WAS,
        false,
        CLAIM,
        "H started:2026-09-29T0700Z owner:agent3",
        true,
    ),
    (WAS, false, CLAIM, "H owner:agent2", true),
    (WAS, false, CLAIM, CLAIM, false),
    (WAS, false, "H", "H", false),
    (WAS, false, CLAIM, "", true),
    (
        WAS,
        false,
        CLAIM,
        "x 2026-09-29 H started:2026-09-29T0700Z",
        true,
    ),
    (
        WAS,
        true,
        CLAIM,
        "x 2026-09-29 H started:2026-09-29T0700Z",
        false,
    ),
    (
        WAS,
        false,
        CLAIM,
        "H started:2026-09-29T0700Z owner:agent2",
        false,
    ),
    // now yours: the owner went, the start stayed
    (WAS, true, CLAIM, "H started:2026-09-29T0700Z", true),
    (WAS, false, CLAIM, "H started:2026-09-29T0700Z", false),
    (WAS, true, CLAIM, "H started:2026-09-29T0700Z owner:", true),
    (WAS, true, CLAIM, "", false),
    (WAS, true, CLAIM, "H", false),
    (
        WAS,
        true,
        CLAIM,
        "H started:2026-09-29T0700Z owner:agent3",
        false,
    ),
    // taken over: the line after has another owner first
    (
        OVER,
        false,
        CLAIM,
        "H started:2026-09-29T0700Z owner:agent3",
        true,
    ),
    (OVER, false, CLAIM, CLAIM, false),
    (OVER, false, CLAIM, "H started:2026-09-29T0700Z", false),
    (OVER, false, CLAIM, "H owner:agent3", false),
    (OVER, false, CLAIM, "", false),
    (
        OVER,
        false,
        "H",
        "H started:2026-09-29T0700Z owner:agent3",
        false,
    ),
];

#[test]
fn a_note_of_a_claim_is_true_of_the_lines_it_names() {
    for (note, yours, before, after, want) in ROWS {
        assert_eq!(
            says(note, yours, before, after),
            want,
            "{note} {yours}: {before} -> {after}"
        );
    }
    // a reopened task says whose claim it is back to, by the line after
    let open = "H started:2026-09-29T0700Z";
    let backs = [
        (open, Some(Back::YoursAgain)),
        (CLAIM, Some(Back::To("agent2"))),
        ("H owner:agent2", None),
        ("H", None),
        ("x 2026-09-29 H started:2026-09-29T0700Z", None),
        ("", None),
        (
            "H started:2026-09-29T0700Z owner:a:b",
            Some(Back::YoursAgain),
        ),
    ];
    for (after, want) in backs {
        let held = Held::of(after.as_bytes());
        assert_eq!(back_to(&held), want, "{after}");
    }
    // one the stop then cut is read by its line before, as reopened
    let done = "x 2026-09-01 H started:2026-09-29T0700Z";
    let before = [
        (done, Some(Back::YoursAgain)),
        (
            "x 2026-09-01 H started:2026-09-29T0700Z owner:agent2",
            Some(Back::To("agent2")),
        ),
        ("x 2026-09-01 H owner:agent2", None),
        ("x 2026-09-01 H", None),
    ];
    for (line, want) in before {
        let held = Held::of(line.as_bytes()).reopened();
        assert_eq!(back_to(&held), want, "{line}");
    }
    // the clauses of a reopen are read once; only a stop stops it
    let reopens = [
        (
            "4 reopened as 2",
            "yours again; 2 stopped: waits for 1",
            ("2", Some("4"), Some(Back::YoursAgain)),
        ),
        (
            "4 reopened",
            "back to a; 5 stopped: waits for 1",
            ("4", None, Some(Back::To("a"))),
        ),
        ("3 reopened as 2", "2 now waits for 1", ("2", None, None)),
    ];
    for (note, notes, want) in reopens {
        let r = Reopen::of(note, &mut clauses(notes).peekable()).unwrap();
        let got =
            (r.now.to_string(), r.stopped.map(|n| n.to_string()), r.back);
        let want = (want.0.to_owned(), want.1.map(str::to_owned), want.2);
        assert_eq!(got, want, "{note}");
    }
    assert!(Reopen::of("4 deleted", &mut clauses("").peekable()).is_none());
}

/// A task said reopened is open, one said back still done is as it was and
/// done; an undo puts either back.
#[test]
fn a_task_back_from_the_done_file_is_open_unless_said_still_done() {
    let (done, twice) = ("x 2026-09-01 H", "x 2026-09-01 x H");
    let still = "3 is back as 1, still done; use :replace 1";
    let undone = "undid: 3 is back as 1, still done; use :replace 1";
    let went = [
        ("3 reopened as 1", false, done, "H", true),
        ("3 reopened as 1", false, twice, twice, false),
        ("undid: 3 reopened as 1", true, "H", done, true),
        ("undid: 3 reopened as 1", true, twice, twice, false),
        ("3 is back as 1", false, twice, twice, false),
        (still, false, twice, twice, true),
        (still, false, "H", "H", false),
        (still, false, done, "H", false),
        (still, false, done, done, false),
        (still, false, "2026-09-01 x H", "2026-09-01 x H", false),
        (still, false, twice, "x 2026-09-01 x J", false),
        (still, false, twice, done, false),
        (undone, true, twice, twice, true),
        (undone, true, "H", "H", false),
    ];
    for (note, undo, was, now, want) in went {
        assert!(moves(note).remove(0).shifted().is_none(), "{note}");
        let Move { from, to, how } = moves(note).remove(0);
        assert_eq!((from, to), (Name::Row(3), Name::Row(1)), "{note}");
        let held =
            held_as(how, undo, Some(was.as_bytes()), Some(now.as_bytes()));
        assert_eq!(held, want, "{note}: {was} -> {now}");
    }
}

/// A dependent stopped is its line without the claim tags, and its clause
/// names the owner of the line when it was started, none when it was not.
#[test]
fn a_stopped_clause_names_the_claim_the_line_held() {
    let started = "G started:2026-09-29T0700Z";
    let table = [
        (CLAIM, Some("agent2"), true),
        (CLAIM, None, false),
        (CLAIM, Some("agent3"), false),
        (started, None, true),
        (started, Some("agent2"), false),
        ("G", Some("agent2"), false),
        ("G", None, true),
    ];
    for (was, holder, want) in table {
        let cut = claim_cut(holder, b"G", was.as_bytes());
        assert_eq!(cut, want, "{holder:?}: {was}");
    }
    let said = Waits::of("2 stopped: waits for 1, 3 (was claimed by agent2)");
    let said = said.unwrap();
    assert_eq!(said.holder.as_deref(), Some("agent2"));
    assert_eq!(
        (said.task, said.names),
        (Name::Row(2), vec![Name::Row(1), Name::Row(3)])
    );
    let said = Waits::of("2 no longer waits for id:a").unwrap();
    assert!(said.link == Link::No && said.names == [Name::Id("a".into())]);
    assert!(
        Waits::of("2 stopped: waits for 1")
            .unwrap()
            .holder
            .is_none()
    );
    // A stopped task named by its `id:` is the line that holds it, the todo
    // file's first; an id two lines of a file hold names no task.
    let files = [
        b"A id:a\nB dep:a\nC id:c\nF id:f".to_vec(),
        b"x D id:a\nx E id:e\nx F id:f\nx G id:f".to_vec(),
    ];
    let rows = HashMap::from([(1, (0, 0))]);
    let lines = ["id:a", "id:c", "id:e", "1"]
        .map(|n| line_named(&Name::parse(n), &rows, &files, ""));
    assert_eq!(lines, [(0, 0), (0, 2), (1, 1), (0, 0)]);
    let twins =
        catch_unwind(|| line_named(&Name::parse("id:f"), &rows, &files, ""));
    assert!(twins.is_err());
}

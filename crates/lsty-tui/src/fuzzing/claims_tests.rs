//! The checks of the `hints` property: what a note of a claim says of the
//! lines it names.

use super::*;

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
    // the clauses of a reopen are read once
    let mut notes =
        "yours again; 2 stopped: waits for 1".split("; ").peekable();
    let r = Reopen::of("4 reopened as 2", &mut notes).unwrap();
    assert_eq!(
        (r.now, r.stopped, r.back),
        ("2", Some("4"), Some(Back::YoursAgain))
    );
    let mut notes = "back to a; 5 stopped: waits for 1".split("; ").peekable();
    let r = Reopen::of("4 reopened", &mut notes).unwrap();
    assert_eq!((r.now, r.stopped, r.back), ("4", None, Some(Back::To("a"))));
    assert!(Reopen::of("4 deleted", &mut "".split("; ").peekable()).is_none());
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
    let said = Stopped::of("2 stopped: waits for 1 (was claimed by agent2)");
    assert_eq!(said.unwrap().holder.as_deref(), Some("agent2"));
    assert!(
        Stopped::of("2 stopped: waits for 1")
            .unwrap()
            .holder
            .is_none()
    );
}

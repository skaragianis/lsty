//! The checks of the `hints` property: whether an undo or a redo names
//! every claim its own write changed.

use super::*;

const STARTED: &str = " started:2026-09-29T0700Z";

/// The todo file an undo read, the one it left (`|` between lines), the
/// done lines pairs of its step moved into the first line (`|` between
/// pairs, empty: none), the notes it says of agent2's claim (row, which,
/// `now yours`; none: a stop that says `(was claimed by agent2)`), and
/// whether they are the notes of each claim its write changed.
type Told = ([&'static str; 2], &'static str, &'static [Note2], bool);
type Note2 = (usize, Option<Phrase>, bool);

const N_IS: Option<Phrase> = Some(IS);
const N_WAS: Option<Phrase> = Some(WAS);

/// An undo says a note of each claim its write changed and no other
/// (`told::claims_told`): an undo of a count over claimed rows names each.
const TOLD: [Told; 25] = [
    (["x 2026-09-29 A@|x 2026-09-29 B@", "A|B"], "", &[], true),
    (
        ["x 2026-09-29 A@|x 2026-09-29 B@", "A@2|B@2"],
        "",
        &[(1, N_IS, false), (2, N_IS, false)],
        true,
    ),
    (
        ["x 2026-09-29 A@|x 2026-09-29 B@", "A@2|B@2"],
        "",
        &[(1, N_IS, false)],
        false,
    ),
    (
        ["x 2026-09-29 A@|x 2026-09-29 B@", "A@2|B@2"],
        "",
        &[(1, N_IS, false), (2, N_WAS, false)],
        false,
    ),
    // a claim the write left says none
    (["G@2", "G@2 +p"], "", &[], true),
    (["G@2", "G@2 +p"], "", &[(1, N_IS, false)], false),
    // now yours, said with it; a stop says whose claim it was instead
    (["G@2", "G@"], "", &[(1, N_WAS, true)], true),
    (["G@2", "G@"], "", &[(1, N_WAS, false)], false),
    (["G@2", "G"], "", &[(1, N_WAS, false)], true),
    (["G@2", "G@"], "", &[(1, None, false)], true),
    // an owner with no start holds no claim
    (["G owner:agent2", "G@2"], "", &[], false),
    // taken out whole
    (["G@2", ""], "", &[(1, N_WAS, false)], true),
    (["G@2", ""], "", &[], false),
    // brought in whole over a blank line, or moved from the done file
    (["", "G@2"], "", &[], true),
    (["", "G@2"], "", &[(1, N_IS, false)], false),
    (["", "G@2"], "x 2026-09-29 G@", &[(1, N_IS, false)], true),
    (["", "G@2"], "x 2026-09-29 G@", &[], false),
    (["", "G@2"], "x 2026-09-29 G@2", &[], true),
    // a line of the done file is never open, done or not
    (
        ["", "G@2"],
        "G started:2026-09-29T0700Z owner:agent3",
        &[(1, N_IS, false)],
        true,
    ),
    // two pairs that differ in the claim: either
    (["", "G@2"], "x 2026-09-29 G@|x 2026-09-28 G@2", &[], true),
    (
        ["", "G@2"],
        "x 2026-09-29 G@|x 2026-09-28 G@2",
        &[(1, N_IS, false)],
        true,
    ),
    (
        ["", "G@2"],
        "x 2026-09-29 G@|x 2026-09-28 G@2",
        &[(1, N_IS, false), (1, N_IS, false)],
        false,
    ),
    // whichever pair is first, and no other note, nor one twice
    (
        ["", "G@2"],
        "x 2026-09-28 G@2|x 2026-09-29 G@",
        &[(1, N_IS, false)],
        true,
    ),
    (
        ["", "G@2"],
        "x 2026-09-28 G@2|x 2026-09-29 G@",
        &[(1, N_WAS, false)],
        false,
    ),
    (
        ["", "G@2"],
        "x 2026-09-28 G@2|x 2026-09-29 G@|x 2026-09-27 G@",
        &[(1, N_IS, false), (1, N_IS, false)],
        false,
    ),
];

/// The lines of `lines`, `|` between them, `@` for `started:` and `@2` for
/// a claim of agent2.
fn told_lines(lines: &str) -> Vec<Vec<u8>> {
    let lines = lines.replace("@2", "@ owner:agent2").replace('@', STARTED);
    lines.split('|').map(|l| l.as_bytes().to_vec()).collect()
}

/// The file of [`told_lines`].
fn told_file(lines: &str) -> Vec<u8> {
    told_lines(lines)
        .iter()
        .flat_map(|l| [&l[..], b"\n"].concat())
        .collect()
}

#[test]
fn an_undo_says_each_claim_its_write_changed() {
    let rows = HashMap::new();
    for ([before, after], done, said, holds) in TOLD {
        let files = [
            [told_file(before), Vec::new()],
            [told_file(after), Vec::new()],
        ];
        let todo = told_lines(after).swap_remove(0);
        let pairs: Vec<Pair> = (told_lines(done).into_iter())
            .filter(|d| !d.is_empty())
            .map(|done| Pair::of(&todo, done))
            .collect();
        let mut press = press(&rows, &[]);
        press.aim = Some(Action::Undo);
        press.files = [&files[0], &files[1]];
        press.pairs = &pairs;
        let body = read(said.iter().map(|&(n, how, yours)| match how {
            Some(how) => claim(row(n), how, yours),
            None => of(n, O::Stopped(vec![], Some(b"agent2".to_vec()))),
        }));
        let told = catch_unwind(AssertUnwindSafe(|| {
            crate::fuzzing::told::claims_told(&press, &body);
        }));
        assert_eq!(
            told.is_ok(),
            holds,
            "{before:?} -> {after:?} {done:?}: {said:?}"
        );
    }
}

/// A text that would read as a stamp once its tags are off has today's date
/// put in front, and off again when they come back.
pub(super) fn dated_lines_hold() {
    let today = Date::parse("2026-09-30").unwrap();
    let (cut, freed, back) = (&Same::Cut, &Same::Unblocked, &Same::Relinked);
    for (said, was, now, want) in [
        (cut, "owner:a x F", "2026-09-30 x F", true),
        (cut, "owner:a x F", "2026-09-29 x F", false),
        (cut, "owner:a F", "2026-09-30 F", false),
        (freed, "dep:t x F", "2026-09-30 x F", true),
        (back, "2026-09-30 x F", "dep:t x F", true),
        (back, "2026-09-29 x F", "dep:t x F", false),
        // a line with a date of its own gets no other, and no other day's
        // date is put
        (
            freed,
            "2026-09-29 dep:t F",
            "2026-09-30 2026-09-29 F",
            false,
        ),
        (
            freed,
            "x 2026-09-01 dep:t F",
            "x 2026-09-30 2026-09-29 2026-09-01 F",
            false,
        ),
    ] {
        let held = all_hold(&[said], now.as_bytes(), was.as_bytes(), today);
        assert_eq!(held, want, "{was} -> {now}");
    }
}

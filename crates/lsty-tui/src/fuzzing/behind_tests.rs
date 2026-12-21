//! Where the check lets a sticky row go after an outside edit.

use super::{held, unfollowed};

/// The lines before an edit, the edit, the lines after it, and the lines a
/// row held on each line before may be on after: the line the diff puts
/// it on, any line with its very bytes, or the line that took its id.
type Row = (
    &'static [&'static str],
    u8,
    &'static [&'static str],
    [&'static [usize]; 3],
);

/// Text added to line 0 keeps its row there, and lets no other line hold
/// it; `id:b` moves from line 0 to line 2, past line 1 that keeps it; a
/// line that gives its id as a twin keeps its row; `id:x` moves between
/// twins of `G`, whose rows may each be on either; a twin of `A` comes
/// after it, and its row may be on either, though on one only.
const ROWS: [Row; 5] = [
    (&["A", "B", "C"], 0, &["A +r", "B", "C"], [&[0], &[1], &[2]]),
    (
        &["A id:b", "B id:b", "C"],
        6,
        &["A", "B id:b", "C id:b"],
        [&[0, 2], &[1], &[2]],
    ),
    (
        &["A id:b", "B", "C"],
        6,
        &["A id:b", "B id:b", "C"],
        [&[0], &[1], &[2]],
    ),
    (
        &["G", "G id:x", "C"],
        6,
        &["G id:x", "G", "C"],
        [&[0, 1], &[0, 1], &[2]],
    ),
    (
        &["A", "B", "C"],
        2,
        &["A", "A", "B", "C"],
        [&[0, 1], &[2], &[3]],
    ),
];

#[test]
fn a_sticky_row_goes_where_the_list_follows_its_line() {
    let lines =
        |l: &[&str]| l.iter().map(|&l| l.to_owned()).collect::<Vec<_>>();
    for (before, op, after, want) in ROWS {
        let mut got = held(&lines(before), &lines(after), op);
        for to in &mut got {
            to.sort_unstable();
            to.dedup();
        }
        assert_eq!(got, want, "{before:?} {op} {after:?}");
        // A row sticky before is on any one of its lines after, on no other
        // line, and not on two of them.
        for to in got {
            let one =
                |now: &[usize]| unfollowed(std::slice::from_ref(&to), now);
            assert_eq!(one(&to[..1]), None, "{before:?} {op} {after:?}");
            assert_eq!(one(&[after.len()]), Some(0));
            assert_eq!(one(&to), (to.len() > 1).then_some(1));
        }
    }
}

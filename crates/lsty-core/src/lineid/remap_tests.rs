//! Table tests for the line mapping.

use std::io;

use lsty_scripttest::holds;

use super::{
    follow,
    fuzzing::{Lcg, lines as bytes, remap_bytes, remap_property},
    kept, remap,
};
use crate::todotxt::File;

/// Lines are written separated by spaces; `_` is a blank line and `.`
/// no line at all.
fn lines(text: &str) -> Vec<&str> {
    text.split(' ')
        .filter(|f| *f != ".")
        .map(|f| if f == "_" { "" } else { f })
        .collect()
}

fn bytes_of(text: &str) -> Vec<&[u8]> {
    lines(text).into_iter().map(str::as_bytes).collect()
}

const N: Option<usize> = None;

struct Case {
    name: &'static str,
    old: &'static str,
    new: &'static str,
    want: &'static [Option<usize>],
}

const CASES: &[Case] = &[
    Case {
        name: "line added",
        old: "a b c",
        new: "a x b c",
        want: &[Some(0), Some(2), Some(3)],
    },
    Case {
        name: "line removed",
        old: "a b c",
        new: "a c",
        want: &[Some(0), N, Some(1)],
    },
    Case {
        name: "line moved",
        old: "a b c",
        new: "c a b",
        want: &[Some(1), Some(2), Some(0)],
    },
    Case {
        name: "line changed",
        old: "a b",
        new: "a B",
        want: &[Some(0), N],
    },
    Case {
        name: "two new partners",
        old: "a m b c",
        new: "a b c m m",
        want: &[Some(0), N, Some(1), Some(2)],
    },
    Case {
        name: "two old partners",
        old: "a b m m",
        new: "m a b",
        want: &[Some(1), Some(2), N, N],
    },
    Case {
        name: "blank compacted",
        old: "a _ b",
        new: "a b",
        want: &[Some(0), N, Some(1)],
    },
    Case {
        name: "blank and move",
        old: "a _ b",
        new: "_ b a",
        want: &[Some(2), Some(0), Some(1)],
    },
    Case {
        name: "blank moved",
        old: "a _",
        new: "_ a",
        want: &[Some(1), Some(0)],
    },
    Case {
        name: "identical",
        old: "a _ b b _ a",
        new: "a _ b b _ a",
        want: &[Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)],
    },
    Case {
        name: "empty new",
        old: "a b",
        new: ".",
        want: &[N, N],
    },
    Case {
        name: "empty old",
        old: ".",
        new: "a b",
        want: &[],
    },
];

#[test]
fn remap_table() {
    for c in CASES {
        let got = remap(&lines(c.old), &lines(c.new));
        assert_eq!(got, c.want, "{}", c.name);
    }
}

#[test]
fn follow_table() {
    let rows = [
        ("added", "a b c", "a x b c", 1, Some(2)),
        ("changed", "a b", "a B", 1, N),
        ("removed", "a b", "a", 1, N),
        ("out of range", "a b", "a b", 2, N),
    ];
    for (name, old, new, i, want) in rows {
        assert_eq!(follow(&lines(old), &lines(new), i), want, "{name}");
    }
}

// Where each line is kept, and whether the change only took lines out: it
// added no task line, left no twin of one that went and reordered nothing.
// The rows of the yank's outside edits hold the rest.
#[test]
fn kept_table() {
    const Y: Option<usize> = Some(0);
    const Z: Option<usize> = Some(1);
    const W: Option<usize> = Some(2);
    let rows: [(_, _, _, &[_]); 12] = [
        ("_ b c", "_", true, &[Y, N, N]),
        // its twin stands
        ("_ b b c", "_ b c", false, &[Y, N, N, W]),
        ("_ b b c", "_ b c z", false, &[Y, N, N, W]),
        ("_ b c", "_ c z", false, &[Y, N, Z]),
        // a blank line that came leaves no blank one to tell
        ("_ b c", "_ _ c", true, &[N, N, W]),
        // a blank line is no task, so its twin does not count
        ("_ _ b", "_ b", true, &[N, N, Z]),
        ("_ b c", "_ # c", false, &[Y, N, W]),
        // blank lines move, and no task line does
        ("a _", "_ a", true, &[Z, N]),
        ("_ a", "a _ _", true, &[N, Y]),
        ("_ H a", "a _", true, &[N, N, Y]),
        // reordered
        ("a b", "b a", false, &[N, N]),
        ("b c", "b c b", false, &[N, Z]),
    ];
    for (old, new, took, places) in rows {
        // the same where more than a few lines went with it
        for more in ["", " 1 2 3 4 5 6 7 8 9"] {
            let old = format!("{old}{more}");
            let got = kept(&lines(&old), &lines(new));
            assert_eq!(got.took_only, took, "{old} to {new}");
            let (of_row, rest) = got.lines.split_at(places.len());
            assert_eq!(of_row, places, "{old} to {new}");
            assert!(rest.iter().all(Option::is_none), "{old} to {new}");
            remap_property(&bytes_of(&old), &bytes_of(new), 0);
        }
    }
}

#[test]
fn follow_agrees_with_remap() {
    for c in CASES {
        let (old, new) = (lines(c.old), lines(c.new));
        for (i, want) in remap(&old, &new).into_iter().enumerate() {
            assert_eq!(follow(&old, &new, i), want, "{} line {i}", c.name);
        }
    }
}

#[test]
fn large_file_with_a_line_added_on_top() {
    let old: Vec<String> = (0..10_000).map(|i| format!("line {i}")).collect();
    let mut new = vec![String::from("top")];
    new.extend(old.iter().cloned());
    for (i, j) in remap(&old, &new).into_iter().enumerate() {
        assert_eq!(j, Some(i + 1));
    }
}

#[test]
fn shuffled_file_maps_to_equal_lines() {
    let old: Vec<String> = (0..3000).map(|i| format!("line {i}")).collect();
    let mut new = old.clone();
    let mut rng = Lcg(7);
    for i in (1..new.len()).rev() {
        new.swap(i, rng.below(i + 1));
    }
    let got = remap(&old, &new);
    for (i, j) in got.iter().enumerate() {
        if let Some(j) = j {
            assert_eq!(old[i], new[*j]);
        }
    }
}

#[test]
fn partners_are_unique_and_equal() {
    let mut rng = Lcg(11);
    for _ in 0..2000 {
        let (na, nb) = (rng.below(12), rng.below(12));
        let old = rng.codes(na, 3);
        let new = rng.codes(nb, 3);
        remap_property(&bytes(&old), &bytes(&new), rng.below(12));
    }
}

#[test]
fn remap_seeds_hold() -> io::Result<()> {
    holds("lineid_remap", 3, remap_bytes)
}

#[test]
fn line_endings_play_no_part() {
    let crlf = File::parse(b"a\r\nb\r\n");
    let lf = File::parse(b"a\nb\n");
    let want = vec![Some(0), Some(1)];
    assert_eq!(remap(&crlf.lines, &lf.lines), want);
    assert_eq!(remap(&lf.lines, &crlf.lines), want);
}

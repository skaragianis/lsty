//! The check of a twin refusal: what it lets through and what it fails.

use std::panic::{AssertUnwindSafe, catch_unwind};

use lsty_core::{config::Config, dates::Date};

use super::*;
use crate::fuzzing::Message;

/// Twins of `b` (lines 0, 2, 3), `e` (4 done, 5), `l` (6 later, 7), `k` (8
/// waits for the open `q`, 9), `m` (11, 12, both done, and three
/// copies in done.txt), `p` (13 later, 14 done), `s` (15 waits for `q` but is
/// started, 16), `w` (17 waits for `z`, open only in done.txt, 18), `y` (19
/// done and later, 20), `j` (21 later and waiting for `q`, 22) and `h` (25
/// waits for `g`, whose first line is done, 26), and `v` (27, and twice in
/// done.txt).
const TWINS: &[u8] = b"A id:b\nB\nC id:b\nD id:b\nx 2026-09-01 E id:e\n\
F id:e\nG id:l t:2099-01-01\nH id:l\nI id:k dep:q\nJ id:k\nQ id:q\n\
x 2026-09-01 M id:m\nx 2026-09-01 N id:m\nP id:p t:2099-01-01\n\
x 2026-09-01 R id:p\nS id:s dep:q started:2026-09-01T0700Z\nT id:s\n\
U id:w dep:z\nV id:w\nx 2026-09-01 Y id:y t:2099-01-01\nY2 id:y\n\
L id:j t:2099-01-01 dep:q\nL2 id:j\nx 2026-09-01 O id:g\nO2 id:g\n\
K id:h dep:g\nK2 id:h\nW id:v\n";
const DONE: &[u8] =
    b"x 2026-09-01 M id:m\nZ id:z\nx 2026-09-01 V id:v\nx 2026-09-01 V2 id:v\n\
x 2026-09-01 M2 id:m\nx 2026-09-01 M3 id:m\n";

type Lines = &'static [(usize, usize)];

/// The lines the press acted on, and the rows shown: lines 0, 2 and 3 of
/// `b`, or line 0 alone, or the three with no line pressed; then, for a
/// `:do` of an id no row shows, line 1, or the done copy of `m`.
const SHOWN: [(Lines, Lines); 5] = [
    (&[(0, 0)], &[(0, 0), (0, 2), (0, 3)]),
    (&[(0, 0)], &[(0, 0)]),
    (&[], &[(0, 0), (0, 2), (0, 3)]),
    (&[], &[(0, 1)]),
    (&[], &[(1, 0)]),
];

/// Every switch off.
const OFF: &[Hidden] = &[
    Hidden::Done,
    Hidden::Later,
    Hidden::Blocked,
    Hidden::Archive,
];

/// A list of `SHOWN`, the switches off, a message of the id after `id:`,
/// and whether the check passes it.
type Case = (usize, &'static [Hidden], &'static str, bool);

#[rustfmt::skip]
const CASES: [Case; 43] = [
    (0, OFF, "b is on 3 lines, also on 2, 3 — :id 2 gives one a new id", true),
    (0, OFF, "b is on 3 lines, also on 2, 3 — :id 1 gives one a new id", true),
    (1, OFF, "b is on 3 lines, also on line 3, line 4 — :id 1 gives one a new id", true),
    (2, OFF, "b is on 3 lines, also on 2, 3 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, line 4 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 3 lines, seen on 2, 3 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, 3 — :id 99 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 1, 3 — :id 3 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, 2 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 2 lines, also on 2 — :id 2 gives one a new id", true),
    (1, OFF, "b is on 3 lines — :id 1 gives one a new id", true),
    (1, OFF, "b is on 3 lines — :id 1 gives it a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, 3 — gc shows them", false),
    (3, OFF, "b is on 3 lines, none shown — gc shows them", true),
    (3, OFF, "b is on 2 lines, none shown — gc shows them", false),
    (1, OFF, "b is on 3 lines, none shown — gc shows them", false),
    (3, OFF, "b is on 3 lines, none shown — the Done switch in [5] Filters shows them", false),
    (3, OFF, "e is on 2 lines, none shown — the Done switch in [5] Filters shows them", true),
    (3, OFF, "e is on 2 lines, none shown — the Later switch in [5] Filters shows them", false),
    (3, OFF, "e is on 2 lines, none shown — gc shows them", false),
    (3, &[], "e is on 2 lines, none shown — gc shows them", true),
    (3, OFF, "l is on 2 lines, none shown — the Later switch in [5] Filters shows them", true),
    (3, OFF, "k is on 2 lines, none shown — the Blocked switch in [5] Filters shows them", true),
    (4, OFF, "m is on 2 lines, none shown — the Done switch in [5] Filters shows them", true),
    (4, OFF, "m is on 2 lines, none shown — gc shows them", false),
    (3, OFF, "p is on 2 lines, none shown — the Later switch in [5] Filters shows them", true),
    (3, OFF, "s is on 2 lines, none shown — gc shows them", true),
    (3, OFF, "s is on 2 lines, none shown — the Blocked switch in [5] Filters shows them", false),
    (3, OFF, "w is on 2 lines, none shown — gc shows them", true),
    (3, OFF, "y is on 2 lines, none shown — the Later switch in [5] Filters shows them", false),
    (3, &[Hidden::Later, Hidden::Blocked, Hidden::Archive], "y is on 2 lines, none shown — the Later switch in [5] Filters shows them", true),
    (3, &[], "y is on 2 lines, none shown — gc shows them", true),
    (3, OFF, "j is on 2 lines, none shown — the Later switch in [5] Filters shows them", true),
    (3, OFF, "j is on 2 lines, none shown — the Blocked switch in [5] Filters shows them", false),
    (3, OFF, "h is on 2 lines, none shown — gc shows them", true),
    (3, OFF, "h is on 2 lines, none shown — the Blocked switch in [5] Filters shows them", false),
    (3, OFF, "m is on 2 lines", true),
    (3, OFF, "m is on 3 lines", false),
    (3, OFF, "v is on 2 lines", true),
    (3, OFF, "q is on 1 lines", false),
    (3, OFF, "m is on 2 lines of todo.txt", true),
    (3, OFF, "v is on 2 lines of done.txt", true),
    (3, OFF, "v is on 2 lines of todo.txt", false),
];

#[test]
fn a_twin_refusal_must_name_the_other_twins_by_the_rows_shown() {
    let files = [TWINS.to_vec(), DONE.to_vec()];
    for (shown, off, said, want) in CASES {
        let (seen, shown) = SHOWN[shown];
        let rows: Rows = (1..).zip(shown.iter().copied()).collect();
        let config = Config {
            hidden_tasks: off.to_vec(),
            ..Config::default()
        };
        let run = || {
            let press = Press {
                said: Message::of(&format!("id:{said}")),
                was: &rows,
                listed: &files,
                closed: None,
                rows: seen,
                seen,
                aim: None,
                colon: false,
                selected: false,
                today: Date::parse("2026-09-30").unwrap(),
                name: said,
                files: [&files; 2],
            };
            held(&press, &rows, Shows::new(&config));
        };
        let ok = catch_unwind(AssertUnwindSafe(run)).is_ok();
        assert_eq!(ok, want, "{said}");
    }
}

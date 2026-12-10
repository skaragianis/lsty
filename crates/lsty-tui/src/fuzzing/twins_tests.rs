//! The check of a twin refusal: what it lets through and what it fails.

use std::panic::{AssertUnwindSafe, catch_unwind};

use lsty_core::{config::Config, dates::Date};

use super::*;
use crate::{fuzzing::Message, press::Command};

/// Twins of `b` (lines 0, 2, 3), `e` (4 done, 5), `l` (6 later, 7), `k` (8
/// waits for the open `q`, 9), `m` (11, 12, both done, and three
/// copies in done.txt), `p` (13 later, 14 done), `s` (15 waits for `q` but is
/// started, 16), `w` (17 waits for `z`, open only in done.txt, 18), `y` (19
/// done and later, 20), `j` (21 later and waiting for `q`, 22) and `h` (25
/// waits for `g`, whose first line is done, 26), `v` (27, and twice in
/// done.txt), `u` (only in done.txt, lines 6 and 7) and `r` (only in
/// done.txt, lines 8 to 10, oldest first).
const TWINS: &[u8] = b"A id:b\nB\nC id:b\nD id:b\nx 2026-09-01 E id:e\n\
F id:e\nG id:l t:2099-01-01\nH id:l\nI id:k dep:q\nJ id:k\nQ id:q\n\
x 2026-09-01 M id:m\nx 2026-09-01 N id:m\nP id:p t:2099-01-01\n\
x 2026-09-01 R id:p\nS id:s dep:q started:2026-09-01T0700Z\nT id:s\n\
U id:w dep:z\nV id:w\nx 2026-09-01 Y id:y t:2099-01-01\nY2 id:y\n\
L id:j t:2099-01-01 dep:q\nL2 id:j\nx 2026-09-01 O id:g\nO2 id:g\n\
K id:h dep:g\nK2 id:h\nW id:v\n";
const DONE: &[u8] =
    b"x 2026-09-01 M id:m\nZ id:z\nx 2026-09-01 V id:v\nx 2026-09-01 V2 id:v\n\
x 2026-09-01 M2 id:m\nx 2026-09-01 M3 id:m\nx 2026-09-01 U id:u\n\
x 2026-09-01 U2 id:u\nx 2026-01-01 R id:r\nx 2026-02-01 R2 id:r\n\
x 2026-03-01 R3 id:r\n";

type Lines = &'static [(usize, usize)];

/// The lines pressed, the rows shown and the command the key runs.
type Shown = (Lines, Lines, Option<Command>);

/// The lines the press acted on, and the rows shown: lines 0, 2 and 3 of
/// `b`, or line 0 alone, or the three with no line pressed; then, for a
/// `:do` of an id no row shows, line 1, or the done copy of `m`; then a
/// `:dep` on the first done copy of `m`, under its two todo lines; a `:dep`
/// from line 3 on line 0, twins both; a `:do id:u` that took line 7; a
/// restore of the two newest done copies of `r`, newest first; line 22
/// alone, its twin hidden; a `:do id:b` with line 2 its only row; `x` over
/// the twins of `e`, which passes over the done one; `x` on line 11, done
/// and copied in done.txt, which it passes over; with the command each key
/// runs, none for a `:` command.
const SHOWN: [Shown; 13] = [
    (&[(0, 0)], &[(0, 0), (0, 2), (0, 3)], None),
    (&[(0, 0)], &[(0, 0)], None),
    (&[], &[(0, 0), (0, 2), (0, 3)], None),
    (&[], &[(0, 1)], None),
    (&[], &[(1, 0)], None),
    (&[(1, 0)], &[(0, 11), (0, 12), (1, 0)], None),
    (&[(0, 3), (0, 0)], &[(0, 0), (0, 2), (0, 3)], None),
    (&[(1, 7)], &[(1, 6), (1, 7)], None),
    (&[(1, 10), (1, 9)], &[(1, 10), (1, 9), (1, 8)], None),
    (&[(0, 22)], &[(0, 22)], None),
    (&[], &[(0, 2)], None),
    (&[(0, 4), (0, 5)], &[(0, 4), (0, 5)], Some(Command::Do)),
    (&[(0, 11)], &[(0, 11), (0, 12), (1, 0)], Some(Command::Do)),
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
const CASES: [Case; 67] = [
    // line 0 acted on (`:dep 4 on 1`, or a move of it): only its new id
    // clears the refusal
    (0, OFF, "b is on 3 lines, also on 2, 3 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, 3 — :id 3 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, 3 — :id 1 gives one a new id", true),
    // the waiting line is a twin too: its new id leaves line 0 twinned
    (6, OFF, "b is on 3 lines, also on 2, 3 — :id 3 gives one a new id", false),
    (6, OFF, "b is on 3 lines, also on 2, 3 — :id 1 gives one a new id", true),
    // a lookup by id renames the first line it counts, whichever it took
    (7, OFF, "u is on 2 lines — :id 1 gives one a new id", true),
    (7, OFF, "u is on 2 lines — :id 2 gives one a new id", false),
    (1, OFF, "b is on 3 lines, also on line 3, line 4 — :id 1 gives one a new id", true),
    (2, OFF, "b is on 3 lines, also on 2, 3 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, line 4 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 3 lines, seen on 2, 3 — :id 2 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, 3 — :id 99 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 1, 3 — :id 3 gives one a new id", false),
    (0, OFF, "b is on 3 lines, also on 2, 2 — :id 2 gives one a new id", false),
    // line 3 holds the id too, and goes unnamed
    (0, OFF, "b is on 2 lines, also on 2 — :id 1 gives one a new id", false),
    // a move of several refuses for the first it moves, in the order of
    // the rows
    (8, OFF, "r is on 2 lines, also on 3 — :id 1 gives one a new id", true),
    (1, OFF, "b is on 3 lines — :id 1 gives one a new id", true),
    // the first it counts that a row shows
    (10, OFF, "b is on 3 lines — :id 1 gives one a new id", true),
    (10, OFF, "b is on 3 lines — :id 2 gives one a new id", false),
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
    // the other lines named, none a row, and what shows the first
    (1, OFF, "b is on 3 lines, also on line 3, line 4, none shown — gc shows them", true),
    (1, OFF, "b is on 3 lines, also on line 3, line 4, none shown — the Done switch in [5] Filters shows them", false),
    (1, OFF, "b is on 3 lines, also on line 3, none shown — gc shows them", false),
    (0, OFF, "b is on 3 lines, also on 2, 3, none shown — gc shows them", false),
    (9, OFF, "j is on 2 lines, also on line 22, none shown — the Later switch in [5] Filters shows them", true),
    (9, OFF, "j is on 2 lines, also on line 22, none shown — gc shows them", false),
    (3, OFF, "m is on 2 lines", true),
    (3, OFF, "m is on 3 lines", false),
    (3, OFF, "v is on 2 lines", true),
    (3, OFF, "q is on 1 lines", false),
    (3, OFF, "m is on 2 lines of todo.txt", true),
    (3, OFF, "v is on 2 lines of done.txt", true),
    (3, OFF, "v is on 2 lines of todo.txt", false),
    (5, OFF, "m is on 5 lines, also on 1, 2, done:5, done:6 — :id 3 gives one a new id", true),
    (5, OFF, "m is on 5 lines, also on 1, 2, done:5, done:6 — :id 1 gives one a new id", false),
    // a move of line done:1, whose copy is on 12: the first twin named
    (5, OFF, "m is on 3 lines, also on done:5, done:6 — :id done:5 gives one a new id", true),
    (5, OFF, "m is on 3 lines, also on done:5, done:6 — :id done:6 gives one a new id", false),
    // line done:8 has no copy: only its own new id
    (7, OFF, "u is on 2 lines, also on 1 — :id 1 gives one a new id", false),
    (7, OFF, "u is on 2 lines, also on 1 — :id 2 gives one a new id", true),
    // `x` moves the open twin only: the done one it passes over stays
    (11, OFF, "e is on 2 lines, also on 1 — :id 2 gives one a new id", true),
    (11, OFF, "e is on 2 lines, also on 2 — :id 1 gives one a new id", false),
    (11, OFF, "e is on 2 lines, also on 2 — :id 2 gives one a new id", false),
    // `x` passes over the copied line: it finishes no move, so the new id
    // of the first twin named clears nothing
    (12, OFF, "m is on 2 lines, also on 2 — :id 2 gives one a new id", false),
];

/// Whether the check passes `said`, a message of the id after `id:`, that a
/// press on the lines `seen` of `files` said, `shown` the lines of the rows,
/// `runs` the command of the key and the switches `off` off; for a `:dep`,
/// `seen` is the waiting line and the prerequisite.
fn passes(
    files: &Files,
    (seen, shown, runs): Shown,
    off: &[Hidden],
    said: &str,
    dep: bool,
) -> bool {
    let rows: Rows = (1..).zip(shown.iter().copied()).collect();
    let config = Config {
        hidden_tasks: off.to_vec(),
        ..Config::default()
    };
    let run = || {
        let press = Press {
            said: Message::of(&format!("id:{said}")),
            was: &rows,
            listed: files,
            closed: None,
            rows: seen,
            seen,
            aim: None,
            runs,
            colon: false,
            ranged: false,
            selected: false,
            today: Date::parse("2026-09-30").unwrap(),
            name: said,
            files: [files; 2],
            moved: &[],
        };
        held(&press, &rows, Shows::new(&config));
        if dep {
            let link = [0, 1].map(|i| seen.get(i).copied());
            dep_held(&press.said, link, (files, &rows), said);
        }
    };
    catch_unwind(AssertUnwindSafe(run)).is_ok()
}

#[test]
fn a_twin_refusal_must_name_the_other_twins_by_the_rows_shown() {
    let files = [TWINS.to_vec(), DONE.to_vec()];
    for (shown, off, said, want) in CASES {
        let ok = passes(&files, SHOWN[shown], off, said, false);
        assert_eq!(ok, want, "{said}");
    }
}

/// Twins of `d` (lines 0 to 2, line 0 copied in done.txt) and of `e`
/// (lines 4 to 6, line 5 copied in done.txt), all shown.
const LINKED: &[u8] = b"A id:d\nB id:d\nC id:d\nZ\nE id:e\nF id:e\nG id:e\n";
const COPIES: &[u8] = b"x 2026-09-01 A id:d\nx 2026-09-01 F id:e\n";

/// The waiting line and the prerequisite of a `:dep`, each on the row after
/// its line, a message of the id after `id:`, and whether the check passes
/// it.
type Link = (Lines, &'static str, bool);

#[rustfmt::skip]
const LINKS: [Link; 10] = [
    // `:dep 4 on 1`, the prerequisite copied: only its new id clears the
    // refusal, though a move of it would hint the first twin
    (&[(0, 3), (0, 0)], "d is on 3 lines, also on 2, 3 — :id 1 gives one a new id", true),
    (&[(0, 3), (0, 0)], "d is on 3 lines, also on 2, 3 — :id 2 gives one a new id", false),
    (&[(0, 3), (0, 0)], "d is on 3 lines, also on 2, 3 — :id 3 gives one a new id", false),
    // the copied prerequisite in the middle of its twins
    (&[(0, 3), (0, 5)], "e is on 3 lines, also on 5, 7 — :id 6 gives one a new id", true),
    (&[(0, 3), (0, 5)], "e is on 3 lines, also on 5, 7 — :id 5 gives one a new id", false),
    (&[(0, 3), (0, 5)], "e is on 3 lines, also on 5, 7 — :id 7 gives one a new id", false),
    // the waiting line is the copied twin: named, and not given the new id
    (&[(0, 0), (0, 1)], "d is on 3 lines, also on 1, 3 — :id 2 gives one a new id", true),
    (&[(0, 0), (0, 1)], "d is on 3 lines, also on 1, 3 — :id 1 gives one a new id", false),
    (&[(0, 0), (0, 1)], "d is on 3 lines, also on 1, 3 — :id 3 gives one a new id", false),
    (&[(0, 0), (0, 1)], "d is on 2 lines, also on 3 — :id 2 gives one a new id", false),
];

#[test]
fn a_twin_refusal_of_a_dep_gives_the_prerequisite_a_new_id() {
    let files = [LINKED.to_vec(), COPIES.to_vec()];
    let shown: Lines =
        &[(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (0, 5), (0, 6)];
    for (seen, said, want) in LINKS {
        let ok = passes(&files, (seen, shown, None), OFF, said, true);
        assert_eq!(ok, want, "{said}");
    }
}

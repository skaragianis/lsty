//! The check of a twin refusal: what it lets through and what it fails.

use std::panic::{AssertUnwindSafe, catch_unwind};

use lsty_core::{
    config::Config,
    dates::Date,
    errs::{Before, Clause as C, Screen, Show, Shown as Place, Source},
};

use super::*;
use crate::{
    fuzzing::{Files, Message, said::typed},
    press::Command,
};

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
/// runs, none for a `:` command; then line 0 alone pressed and hidden,
/// beside a row that is not a twin, then beside a twin; then line 3 alone
/// pressed, beside the row of line 0, its first twin; line 7 of done.txt
/// alone; then the todo line and the done copy of `m` pressed, the key
/// running `reopen`, and a `:` command over the done copy of `m` and a todo
/// line of another id; then the first done copy of `m`, above the two others
/// in a sort that draws the last of them first; then line 11 alone, copied
/// in done.txt, its twin hidden.
const SHOWN: [Shown; 23] = [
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
    (&[(0, 0)], &[(0, 1)], None),
    (&[(0, 0)], &[(0, 2)], None),
    (&[(0, 21)], &[(0, 22)], None),
    (&[(0, 3)], &[(0, 0)], None),
    (&[(0, 11), (1, 0)], &[(0, 11), (0, 12), (1, 0)], None),
    (&[], &[(1, 7)], None),
    (
        &[(0, 11), (1, 0)],
        &[(0, 11), (0, 12), (1, 0)],
        Some(Command::Reopen),
    ),
    (&[(0, 1), (1, 0)], &[(0, 11), (0, 12), (1, 0)], None),
    (&[(1, 0)], &[(1, 0), (1, 5), (1, 4)], None),
    (&[(0, 11)], &[(0, 11)], None),
];

/// Every switch off.
const OFF: &[Hidden] = &[
    Hidden::Done,
    Hidden::Later,
    Hidden::Blocked,
    Hidden::Archive,
];

/// A list of `SHOWN`, the switches off, a refusal of the id on N lines,
/// the other lines it names, what it says after, and whether the check
/// passes it.
type Case = (
    usize,
    &'static [Hidden],
    &'static str,
    usize,
    &'static [At],
    After,
    bool,
);

/// A line a refusal names: by its row, its line of the todo file, or of
/// the done file.
#[derive(Clone, Copy, Debug)]
enum At {
    R(usize),
    L(u32),
    D(u32),
}

/// What a refusal says after the lines it names: nothing, the step that
/// gives the row, or the line of the done file, a new id, the switches, or
/// `gc` with none, that show the line of the todo file, or the file of its
/// lines.
#[derive(Clone, Copy, Debug)]
enum After {
    Bare,
    NewId(usize),
    NewIdDone(u32),
    Step(&'static [Hidden], u32),
    Of(Source),
}

use After::{Bare, NewId, NewIdDone, Of, Step};

use self::At::{D, L, R};

/// A refusal: its id, its count of lines, the other lines it names, and
/// what it says after.
type Twins<'a> = (&'a str, usize, &'a [At], After);

/// The message a refusal says.
fn said((id, lines, also, after): Twins<'_>) -> Message {
    let at = |a: &At| match *a {
        R(n) => typed::row(n),
        L(n) => typed::line(n, false),
        D(n) => typed::line(n, true),
    };
    let twins = C::Twins(id.into(), lines, also.iter().map(at).collect());
    let then = match after {
        Bare => None,
        NewId(n) => {
            Some(C::Screen(Screen::NewId(Place::Row(n), Before::default())))
        }
        NewIdDone(n) => {
            let nr = lsty_core::todotxt::Nr::new(n).unwrap();
            let at = Place::unrowed(Source::Done, nr);
            Some(C::Screen(Screen::NewId(at, Before::default())))
        }
        Step(switches, n) => {
            let nr = lsty_core::todotxt::Nr::new(n).unwrap();
            let show = Show::new(0, false, Vec::from(switches));
            Some(C::Screen(Screen::Shows(show, Place::Line(nr))))
        }
        Of(source) => {
            let file = typed::file(source);
            return typed::read([C::IdOnLinesOf(id.into(), lines, file)]);
        }
    };
    typed::read([twins].into_iter().chain(then))
}

#[rustfmt::skip]
const CASES: [Case; 91] = [
    // line 0 acted on (`:dep 4 on 1`, or a move of it): only its new id
    // clears the refusal
    (0, OFF, "b", 3, &[R(2), R(3)], NewId(2), false),
    (0, OFF, "b", 3, &[R(2), R(3)], NewId(3), false),
    (0, OFF, "b", 3, &[R(2), R(3)], NewId(1), true),
    // the waiting line is a twin too: its new id leaves line 0 twinned
    (6, OFF, "b", 3, &[R(2), R(3)], NewId(3), false),
    (6, OFF, "b", 3, &[R(2), R(3)], NewId(1), true),
    // a lookup by id renames the first line it counts, whichever it took
    (7, OFF, "u", 2, &[], NewId(1), true),
    (7, OFF, "u", 2, &[], NewId(2), false),
    (1, OFF, "b", 3, &[L(3), L(4)], NewId(1), true),
    (2, OFF, "b", 3, &[R(2), R(3)], NewId(2), false),
    (0, OFF, "b", 3, &[R(2), L(4)], NewId(2), false),
    (0, OFF, "b", 3, &[R(2), R(3)], NewId(99), false),
    (0, OFF, "b", 3, &[R(1), R(3)], NewId(3), false),
    (0, OFF, "b", 3, &[R(2), R(2)], NewId(2), false),
    // line 3 holds the id too, and goes unnamed
    (0, OFF, "b", 2, &[R(2)], NewId(1), false),
    // a move of several refuses for the first it moves, in the order of
    // the rows
    (8, OFF, "r", 2, &[R(3)], NewId(1), true),
    (1, OFF, "b", 3, &[], NewId(1), true),
    // the first it counts that a row shows
    (10, OFF, "b", 3, &[], NewId(1), true),
    (10, OFF, "b", 3, &[], NewId(2), false),
    (0, OFF, "b", 3, &[R(2), R(3)], Step(&[], 1), false),
    (3, OFF, "b", 3, &[], Step(&[], 1), true),
    (3, OFF, "b", 2, &[], Step(&[], 1), false),
    (1, OFF, "b", 3, &[], Step(&[], 1), false),
    (3, OFF, "b", 3, &[], Step(&[Hidden::Done], 1), false),
    (3, OFF, "e", 2, &[], Step(&[Hidden::Done], 5), true),
    (3, OFF, "e", 2, &[], Step(&[Hidden::Later], 5), false),
    (3, OFF, "e", 2, &[], Step(&[], 5), false),
    (3, &[], "e", 2, &[], Step(&[], 5), true),
    (3, OFF, "l", 2, &[], Step(&[Hidden::Later], 7), true),
    (3, OFF, "k", 2, &[], Step(&[Hidden::Blocked], 9), true),
    (4, OFF, "m", 2, &[], Step(&[Hidden::Done], 12), true),
    (4, OFF, "m", 2, &[], Step(&[], 12), false),
    (3, OFF, "p", 2, &[], Step(&[Hidden::Later], 14), true),
    (3, OFF, "s", 2, &[], Step(&[], 16), true),
    (3, OFF, "s", 2, &[], Step(&[Hidden::Blocked], 16), false),
    (3, OFF, "w", 2, &[], Step(&[], 18), true),
    (3, OFF, "y", 2, &[], Step(&[Hidden::Later], 20), false),
    (3, OFF, "y", 2, &[], Step(&[Hidden::Done, Hidden::Later], 20), true),
    (3, &[Hidden::Later, Hidden::Blocked, Hidden::Archive], "y", 2, &[], Step(&[Hidden::Later], 20), true),
    (3, &[], "y", 2, &[], Step(&[], 20), true),
    (3, OFF, "j", 2, &[], Step(&[Hidden::Later, Hidden::Blocked], 22), true),
    (3, OFF, "j", 2, &[], Step(&[Hidden::Later], 22), false),
    (3, OFF, "j", 2, &[], Step(&[Hidden::Blocked], 22), false),
    (3, OFF, "h", 2, &[], Step(&[], 26), true),
    (3, OFF, "h", 2, &[], Step(&[Hidden::Blocked], 26), false),
    // the other lines named, none a row, and what shows the first
    (13, OFF, "b", 3, &[L(3), L(4)], Step(&[], 1), true),
    (13, OFF, "b", 3, &[L(3), L(4)], Step(&[Hidden::Done], 1), false),
    (13, OFF, "b", 3, &[L(3)], Step(&[], 1), false),
    // the line acted on is no row, another twin is: the step shows it
    (14, OFF, "b", 3, &[R(1), L(4)], Step(&[], 1), true),
    (14, OFF, "b", 3, &[R(1), L(4)], Step(&[], 4), false),
    // it is the line pressed, not the first twin, that the step shows
    (16, OFF, "b", 3, &[R(1), L(3)], Step(&[], 4), true),
    (16, OFF, "b", 3, &[R(1), L(3)], Step(&[], 3), false),
    (10, OFF, "b", 3, &[], Step(&[], 1), false),
    // and when the line acted on is a row, no step shows it
    (1, OFF, "b", 3, &[L(3), L(4)], Step(&[], 1), false),
    (9, OFF, "j", 2, &[L(22)], Step(&[Hidden::Later], 23), false),
    (15, OFF, "j", 2, &[R(1)], Step(&[Hidden::Later, Hidden::Blocked], 22), true),
    (15, OFF, "j", 2, &[R(1)], Step(&[Hidden::Later], 22), false),
    (15, OFF, "j", 2, &[R(1)], Step(&[Hidden::Blocked], 22), false),
    (9, OFF, "j", 2, &[L(22)], Step(&[], 23), false),
    // the line acted on is a row, and copied: the step shows the first
    // other, and only then
    (22, OFF, "m", 2, &[L(13)], Step(&[Hidden::Done], 13), true),
    (22, OFF, "m", 2, &[L(13)], Step(&[], 13), false),
    (22, OFF, "m", 2, &[L(13)], Step(&[Hidden::Done], 12), false),
    (12, OFF, "m", 2, &[R(2)], Step(&[Hidden::Done], 13), false),
    (1, OFF, "b", 3, &[L(3), L(4)], Step(&[], 3), false),
    (3, OFF, "b", 3, &[], Step(&[], 3), false),
    (3, OFF, "m", 2, &[], Bare, true),
    (3, OFF, "m", 3, &[], Bare, false),
    (3, OFF, "v", 2, &[], Bare, true),
    (3, OFF, "q", 1, &[], Bare, false),
    (3, OFF, "m", 2, &[], Of(Source::Todo), true),
    (3, OFF, "v", 2, &[], Of(Source::Done), true),
    (3, OFF, "v", 2, &[], Of(Source::Todo), false),
    (5, OFF, "m", 5, &[R(1), R(2), D(5), D(6)], NewId(3), true),
    (5, OFF, "m", 5, &[R(1), R(2), D(5), D(6)], NewId(1), false),
    // a move of line done:1, whose copy is on 12: the first twin named
    (5, OFF, "m", 3, &[D(5), D(6)], NewIdDone(5), true),
    (5, OFF, "m", 3, &[D(5), D(6)], NewIdDone(6), false),
    // the first by its line, wherever a sort draws it
    (21, OFF, "m", 3, &[R(2), R(3)], NewId(3), true),
    (21, OFF, "m", 3, &[R(2), R(3)], NewId(2), false),
    // line done:8 has no copy: only its own new id
    (7, OFF, "u", 2, &[R(1)], NewId(1), false),
    (7, OFF, "u", 2, &[R(1)], NewId(2), true),
    // a done twin pressed beside the one that leaves todo.txt is passed over
    (17, OFF, "m", 2, &[R(2)], NewId(1), true),
    (17, OFF, "m", 3, &[R(1), R(2)], NewId(3), false),
    // a `:` command's step is the done copy it passes over: the twin in
    // todo.txt that refused the move goes unnamed
    (17, OFF, "m", 3, &[D(5), D(6)], NewId(3), false),
    // and when it acted on no line of the id in todo.txt, those twins are
    // not its to name: the done copies alone refuse the move
    (5, OFF, "m", 3, &[D(5), D(6)], NewId(3), true),
    // only a `:` command judges the done copy by todo.txt too, and only
    // by the lines of the id it acted on there
    (19, OFF, "m", 3, &[D(5), D(6)], NewId(3), true),
    (20, OFF, "m", 3, &[D(5), D(6)], NewId(3), true),
    // a line of done.txt is named by its line, so the first always is
    (18, OFF, "u", 2, &[], NewIdDone(7), true),
    (18, OFF, "u", 2, &[], NewId(1), false),
    // `x` moves the open twin only: the done one it passes over stays
    (11, OFF, "e", 2, &[R(1)], NewId(2), true),
    (11, OFF, "e", 2, &[R(2)], NewId(1), false),
    (11, OFF, "e", 2, &[R(2)], NewId(2), false),
    // `x` passes over the copied line: it finishes no move, so the new id
    // of the first twin named clears nothing
    (12, OFF, "m", 2, &[R(2)], NewId(2), false),
];

/// Whether the check passes `said` by a press on the lines `seen`, `shown`
/// the lines of the rows, `runs` the command of the key and the switches
/// `off` off, over the files `before` the key and `files` after it; for a
/// `:dep`, `seen` is the waiting line and the prerequisite.
fn passes(
    said: Message,
    (seen, shown, runs): Shown,
    off: &[Hidden],
    [before, files]: [&Files; 2],
    dep: bool,
) -> bool {
    let name = format!("{said:?}");
    let rows: Rows = (1..).zip(shown.iter().copied()).collect();
    let config = Config {
        hidden_tasks: off.to_vec(),
        ..Config::default()
    };
    let run = || {
        let press = Press {
            said,
            escapes: 0,
            was: &rows,
            listed: before,
            closed: None,
            over: &[],
            rows: seen,
            seen,
            aim: None,
            runs,
            colon: runs.is_none(),
            ranged: None,
            today: Date::parse("2026-09-30").unwrap(),
            name: &name,
            files: [before, files],
            moved: [&[]; 2],
            pairs: &[],
            onto: &[],
            typed: false,
            draft: None,
            staged: None,
            archives: false,
        };
        held(&press, &rows, Shows::new(&config));
        if dep {
            let link = [0, 1].map(|i| seen.get(i).copied());
            dep_held(&press.said, link, (files, &rows), &name);
        }
    };
    catch_unwind(AssertUnwindSafe(run)).is_ok()
}

#[test]
fn a_twin_refusal_must_name_the_other_twins_by_the_rows_shown() {
    let files = [TWINS.to_vec(), DONE.to_vec()];
    for (shown, off, id, lines, also, after, want) in CASES {
        let said = said((id, lines, also, after));
        let ok = passes(said, SHOWN[shown], off, [&files; 2], false);
        assert_eq!(ok, want, "{id} {lines} {after:?}");
    }
    // `id:… is in todo.txt and done.txt`, true of the files after the key:
    // `u` was in both before it, and is in done.txt alone after
    let both = [b"U id:u\n".to_vec(), DONE.to_vec()];
    for (id, before, want) in [("m", &files, true), ("u", &both, false)] {
        let file = |source| typed::file(source);
        let in_both =
            C::IdInBoth(id.into(), file(Source::Todo), file(Source::Done));
        let said = typed::read([in_both]);
        let ok = passes(said, SHOWN[0], OFF, [before, &files], false);
        assert_eq!(ok, want, "{id} in both");
    }
}

/// Twins of `d` (lines 0 to 2, line 0 copied in done.txt) and of `e`
/// (lines 4 to 6, line 5 copied in done.txt), all shown.
const LINKED: &[u8] = b"A id:d\nB id:d\nC id:d\nZ\nE id:e\nF id:e\nG id:e\n";
const COPIES: &[u8] = b"x 2026-09-01 A id:d\nx 2026-09-01 F id:e\n";

/// The waiting line and the prerequisite of a `:dep`, each on the row after
/// its line, a refusal of the id with the other lines and the new id it names,
/// and whether the check passes it.
type Link = (Lines, &'static str, usize, &'static [At], usize, bool);

#[rustfmt::skip]
const LINKS: [Link; 10] = [
    // `:dep 4 on 1`, the prerequisite copied: only its new id clears the
    // refusal, though a move of it would hint the first twin
    (&[(0, 3), (0, 0)], "d", 3, &[R(2), R(3)], 1, true),
    (&[(0, 3), (0, 0)], "d", 3, &[R(2), R(3)], 2, false),
    (&[(0, 3), (0, 0)], "d", 3, &[R(2), R(3)], 3, false),
    // the copied prerequisite in the middle of its twins
    (&[(0, 3), (0, 5)], "e", 3, &[R(5), R(7)], 6, true),
    (&[(0, 3), (0, 5)], "e", 3, &[R(5), R(7)], 5, false),
    (&[(0, 3), (0, 5)], "e", 3, &[R(5), R(7)], 7, false),
    // the waiting line is the copied twin: named, and not given the new id
    (&[(0, 0), (0, 1)], "d", 3, &[R(1), R(3)], 2, true),
    (&[(0, 0), (0, 1)], "d", 3, &[R(1), R(3)], 1, false),
    (&[(0, 0), (0, 1)], "d", 3, &[R(1), R(3)], 3, false),
    (&[(0, 0), (0, 1)], "d", 2, &[R(3)], 2, false),
];

#[test]
fn a_twin_refusal_of_a_dep_gives_the_prerequisite_a_new_id() {
    let files = [LINKED.to_vec(), COPIES.to_vec()];
    let shown: Lines =
        &[(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (0, 5), (0, 6)];
    for (seen, id, lines, also, new, want) in LINKS {
        let said = said((id, lines, also, NewId(new)));
        let ok = passes(said, (seen, shown, None), OFF, [&files; 2], true);
        assert_eq!(ok, want, "{seen:?} {id} {lines} {new}");
    }
}

//! The checks of the `hints` property: what a note of a claim says of the
//! lines it names.

use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
};

use lsty_core::{
    dates::Date,
    errs::{
        Back as Whose, Blocker, Clause as C, Count, Did, Fixed, Hint, Of as O,
        Pass, Phrase, Screen, Shown, Source, Tasks, Token, Waits, Way,
    },
};

use super::*;
use crate::{
    fuzzing::{
        At, Link, Said, Same, Side, Tagged, asked,
        clip::{self, Clip, clip_after, unrelinked, unrestored},
        finished::{finished, name_finished},
        follows, line_named, named_places,
        said::{
            Blocked, Count as Counted, Then, tag,
            typed::{
                archived_to, claim, done, file, first, fixed, id, line, of,
                pri, read, row, tasks, token,
            },
        },
        same::claim_cut,
        shown,
        waits::{blocked_at, loops_said},
    },
    history::Again,
    msg::Cmd,
    test_util::{Board, keys},
};

#[path = "gone_tests.rs"]
mod gone;
#[path = "refused_tests.rs"]
mod refused;
#[path = "retold_tests.rs"]
mod retold;

/// Files that hold nothing.
static NONE: Files = [Vec::new(), Vec::new()];

const CLAIM: &str = "G started:2026-09-29T0700Z owner:agent2";
const TWO: &str = "G started:2026-09-29T0700Z owner:agent2 owner:agent3";

/// A press that read the row 1 on the line 0 and acted on `seen`, of
/// files no one changed behind the list.
fn press<'a>(rows: &'a Rows, seen: &'a [(usize, usize)]) -> Press<'a> {
    Press {
        said: read([]),
        was: rows,
        listed: &NONE,
        closed: None,
        over: &[],
        rows: seen,
        seen,
        aim: None,
        runs: None,
        colon: false,
        ranged: false,
        selected: false,
        today: Date::parse("2026-09-30").unwrap(),
        name: "",
        files: [&NONE; 2],
        moved: [&[]; 2],
    }
}

/// The lines a key acted on, and whether it was an undo or a redo.
type Acted<'a> = (&'a [(usize, usize)], Option<Action>);

/// The note of a claim on line 0, as the check reads it against the files
/// before and after the write: true of the lines it names, and of a task
/// the key acted on (`seen`), or an undo or a redo (`way`) wrote.
fn says(
    side: &Side,
    (note, yours): (C, bool),
    files: (&Files, &Files),
    (seen, way): Acted<'_>,
) -> bool {
    let rows = HashMap::from([(1, (0, 0))]);
    let mut press = press(&rows, seen);
    (press.listed, press.aim) = (files.0, way);
    let body = read([note]);
    let (Some(name), Kind::Claim { how, holder }) =
        (&body.clauses[0].name, &body.clauses[0].kind)
    else {
        panic!("{body:?} is no note of a claim");
    };
    let mut claim =
        Claim::of(&press, (&rows, files), &body, (name, *how, holder));
    claim.yours = yours;
    Side::claim_held(&press, files, &claim)
        && side.claim_acted(&press, files, &claim)
}

const IS: Phrase = Phrase::Is;
const WAS: Phrase = Phrase::Was;

/// A note of row 1 (`1 is claimed by agent2`), whether `now yours` follows
/// it, the line before, the line after, and whether the note is true of
/// them.
type Row = (Phrase, bool, &'static str, &'static str, bool);

/// A note of a claim is true of the lines the write left: given back only
/// when the line before did not hold the claim and `started:` and the first
/// `owner:` after do, ended only when the line before held the claim and the
/// line after does not; a claim the write left is not said.
const ROWS: [Row; 21] = [
    // is: given back
    (
        IS,
        false,
        "H",
        "H started:2026-09-29T0700Z owner:agent2",
        true,
    ),
    (
        IS,
        false,
        CLAIM,
        "H started:2026-09-29T0700Z owner:agent2",
        false,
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
];

type Cut = (&'static str, Option<&'static str>, bool);

/// A line, the owner a clause names, and whether the line is `G` with the
/// claim tags dropped and was started by that owner (none: not started).
const CUTS: [Cut; 9] = [
    (CLAIM, Some("agent2"), true),
    (CLAIM, None, false),
    (CLAIM, Some("agent3"), false),
    (TWO, Some("agent2"), true),
    (TWO, Some("agent2, agent3"), false),
    ("G started:2026-09-29T0700Z", None, true),
    ("G started:2026-09-29T0700Z", Some("agent2"), false),
    ("G", Some("agent2"), false),
    ("G", None, true),
];

#[test]
fn a_note_of_a_claim_is_true_of_the_lines_it_names() {
    let side = Side::new(b"A", 0);
    let files = |line: &str| [line.as_bytes().to_vec(), Vec::new()];
    for (note, yours, before, after, want) in ROWS {
        let files = (&files(before), &files(after));
        let said = claim(row(1), note, false);
        let got = says(&side, (said, yours), files, (&[(0, 0)], None));
        assert_eq!(got, want, "{note:?} {yours}: {before} -> {after}");
    }
    // A note that names its task by its `id:` is read where each set of files
    // holds it, which differ when the key moved it to the done file.
    let before = [format!("{CLAIM} id:g\nB").into_bytes(), Vec::new()];
    let done = "x G started:2026-09-29T0700Z owner:agent3 id:g";
    let after = [b"B".to_vec(), done.as_bytes().to_vec()];
    let at = |seen| {
        let note = claim(id("g"), WAS, false);
        says(&side, (note, false), (&before, &after), (seen, None))
    };
    assert!(at(&[(0, 0)]) && !at(&[(0, 1)]) && !at(&[]));
    // An undo or a redo acted on a task whose line it wrote, and says a
    // claim only when it changed it; a move, on none whose claim it names.
    let redo = |[before, after]: [&str; 2], key| {
        let files = (&files(before), &files(after));
        let note = claim(row(1), IS, false);
        says(&side, (note, false), files, (&[(0, 0)], Some(key)))
    };
    let tagged = format!("{CLAIM} +p");
    assert!(redo(["G", &tagged], Action::Redo));
    assert!(!redo([CLAIM, &tagged], Action::Redo));
    assert!(!redo([CLAIM; 2], Action::Redo));
    assert!(!redo([CLAIM; 2], Action::MoveTaskUp));
    // a reopened task says whose claim it is back to, by the line after
    let open = "H started:2026-09-29T0700Z";
    let yours = Some(Back::YoursAgain);
    let by = |owner: &str| Some(Back::To(owner.into()));
    let backs = [
        (open, yours.clone()),
        (CLAIM, by("agent2")),
        ("H owner:agent2", None),
        ("H", None),
        ("x 2026-09-29 H started:2026-09-29T0700Z owner:agent2", None),
        ("", None),
        ("H started:2026-09-29T0700Z owner:a:b", yours),
    ];
    // a line of done.txt is done, `x` or not
    let done = [(1, "H started:2026-09-29T0700Z", None)];
    let backs = backs.map(|(line, want)| (0, line, want));
    for (file, line, want) in backs.into_iter().chain(done) {
        let mut files = Files::default();
        files[file] = line.into();
        assert_eq!(back_to(&Held::at(&files, (file, 0))), want, "{line}");
    }
}

/// A task said reopened is the same one, open in todo.txt; an undo puts it
/// back done.
#[test]
fn a_task_back_from_the_done_file_is_open() {
    let (done, twice) = ("x 2026-09-01 H", "x 2026-09-01 x H");
    let went = [
        (false, (1, done), (0, "H"), true),
        (false, (1, "H"), (0, "H"), true),
        (false, (1, twice), (0, "2026-09-01 x H"), true),
        (false, (1, twice), (0, "2026-09-01 x J"), false),
        (false, (1, twice), (0, twice), false),
        (false, (0, "H"), (0, "H"), false),
        (true, (0, "H"), (1, done), true),
        (true, (0, twice), (1, twice), false),
        (true, (0, "H"), (0, "H"), false),
    ];
    for (undo, was, now, want) in went {
        let note = of(3, O::Reopened(Some(row(1)), None));
        let said = read(if undo {
            again(Way::Undo, [note])
        } else {
            vec![note]
        });
        let m = said.moves().next().unwrap();
        let (from, to) = (Name::Row(3), Name::Row(1));
        assert_eq!((&m.from, &m.to), (&from, &to));
        assert!(!m.shifts(&from));
        let [then, left] = [was, now].map(|(file, line): (usize, &str)| {
            let mut files = NONE.clone();
            files[file] = line.into();
            files
        });
        let ends = [(&then, (was.0, 0)), (&left, (now.0, 0))];
        let reopened = m.via == Via::Reopened;
        let held = crate::fuzzing::held_as(reopened, undo, ends);
        assert_eq!(held, want, "{undo}: {was:?} -> {now:?}");
    }
}

/// A paste's count reads into its own value: the lines it joined only of
/// one task that moved none, from more than one line; a count of a paste
/// that could not be stops the run.
fn pastes_are_read() {
    let pasted = |n, moved, joined| {
        let said = || read([C::Count(Count::Pasted(n, moved, joined))]);
        Some(catch_unwind(said).ok()?.clauses.swap_remove(0).kind)
    };
    let count = |n, moved, joined| {
        Some(Kind::Count(n, Counted::Pasted { moved, joined }))
    };
    assert_eq!(pasted(1, 0, 3), count(1, 0, 3));
    assert_eq!(pasted(3, 2, 0), count(3, 2, 0));
    assert_eq!(pasted(2, 2, 2), count(2, 2, 0));
    for (n, moved, joined) in [(1, 2, 0), (2, 0, 2), (1, 0, 1)] {
        assert!(pasted(n, moved, joined).is_none(), "{n} {moved} {joined}");
    }
}

/// A task given an id (`1 is id:b`) has its first `id:` replaced by it,
/// or it appended; a line with no creation date may gain its done date,
/// or else today's, in front. Nothing else of the line changes. A
/// dependent that followed it has the new id once.
fn ids_are_given_as_put_id_gives_them() {
    let kind = |said| read([of(1, said)]).clauses.swap_remove(0).kind;
    let (id, day) = (Tagged::Id("b".into(), None), "2026-10-01".to_owned());
    assert_eq!(kind(O::IsId("b".into(), false)), tag(id, true, false));
    assert_eq!(
        kind(O::Due(day.parse().unwrap())),
        tag(Tagged::Due(day), true, false)
    );
    let today = Date::parse("2026-09-30").unwrap();
    let given = [
        ("A id:b dep:c", "A id:a dep:c", true),
        ("A  id:b", "A  id:a", true),
        ("A id:b id:c", "A id:a id:c", true),
        ("A id:a id:b", "A id:a id:c", false),
        ("A dep:c id:b", "A dep:c", true),
        ("A", "A id:a", false),
        ("A id:b +r", "A id:a", false),
        ("2026-09-30 A id:b", "A", true),
        ("2026-09-29 A id:b", "A", false),
        ("2026-09-30 A id:b", "2026-09-29 A", false),
        ("x 2026-09-01 2026-09-01 A id:b", "x 2026-09-01 A", true),
        ("x 2026-09-01 2026-09-30 A id:b", "x 2026-09-01 A", false),
        ("(B) A id:b", "(A) A", false),
    ];
    for (now, was, want) in given {
        let same = Same::Id("b".into(), None, today);
        assert_eq!(same.holds(now.as_bytes(), was.as_bytes()), want, "{now}");
    }
    // `1 is now id:b (was id:a)`: the id it replaced is `a`
    for (was, want) in [("A id:a", true), ("A id:z", false), ("A", false)] {
        let same = Same::Id("b".into(), Some("a".into()), today);
        assert_eq!(same.holds(b"A id:b", was.as_bytes()), want, "{was}");
    }
    // `3 now waits for id:t001`: only its `dep:` tags differ, the new id
    // once; a repeat the person typed stays. Unblocked, it lost some and
    // gained none; relinked, it has more.
    let once = ["F dep:x dep:x dep:t001", "F dep:t001 dep:t001", "F dep:x"];
    let once = once.map(|now| follows(now.as_bytes(), "t001"));
    assert_eq!(once, [true, false, false]);
    for (same, now, want) in [
        (&Same::Followed, "F dep:x dep:x dep:t001", true),
        (&Same::Followed, "F dep:t001 +r", false),
        (&Same::Unblocked, "F dep:u", true),
        (&Same::Unblocked, "F dep:u dep:t", false),
        (&Same::Unblocked, "F dep:v", false),
        (&Same::Relinked, "F dep:t dep:u dep:t", true),
        (&Same::Relinked, "F dep:u dep:t", false),
    ] {
        let was = b"F dep:t dep:u";
        assert_eq!(same.holds(now.as_bytes(), was), want, "{now}");
    }
}

/// A dependent stopped is its line without the claim tags, and its clause
/// names the owner of the line.
#[test]
fn a_stopped_clause_names_the_claim_the_line_held() {
    for (was, holder, want) in CUTS {
        let line = was.as_bytes();
        let cut = claim_cut(b"G", line) && claimed_by(holder, line);
        assert_eq!(cut, want, "{holder:?}: {was}");
    }
    waits_name_their_tasks();
    // A stopped task named by its `id:` is the line that holds it, the todo
    // file's first, whatever twins the done file has; an id two lines of
    // the first file that holds it share names no task.
    let files = [
        b"A id:a\nB dep:a\nC id:c\nF id:f".to_vec(),
        b"x D id:a\nx E id:e\nx F id:f\nx G id:f\nH\nI wontdo:true\n\
          x J id:h\nx K id:h"
            .to_vec(),
    ];
    let rows = HashMap::from([(1, (0, 0))]);
    let lines = [
        Name::Id("a".into()),
        Name::Id("c".into()),
        Name::Id("e".into()),
        Name::Id("f".into()),
        Name::Row(1),
    ]
    .map(|n| line_named(&n, &rows, &files, ""));
    assert_eq!(lines, [(0, 0), (0, 2), (1, 1), (0, 3), (0, 0)]);
    let id = Name::Id("h".into());
    let twins = catch_unwind(|| line_named(&id, &rows, &files, ""));
    assert!(twins.is_err());
    pastes_are_read();
    ids_are_given_as_put_id_gives_them();
    // A task no row shows is named by a line no row of the list read stands
    // on, whichever of the lines another writer's copy of the row went to: a
    // line of a twin is a row too. A row is its line of the list read.
    let mut side = Side::new(b"A\nB\nC", 0);
    side.moved = Some(vec![vec![0, 1], vec![2], vec![3]]);
    let press = press(&rows, &[]);
    let at =
        |n| catch_unwind(AssertUnwindSafe(|| side.stood(&press, &files, &n)));
    assert!(at(Name::Line(2)).is_err());
    assert_eq!(at(Name::Line(3)).unwrap(), (&files, (0, 2)));
    assert_eq!(at(Name::Row(1)).unwrap(), (&NONE, (0, 0)));
    edits_say_their_row(&files);
    counts_say_their_lines(&files);
    reopens_are_read_once();
    a_refusal_names_a_done_task_the_list_showed();
}

/// A refusal on a done task names the one the key acts on, as the list
/// showed it before the key, even when another writer has since taken it
/// from the files, and not another done row. A command refuses a selection
/// only while one is on.
fn a_refusal_names_a_done_task_the_list_showed() {
    let rows = HashMap::new();
    let mut side = Side::new(b"x D\nx E", 0);
    let shown = over(&side.model, None).0;
    assert_eq!(shown, Some(Shown::Row(1)));
    // `.` of a move repeats over one row, whatever count is typed.
    let again = Again::Task {
        action: Action::MoveTaskDown,
        count: 1,
    };
    side.model.again = Some(again);
    keys(&mut side.model, "2");
    let (typed, repeat) = (
        count(&side.model, None),
        count(&side.model, Some(Action::Repeat)),
    );
    assert_eq!((typed, repeat), (2, 1));
    assert!(over(&side.model, None).0.is_none());
    // A move acts on the cursor task alone, whatever count is typed.
    assert_eq!(over(&side.model, Some(Action::MoveTaskUp)).0, shown);
    assert_eq!(over(&side.model, Some(Action::Repeat)).0, shown);
    refused::closed_lines(shown);
    // The refusal is of the range the `:` line ran with, a recalled one
    // with no selection on too.
    let refused = |ranged, selected| {
        let mut press = press(&rows, &[]);
        press.said = read([C::TakesNoTasks("sort".into())]);
        (press.ranged, press.selected) = (ranged, selected);
        let held = || echoes_held(&press, &rows, &Board::default());
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    assert!(refused(true, false) && !refused(false, true));
    refused::writes_nothing();
    // Its `<CR>` counts by `do` when the command it types runs `do`.
    for (typed, want) in [("do", true), ("Do", true), ("del ", false)] {
        let mut side = Side::new(b"A\nB", 0);
        keys(&mut side.model, &format!("V:{typed}"));
        let runs = side.runs(asked(&side.model, "<CR>"));
        assert_eq!(runs == Some(Command::Do), want, "{typed}");
    }
    done_is_read_off_the_file();
}

/// Each state a refusal says is read off the line and its file: a line of
/// done.txt is a done task, `x` or not.
fn done_is_read_off_the_file() {
    let mut side = Side::new(b"D", 2);
    std::fs::write(side.dir.path().join("done.txt"), " id:o").unwrap();
    drop(crate::test_util::reload(&mut side.model));
    keys(&mut side.model, "G");
    assert!(over(&side.model, None).0.is_some());
    // The rows of the lines that hold each state, of `x D`,
    // `D started:…` and `D`, in todo.txt then done.txt.
    let lines = ["x D", "D started:2026-09-29T0900Z", "D"];
    for (is, holds) in [
        (Is::Done, [true, false, false, false, false, false]),
        (Is::Archived, [false, false, false, true, true, true]),
    ] {
        let read =
            (0..6).map(|i| is_held(is, &Line::parse(lines[i % 3]), i > 2));
        assert_eq!(read.collect::<Vec<_>>(), holds, "{is:?}");
    }
    // A value a note says was not kept is a tag of the line that lsty does
    // not read: no date, or (not valid) no recurrence, one at least.
    let line =
        Line::parse(b"a due:soon due:2026-01-02 t:2026-01-01 rec:1w rec:x");
    for (bad, why, holds) in [
        (&["due:soon"][..], Unkept::Dates, true),
        (&["due:soon"], Unkept::Valid, false),
        (&["rec:x", "due:soon"], Unkept::Valid, true),
        (&["rec:x", "due:soon"], Unkept::Dates, false),
        (&["rec:1w"], Unkept::Valid, false),
        (&["due:2026-01-02"], Unkept::Dates, false),
        (&["t:2026-01-01"], Unkept::Dates, false),
        (&["due:zzz"], Unkept::Dates, false),
    ] {
        let bad: Vec<_> = bad.iter().map(|b| b.as_bytes().to_vec()).collect();
        assert_eq!(unkept_held(&line, &bad, why), holds, "{bad:?} {why:?}");
    }
}

/// A press says only what it did: of the rows it names, of the copies of a
/// move it finished, in its counts.
#[test]
fn a_press_says_only_what_it_did() {
    retold::undos_count_what_their_key_did();
    places_say_what_their_clause_does();
    lost_rows_are_read_against_the_list();
    finished_moves_leave_one_copy_of_each_id();
    a_prompt_a_move_and_a_yank_count_what_they_did();
    a_paste_counts_the_lines_it_moved();
}

/// Another program rewrites a selected task and puts it back, with a line
/// above it, before the list reads either: the list saw no task change, so
/// the lit `gv` that selects them is true.
#[test]
fn a_task_put_back_before_the_list_reads_is_still_selected() {
    let mut side = Side::new(b"A\nB\nC", 0);
    let write = |side: &Side, todo: &str| {
        std::fs::write(side.dir.path().join("todo.txt"), todo).unwrap();
    };
    for key in ["v", "j", "<Esc>"] {
        side.checked(key, &[]);
    }
    write(&side, "A\nB r\nC\n");
    side.checked("j", &[]);
    assert!(!side.read());
    write(&side, "Z\nA\nB\nC\n");
    drop(crate::test_util::reload(&mut side.model));
    side.checked("gv", &[]);
    assert_eq!(side.model.selected_rows(), Some((1, 2)));
}

/// An undo (`Way::Undo`) or a redo saying `clauses`.
fn again(way: Way, clauses: impl IntoIterator<Item = C>) -> Vec<C> {
    [C::Way(way, true)].into_iter().chain(clauses).collect()
}

fn did(n: usize) -> C {
    tasks(n, Tasks::Did(Did::Done))
}

fn deleted(n: usize) -> C {
    fixed(n, Fixed::Deleted)
}

/// A message, the file before its key, the lines the key acted on, and
/// whether the message holds of them.
type Seen = (Vec<C>, &'static [u8], &'static [(usize, usize)], bool);

/// The todo file before a finish, the copies the done file held before and
/// holds after, the lines acted on, the undo or redo it is, and whether the
/// finish holds.
type Finish = (
    &'static [u8],
    usize,
    &'static [(usize, usize)],
    usize,
    Option<Action>,
    bool,
);

/// A clause names its own row, and says whether it changed it, found it
/// already so, or left it (`changed since`), besides the rows it moves to.
fn places_say_what_their_clause_does() {
    let rows = [
        (
            of(1, O::Pass(Pass::AlreadyDone, None)),
            [(1, Said::Already, At::After)].to_vec(),
        ),
        (
            fixed(2, Fixed::ChangedSince),
            [(2, Said::Left, At::After)].to_vec(),
        ),
        (
            of(2, O::HasNo(b"owner:agent2".to_vec())),
            [(2, Said::Already, At::After)].to_vec(),
        ),
        (of(2, O::NotDates(vec![b"due:soon".to_vec()])), Vec::new()),
        (of(2, O::NotValid(vec![b"rec:x".to_vec()])), Vec::new()),
        (
            fixed(2, Fixed::IsArchived),
            [(2, Said::Already, At::After)].to_vec(),
        ),
        (
            of(2, O::Line(b"A already B".to_vec())),
            [(2, Said::Changed, At::After)].to_vec(),
        ),
        (
            C::Moved {
                first: row(3),
                second: Some(row(1)),
                back: false,
            },
            [
                (1, Said::Changed, At::Placed),
                (3, Said::Changed, At::Before),
            ]
            .to_vec(),
        ),
    ];
    for (said, want) in rows {
        let body = read([said]);
        let places = named_places(&body, false).into_iter();
        let places = places.map(|(n, c, at)| (n, c.kind.said(), at));
        assert!(places.eq(want), "{body:?}");
    }
    places_hold_of_their_rows();
}

/// Each clause says what it does to the check of a press on the lines `seen`
/// of a file that is `A\nB` now and was `before`: a row the key did not act
/// on is refused when its clause says the key left the task as it was, and a
/// row it changed is a line that changed; a key that wrote nothing changed or
/// left none. A twin the key took out elsewhere leaves a line as it was.
fn places_hold_of_their_rows() {
    let (first, second, same) = (b"X\nB", b"A\nX", b"A\nB");
    let already = || vec![of(1, O::Pass(Pass::AlreadyDone, None))];
    let edit = || vec![of(1, O::Line(b"zz".to_vec()))];
    let deleted = || vec![fixed(1, Fixed::Deleted)];
    let since = fixed(1, Fixed::ChangedSince);
    let unrestored = vec![since.clone(), C::Unrestored("b".into())];
    let rows: [Seen; 12] = [
        (already(), second, &[(0, 1)], false),
        (already(), second, &[(0, 0)], true),
        (edit(), second, &[], false),
        (edit(), first, &[], true),
        (deleted(), same, &[], false),
        (vec![since], same, &[(0, 1)], false),
        (unrestored, second, &[(0, 1)], true),
        (deleted(), first, &[(0, 1)], false),
        (deleted(), first, &[(0, 0)], true),
        (deleted(), first, &[], false),
        (already(), same, &[], false),
        (already(), b"A\nA\nB", &[(0, 0)], true),
    ];
    let mut side = Side::new(b"A\nB", 9);
    // A cut unlinked `Z` from `b`, and a write behind the list made it
    // row 1, `A`.
    let (cut, unlinked) = (
        [b"B id:b\nZ dep:b\nX".to_vec(), vec![]],
        [b"Z\nX".to_vec(), vec![]],
    );
    let step = (false, ([1, 0], None), &[None, Some(0), Some(1)][..]);
    let clip =
        clip_after(side.clip.clone(), step, (&cut, &unlinked), (b"B id:b", 0));
    let was = shown(&side.model);
    for (said, before, seen, holds) in rows {
        let before = [before.to_vec(), side.files()[1].clone()];
        side.clip = clip.clone();
        side.clip.behind(&before);
        let mut press = press(&was, seen);
        let moved = rows_kept((&before[0], &side.files()[0]));
        (press.said, press.listed, press.moved[0]) =
            (read(said.clone()), &before, &moved);
        let (now, after) = (shown(&side.model), side.files());
        let named = || side.named(&press, &now, [&before, &after]);
        let held = catch_unwind(AssertUnwindSafe(named)).is_ok();
        assert_eq!(held, holds, "{said:?} on {seen:?}");
    }
}

/// A message of a delete, where each line went, the files before and after
/// the key, and whether the message holds.
type Lost = (Vec<C>, Vec<Vec<usize>>, &'static [u8], &'static [u8], bool);

/// A row whose line another writer changed, twinned or took while the list
/// had not read it is read against the list (`A\nB`): a line with its words
/// that the key wrote, and the claim it held there.
fn lost_rows_are_read_against_the_list() {
    let gone = || vec![fixed(1, Fixed::Deleted)];
    let claimed = [gone(), vec![claim(row(1), Phrase::Was, false)]].concat();
    let lost: [Lost; 4] = [
        (gone(), vec![vec![], vec![1]], b"A\nB", b"A\nB", false),
        (gone(), vec![vec![], vec![2]], b"A\nA\nB", b"A\nB", true),
        (gone(), vec![vec![], vec![1]], b"A +r\nB", b"B", false),
        (claimed, vec![vec![], vec![2]], b"A\nA\nB", b"A\nB", false),
    ];
    let mut side = Side::new(b"A\nB", 9);
    let (was, listed) = (shown(&side.model), side.files());
    for (said, moved, before, after, holds) in lost {
        side.moved = Some(moved);
        std::fs::write(side.dir.path().join("todo.txt"), after).unwrap();
        let mut press = press(&was, &[]);
        (press.said, press.rows) = (read(said), &[(0, 0)]);
        press.listed = &listed;
        let before = [before.to_vec(), listed[1].clone()];
        let (now, after) = (shown(&side.model), side.files());
        let named = || side.named(&press, &now, [&before, &after]);
        let held = catch_unwind(AssertUnwindSafe(named)).is_ok();
        assert_eq!(held, holds, "{before:?} -> {after:?}");
    }
}

/// A key that finishes an interrupted move writes, and leaves no more done
/// lines with its id than it acted on, or than the done file held before,
/// or one; an undo or a redo gives the files back whatever ids they share,
/// and writes too: the todo file before the key, the copies the done file
/// held before and holds after, the lines acted on, the undo or redo.
fn finished_moves_leave_one_copy_of_each_id() {
    let copies = |n: usize| b"x 2026-09-01 Kept id:o\n".repeat(n);
    let rows: [Finish; 8] = [
        (b"B", 2, &[], 2, None, true),
        (b"A", 1, &[], 1, None, false),
        (b"A", 1, &[], 1, Some(Action::Redo), false),
        (b"A", 0, &[], 2, None, false),
        (b"A", 0, &[], 2, Some(Action::Undo), true),
        (b"A id:o\nB id:o", 0, &[(0, 0), (0, 1)], 2, None, true),
        (b"A id:o\nB", 0, &[(0, 0), (0, 1)], 2, None, false),
        (b"A", 0, &[], 1, None, true),
    ];
    let shown = HashMap::new();
    for (todo, was, seen, now, aim, holds) in rows {
        let mut press = press(&shown, seen);
        press.aim = aim;
        press.said = read([C::FinishedMove(id("o"), b"o".to_vec())]);
        let before = [todo.to_vec(), copies(was)];
        let after = [b"A".to_vec(), copies(now)];
        let finish = || finished(&press, [&before, &after]);
        let held = catch_unwind(AssertUnwindSafe(finish)).is_ok();
        assert_eq!(held, holds, "{todo:?} {was} {seen:?} {now} {aim:?}");
    }
    // A finished move is named by the line it names: the row of a step and
    // the line its undo retells are one; an id names the one line that
    // holds it, or none.
    let files = [b"Blocker id:b\nBlocker id:b\n".to_vec(), copies(1)];
    let named = |n, rows: &Rows| {
        let mut press = press(rows, &[]);
        (press.said, press.files) =
            (read([C::FinishedMove(n, Vec::new())]), [&files; 2]);
        name_finished(&mut press, rows);
        press.said.clauses.swap_remove(0).kind
    };
    let step = named(row(1), &HashMap::from([(1, (0, 0))]));
    assert_eq!(named(id("b"), &shown), Kind::Finished(Name::Id("b".into())));
    assert_eq!(named(line(1, false), &shown), step);
    assert_eq!(named(id("o"), &shown), Kind::Finished(Name::Done(1)));
    // The copy a finish wrote over is archived; one of another id, or with
    // no finish said, is not.
    let done = |text: &[u8]| [Vec::new(), text.to_vec()];
    let (copy, other) = (done(&copies(1)), done(b"x 2026-09-01 K id:p"));
    let finish = read([C::FinishedMove(id("o"), b"o".to_vec())]);
    let all = |_: &Line| true;
    assert_eq!(archived([&copy, &copy], &finish, all), 1);
    assert_eq!(archived([&other, &other], &finish, all), 0);
    assert_eq!(
        archived([&copy, &copy], &read([fixed(1, Fixed::Deleted)]), all),
        0
    );
}

/// Each way a message says a task waits for others or not, read once.
fn waits_name_their_tasks() {
    let rows = |n: &[usize]| n.iter().map(|n| Name::Row(*n)).collect();
    let typed = |n: &[usize]| n.iter().map(|n| row(*n)).collect();
    let stop = |names, holder: Option<&str>| {
        Kind::Waits(names, Link::Stopped(holder.map(str::to_owned)))
    };
    let waits =
        |names, waits, had| Kind::Waits(names, Link::Waits { waits, had });
    let by = vec![
        Blocker(row(1), b"A, b".to_vec()),
        Blocker(row(3), b"C".to_vec()),
    ];
    let blocked = Blocked {
        by: vec![(Name::Row(1), "A, b".into()), (Name::Row(3), "C".into())],
        cycle: false,
        then: Some(Then::Finish(None)),
    };
    let waits = [
        (
            O::Stopped(typed(&[1, 3]), Some(b"agent2".to_vec())),
            stop(rows(&[1, 3]), Some("agent2")),
        ),
        (O::Stopped(typed(&[1]), None), stop(rows(&[1]), None)),
        (
            O::Waits(Waits::Now, typed(&[1])),
            waits(rows(&[1]), true, false),
        ),
        (
            O::Waits(Waits::Already, typed(&[1])),
            waits(rows(&[1]), true, true),
        ),
        (
            O::Waits(Waits::NoLonger, vec![id("a")]),
            waits(vec![Name::Id("a".into())], false, true),
        ),
        (
            O::Waits(Waits::DoesNot, typed(&[1])),
            waits(rows(&[1]), false, false),
        ),
        (O::BlockedBy(by, false), Kind::Blocked(blocked)),
    ];
    let tail = C::Tail(Hint::Blocked(None));
    let first = |said: Vec<C>| {
        let clause = read(said).clauses.remove(0);
        (clause.name, clause.kind)
    };
    for (said, kind) in waits {
        let got = first(vec![of(2, said), tail.clone()]);
        assert_eq!(got, (Some(Name::Row(2)), kind));
    }
    // a done line waits for nothing: a start of it is not refused
    let at = |todo: &[u8]| blocked_at(&[todo.to_vec(), Vec::new()], (0, 0));
    assert!(at(b"H dep:o\nO id:o"));
    assert!(!at(b"x 2026-09-29 H dep:o\nO id:o"));
    let cycle = C::Cycle(typed(&[2, 1, 2]));
    let looped = C::Looped(vec![row(2), line(1, true), row(2)]);
    let path = vec![Name::Row(2), Name::Done(1), Name::Row(2)];
    assert_eq!(
        first(vec![cycle]),
        (Some(Name::Row(2)), Kind::Cycle(rows(&[2, 1, 2])))
    );
    assert_eq!(first(vec![looped]), (Some(Name::Row(2)), Kind::Loop(path)));
}

/// The clauses of a reopen are read once.
fn reopens_are_read_once() {
    let reopened =
        |n, at: Option<usize>, back| of(n, O::Reopened(at.map(row), back));
    let stopped = |n| of(n, O::Stopped(vec![row(1)], None));
    let reopens = [
        (
            vec![reopened(4, Some(2), Some(Whose::YoursAgain)), stopped(2)],
            Some((Name::Row(2), Some(Back::YoursAgain))),
        ),
        (
            vec![
                reopened(4, None, Some(Whose::To(b"a".to_vec()))),
                stopped(5),
            ],
            Some((Name::Row(4), Some(Back::To("a".into())))),
        ),
        (
            vec![
                reopened(3, Some(2), None),
                of(2, O::Waits(Waits::Now, vec![row(1)])),
            ],
            Some((Name::Row(2), None)),
        ),
        (vec![fixed(4, Fixed::Deleted)], None),
    ];
    for (said, want) in reopens {
        let said = read(said);
        let mut clauses = said.clauses.iter().peekable();
        let r = Reopen::of(clauses.next().unwrap(), &mut clauses);
        let got = r.map(|r| (r.now.clone(), r.back.cloned()));
        assert_eq!(got, want, "{said:?}");
    }
}

/// An edit says the whole line of the row it names, not another line.
fn edits_say_their_row(files: &Files) {
    let rows = HashMap::from([(1, (0, 0))]);
    let todo = b"(A) A started:2026-09-29T0700Z\nB dep:a\nC id:c\nF id:f";
    let before = [todo.to_vec(), files[1].clone()];
    let echo = |said: Vec<C>, files: [&Files; 2]| {
        let mut press = press(&rows, &[]);
        (press.said, press.files) = (read(said), files);
        let held = || echoes_held(&press, &rows, &Board::default());
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let edit = |said: C| echo(vec![said], [&before, files]);
    let line = |text: &[u8]| of(1, O::Line(text.to_vec()));
    let tag = |o: fn(Vec<u8>) -> O, t: &[u8]| of(1, o(t.to_vec()));
    let has = |o: fn(Token) -> O, t: &[u8]| of(1, o(token(t)));
    let pass = |name, why| C::Of(name, O::Pass(why, None));
    let wontdo = |text: &[u8]| of(1, O::Done(true, text.to_vec()));
    // An echo says what the line of its task holds, and whether the key
    // made it so (`(A) A started:…` before, `A id:a` after; `x E id:e` on
    // both sides); a twin warning only tells; a key written twice is the
    // first of two on the line.
    let held = [
        line(b"A id:a"),
        C::Of(id("e"), O::Done(false, b"E".to_vec())),
        pass(id("e"), Pass::AlreadyDone),
        fixed(1, Fixed::Stopped),
        has(O::Tagged, b"id:a"),
        tag(O::HasNo, b"owner:agent2"),
        tag(O::HasNo, b"owner:agent3"),
        fixed(1, Fixed::Deprioritized),
        fixed(1, Fixed::NoDueDate),
        C::IdOnLinesOf("e".into(), 2, file(Source::Todo)),
    ];
    let wrong = [
        line(b"id:a"),
        line(b"B dep:a"),
        line(b"A"),
        C::Of(id("e"), O::Done(false, b"zz".to_vec())),
        C::Of(id("e"), O::Done(true, b"E".to_vec())),
        of(1, O::Started(None)),
        pass(row(1), Pass::NotUnderway),
        tag(O::Untagged, b"id:a"),
        has(O::AlreadyHas, b"id:a"),
        first(b"id:a", None),
        tag(O::Untagged, b"dep:a"),
        fixed(1, Fixed::NoPriority),
        fixed(1, Fixed::DueCleared),
        of(1, O::Prioritized(pri(b'A'))),
        of(1, O::HasPriority(pri(b'A'))),
        pass(row(1), Pass::AlreadyDone),
        pass(id("e"), Pass::AlreadyWontdo),
        of(1, O::Pass(Pass::AlreadyDue, "2026-09-30".parse().ok())),
    ];
    assert!(held.into_iter().all(edit));
    assert!(!wrong.into_iter().any(edit));
    // An archived echo says a done line the files did not have before.
    let archived_wontdo = || vec![wontdo(b"E"), archived_to(None)];
    let archived_done = || vec![done(1, "E"), archived_to(None)];
    let fresh = [todo.to_vec(), b"x D id:a\nx F id:f".to_vec()];
    let [was, now] = [[&fresh, files], [&before, files]];
    assert!(!echo(archived_wontdo(), now));
    assert!(echo(archived_done(), was) && !echo(archived_done(), now));
    let twice = [b"A id:a id:b".to_vec(), files[1].clone()];
    let first = |t, was| echo(vec![first(t, was)], [&before, &twice]);
    assert!(first(b"id:a", None) && !first(b"id:b", None));
    assert!(first(b"id:a", Some(b"id:b")) && !first(b"id:a", Some(b"id:c")));
    a_refused_paste_names_a_clipboard_line(&rows);
}

/// A line a refused paste would have added is named by its words: the
/// line of the clipboard with them holds what it says.
fn a_refused_paste_names_a_clipboard_line(rows: &Rows) {
    let board = Board::default();
    board.set("A id:a id:b\nX id:c");
    let added = |words: &str| {
        let mut press = press(rows, &[]);
        let name =
            lsty_core::errs::Name::on_screen(Shown::Words(words.into()));
        press.said = read([C::Of(name, O::AlreadyHasId("a".into()))]);
        let held = || echoes_held(&press, rows, &board);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    assert!(added("A") && !added("X"));
}

/// A key counts the lines it changed and left, each in its state.
#[expect(clippy::too_many_lines, reason = "a table")]
fn counts_say_their_lines(files: &Files) {
    let rows = HashMap::from([(1, (0, 0))]);
    let board = Board::default();
    let todo = b"(A) A started:2026-09-29T0700Z\nB dep:a".as_slice();
    // A key that left `x E id:e` and changed the line 0 counts each on its
    // side: a reason its command gives that the line left holds, and the
    // state its command leaves (`x A`, or empty when a finish archived it)
    // where the line changed was not in it.
    // An emptied line counts only up to the done lines the key wrote with
    // its words (`archive`).
    let count_in = |(runs, said): (Command, &[C]),
                    todo: [&[u8]; 2],
                    seen,
                    archive: &[u8]| {
        let mut press = press(&rows, seen);
        press.said = read(said.to_vec());
        let [before, mut after] = todo.map(|t| [t.to_vec(), files[1].clone()]);
        after[1].extend_from_slice(archive);
        press.files = [&before, &after];
        press.runs = Some(runs);
        let held = || counts_held(&press, &board);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let count =
        |said: (Command, &[C]), todo, seen| count_in(said, todo, seen, b"");
    let did = |n, did| tasks(n, Tasks::Did(did));
    let passed = |n, why| tasks(n, Tasks::Passed(why));
    let done = &[(0, 0), (1, 1)];
    let [x, blank] = [b"x A id:a\nB".as_slice(), b"\nB"].map(|t| [todo, t]);
    let one = [did(1, Did::Done), passed(1, Pass::AlreadyDone)];
    let said = (Command::Do, one.as_slice());
    let archive = b"\nx 2026-09-29 A id:a";
    assert!(count(said, x, done) && count_in(said, blank, done, archive));
    // A line blanked with nothing written to done.txt, or with another
    // task's words written, is not done.
    assert!(!count(said, blank, done));
    assert!(!count_in(said, blank, done, b"\nx 2026-09-29 Z"));
    let wontdo = b"\nx 2026-09-29 A id:a wontdo:true";
    assert!(!count_in(said, blank, done, wontdo));
    let stop = [did(1, Did::Stopped)];
    let stop = (Command::Stop, stop.as_slice());
    assert!(
        !count(said, x, &[(0, 0), (0, 1)]) && !count(stop, blank, &[(0, 0)])
    );
    let wrong = [
        vec![did(2, Did::Done)],
        vec![passed(2, Pass::AlreadyDone)],
        vec![did(1, Did::Done), passed(1, Pass::AlreadyWontdo)],
        vec![did(1, Did::Done), passed(1, Pass::NotUnderway)],
        vec![did(1, Did::Started), passed(1, Pass::AlreadyDone)],
    ];
    assert!(!wrong.iter().any(|said| count((Command::Do, said), x, done)));
    // Each count is exact: a name covers the second task, not the count.
    let both = |said: &[C]| {
        let lines = [b"A\nB".as_slice(), b"x A\nx B"];
        count((Command::Do, said), lines, &[(0, 0), (0, 1)])
    };
    let twins = C::Twins("b".into(), 2, vec![]);
    assert!(both(&[did(2, Did::Done)]) && !both(&[did(1, Did::Done), twins]));
    // A line that became `A id:a` from `A` is in none of the states, and
    // the one due today is already due.
    let states = [
        (Command::Do, Did::Done),
        (Command::Wontdo, Did::WontDo),
        (Command::Start, Did::Started),
        (Command::Stop, Did::Stopped),
        (Command::Due, Did::DueToday),
    ];
    let a = [b"A".as_slice(), b"A id:a"];
    let wrong = |(c, d)| count((c, &[did(1, d)]), a, &[(0, 0)]);
    assert!(!states.into_iter().any(wrong));
    let due = [b"A due:2026-09-29\nB due:2026-09-30".as_slice(); 2];
    let said = [passed(1, Pass::AlreadyDue)];
    let said = (Command::Due, said.as_slice());
    assert!(count(said, due, &[(0, 1)]) && !count(said, due, &[(0, 0)]));
    done_lines_count_as_marked(count, todo);
    moves_count_every_row_they_acted_on(count);
}

/// A line of done.txt that a `do` or `wontdo` left as it was counts already
/// done when marked, archived when not, whatever its tags.
fn done_lines_count_as_marked<'a, F>(count: F, todo: &'a [u8])
where
    F: Fn((Command, &[C]), [&'a [u8]; 2], &'a [(usize, usize)]) -> bool,
{
    let finish = [
        (Command::Do, Did::Done, b"x A id:a\nB".as_slice()),
        (Command::Wontdo, Did::WontDo, b"x A id:a wontdo:true\nB"),
    ];
    let left: [(&[_], _); 3] = [
        (&[(0, 0), (1, 1)], Pass::AlreadyDone),
        (&[(0, 0), (1, 4)], Pass::Archived),
        (&[(0, 0), (1, 5)], Pass::Archived),
    ];
    let whys = [Pass::AlreadyDone, Pass::AlreadyWontdo, Pass::Archived];
    for (c, d, after) in finish {
        for (seen, right) in left {
            for why in whys {
                let said =
                    [tasks(1, Tasks::Did(d)), tasks(1, Tasks::Passed(why))];
                let held = count((c, &said), [todo, after], seen);
                assert_eq!(held, why == right, "{c:?} {seen:?} {why:?}");
            }
        }
    }
}

/// A move that wrote counts every row it acted on, twins alike: `B` and the
/// second `A` went up a line, though the last line is an `A` still; one
/// that left the lines as they were, or wrote other lines, moved none.
fn moves_count_every_row_they_acted_on<'a, F>(count: F)
where
    F: Fn((Command, &[C]), [&'a [u8]; 2], &'a [(usize, usize)]) -> bool,
{
    let moved = |n, after: &'a [u8]| {
        let said = [tasks(n, Tasks::Moved)];
        count((Command::Do, &said), [b"A\nB\nA", after], &[(0, 1), (0, 2)])
    };
    assert!(moved(2, b"B\nA\nA") && !moved(1, b"B\nA\nA"));
    assert!(!moved(2, b"A\nB\nA") && !moved(2, b"A\nC\nD"));
}

/// A clause that says `already` or `changed since` is read as one, the
/// latter with the id the clause after it did not restore, and holds when
/// its task's line is as it was, or not as the write that unlinked it left
/// it (the `dep:` tags aside); a line of the clipboard keeps what that write
/// left until the line comes back, and a paste says each dependent it did
/// not restore.
#[test]
fn a_clipboard_line_keeps_what_its_unlink_left() {
    let says = |text: Vec<C>, want: &[(Said, Option<&str>)]| {
        let said = read(text).clauses;
        let said: Vec<_> = said
            .iter()
            .map(|c| (c.kind.said(), c.of.as_deref()))
            .collect();
        assert_eq!(said, want);
    };
    let since = |n| fixed(n, Fixed::ChangedSince);
    let both = vec![
        C::Count(Count::Pasted(2, 2, 0)),
        since(1),
        C::Unrestored("b".into()),
        since(2),
        C::Unrestored("p".into()),
    ];
    let (changed, left) = ((Said::Changed, None), Said::Left);
    let (b, p) = ((left, Some("b")), (left, Some("p")));
    says(both, &[changed, b, changed, p, changed]);
    // `already` holds of a line left as it was, `left` of one changed since.
    let held = |s, at| said_held(s, at, at) && !said_held(s, true, false);
    assert!(held(Said::Already, false) && held(Said::Left, true));
    let files = |todo: &[u8]| [todo.to_vec(), Vec::new()];
    let [was, gone] = [files(b"B id:b\nH dep:b\n"), files(b"\nH\n")];
    let step = (false, ([1, 0], None), &*rows_kept((&was[0], &gone[0])));
    let cut = clip_after(Clip::default(), step, (&was, &gone), (b"B id:b", 0));
    // A paste names the dependent on its line, as a write behind the list
    // left it.
    let changed = |cut: &Clip, id, before| {
        let (mut cut, now) = (cut.clone(), files(before));
        cut.behind(&now);
        cut.of(id).any(|l| l.changed_since((0, 1)))
    };
    let outside = |before, cut: &Clip| changed(cut, Some("b"), before);
    // The line stood as the cut left it, or has a twin or a text since; no
    // line holding dependents, or none of the id said, leaves none to change
    // since.
    assert!(!outside(b"\nH\n", &cut));
    assert!(outside(b"\nH\nH\n", &cut));
    assert!(outside(b"\nH +r\n", &cut));
    let other = |id| changed(&cut, id, b"\nH +r\n");
    assert!(!other(Some("p")) && !other(None));
    assert!(!outside(b"\nH\nH\n", &Clip::default()));
    gone::unlinks_are_read(&files);
    moves_are_kept(&cut, &files);
    changes_are_said();
}

/// A paste says `changed since` of a dependent `J` moved and a priority
/// then changed, of one whose priority changed with its twins', which
/// leaves the same lines in another order, of two with one text, each given
/// a priority of its own, and of one below a line `O` added.
fn changes_are_said() {
    let five = "B id:b\nH dep:b\n(A) H\n(B) H\n(C) H\n(D) H\nX";
    for (todo, pressed, said) in [
        (
            "B id:b\nH dep:b\nX",
            &["dd", "J", "+", "p"][..],
            "2 changed",
        ),
        (five, &["dd", "5+", "p"], "1 changed"),
        (
            "B id:b\nH dep:b\nH dep:b\nX",
            &["dd", "+", "j", "+", "+", "p"],
            "1 changed since; dep:b not restored; 2 changed since",
        ),
        (
            "B id:b\nH dep:b\nX",
            &["dd", "O", "A", "<CR>", "j", "+", "p"],
            "2 changed since",
        ),
    ] {
        let mut side = Side::new(todo.as_bytes(), 0);
        for key in pressed {
            side.checked(key, &[]);
        }
        let text = side.model.message.text().unwrap_or_default();
        assert!(text.contains(said), "{pressed:?} said {text}");
    }
}

/// Each write: `+` a key, `u` an undo, `r` a redo, `U` and `R` the same
/// refused, `b` a write behind the list, and the todo file read before it
/// and written.
type Write<'a> = (u8, [&'a [u8]; 2]);

/// Whether the dependent of `cut` on the second line is changed since,
/// after `writes`.
fn changed_over(
    cut: &Clip,
    files: &impl Fn(&[u8]) -> Files,
    writes: &[Write<'_>],
) -> bool {
    use crate::history::Way;
    let (mut cut, mut stacks) = (cut.clone(), [1, 0]);
    for (key, [read, wrote]) in writes.iter().map(|(w, f)| (w, f.map(files))) {
        if *key == b'b' {
            cut.behind(&wrote);
            continue;
        }
        let [undo, redo] = stacks;
        let way;
        (stacks, way) = match key {
            b'u' => ([undo - 1, redo + 1], Some(Way::Undo)),
            b'r' => ([undo + 1, redo - 1], Some(Way::Redo)),
            b'U' => ([undo - 1, redo], Some(Way::Undo)),
            b'R' => ([undo, redo - 1], Some(Way::Redo)),
            _ => ([undo + 1, 0], None),
        };
        let moved = rows_kept((&read[0], &wrote[0]));
        for links in &mut cut.links {
            links.follow(&moved, (&read, &wrote), (stacks, way));
        }
    }
    cut.links.iter().any(|l| l.changed_since((0, 1)))
}

/// A dependent a write behind the list twinned stays changed since, even
/// once the list's own keys gave it its words back; one only the list's
/// keys changed and gave back does not, nor one whose old words a write
/// behind the list twinned, nor one the list's own keys twinned.
fn moves_are_kept(cut: &Clip, files: &impl Fn(&[u8]) -> Files) {
    let changed = |writes: &[Write<'_>]| changed_over(cut, files, writes);
    let done: [&[u8]; 2] = [b"\nH\n", b"\nx H\n"];
    assert!(!changed(&[(b'+', done), (b'+', [b"\nx H\n", b"\nH\n"])]));
    let twinned: [&[u8]; 2] = [b"\nx H\nx H\n", b"\nH\nx H\n"];
    assert!(changed(&[(b'+', done), (b'+', twinned)]));
    // A twin of a line the dependent no longer is, come and gone behind
    // the list, did not move it.
    let renamed: [&[u8]; 2] = [b"\nH\n", b"\nH2\n"];
    let twin: [&[u8]; 2] = [b"\nH2\nH\n", b"\nH2\nH\n"];
    let back: [&[u8]; 2] = [b"\nH2\n", b"\nH\n"];
    assert!(!changed(&[(b'+', renamed), (b'+', twin), (b'+', back)]));
    assert!(!changed(&[(b'+', [b"\nH\n", b"\nH\nH\n"])]));
    // A key changes the row it wrote, whatever rows it acted on (a delete
    // that unlinks the dependent), and follows the dependent where a line
    // put above it moved it.
    let below: [&[u8]; 2] = [b"\nH\n", b"\n\nH\n"];
    let ours = changed(&[(b'+', [below[0], b"\nH +r\n"])]);
    let moved = changed(&[(b'+', below), (b'+', [below[1], b"\nx\nH\n"])]);
    // What a wrong undo left is not a change of the key after it.
    let bad: [&[u8]; 2] = [b"\n(A) H\n", b"\nH +z\n"];
    let idle = (b'+', [bad[1], bad[1]]);
    let left = changed(&[(b'+', [below[0], bad[0]]), (b'u', bad), idle]);
    assert_eq!([ours, moved, left], [true, false, false]);
    steps_are_kept(&changed);
}

/// An undo or a redo gives the dependent its line at that step; one the
/// list refused, which wrote nothing, drops the step it popped. An undo
/// below the cut moves and changes it as a key does.
fn steps_are_kept(changed: &impl Fn(&[Write<'_>]) -> bool) {
    let [a, b]: [&[u8]; 2] = [b"\n(A) H\n", b"\n(B) H\n"];
    let raised = [(b'+', [&b"\nH\n"[..], a]), (b'+', [a, b])];
    assert!(changed(&[raised[0], raised[1], (b'u', [b, a])]));
    let h: &[u8] = b"\nH\n";
    let again = [(b'u', [b, a]), (b'u', [a, h]), (b'r', [h, a])];
    assert!(changed(&[&raised[..], &again].concat()));
    // A refused undo keeps the line the key raised; a refused redo drops
    // the step it popped, and the next redo takes the one under it.
    assert!(changed(&[raised[0], (b'U', [a, a])]));
    let other = (b'+', [a, a]);
    let [raise_b, back_b] = [(b'+', [a, b]), (b'u', [b, a])];
    let undone = [(b'u', [a, a]), (b'R', [a, a]), (b'r', [a, b])];
    assert!(changed(
        &[&[raised[0], other, raise_b, back_b][..], &undone].concat()
    ));
    // A write behind the list that types its words on the row of its line
    // out leaves it out: the undo gives it back on the line it wrote.
    let typed = [
        (b'+', [h, b"\n\n"]),
        (b'b', [h, h]),
        (b'u', [h, b"\nH\nH\n"]),
        (b'+', [b"\nH\nH\n", b"\nH +r\nH\n"]),
    ];
    assert!(!changed(&typed));
    // Below the cut, and refused there: the redo takes the raise.
    assert!(changed(&[(b'u', [h, b"\nH +r\n"])]));
    assert!(changed(&[
        raised[0],
        (b'u', [a, h]),
        (b'U', [h, h]),
        (b'r', [h, a])
    ]));
}

/// A paste says each dependent it did not put back by its id: one the
/// lines hold other than as the cut left it.
fn pastes_say_unrestored(cut: &Clip, files: &impl Fn(&[u8]) -> Files) {
    let missing = |said: &[C], before: &[u8]| {
        let moved = C::Count(Count::Pasted(1, 1, 0));
        let said = [&[moved], said].concat();
        unrestored(cut, &read(said), &files(before)).len()
    };
    let told = [fixed(1, Fixed::ChangedSince), C::Unrestored("b".into())];
    assert_eq!(missing(&[], b"H"), 0);
    assert_eq!(missing(&[], b"H +r"), 1);
    // an id the clipboard holds no dependent of is a lie
    let p = [C::Unrestored("p".into())];
    assert!(catch_unwind(AssertUnwindSafe(|| missing(&p, b"H +r"))).is_err());
    assert_eq!(missing(&told, b"H +r"), 0);
    assert_eq!(missing(&[C::DependentGone("b".into())], b"A"), 0);
    // gone, it is said; waiting for the id again, it is not
    assert_eq!(missing(&[], b" "), 1);
    assert_eq!(missing(&[C::DependentGone("b".into())], b" "), 0);
    assert_eq!(missing(&[], b"H +r dep:b"), 0);
    gone::pastes_say_gone(cut, files);
    pastes_relink(cut, files);
    gone::pastes_link_to_tasks(cut, files);
    loops_said_are_read(files);
}

/// A paste puts each dependent it found as the cut left it back on an id it
/// added, the line's own or its copy's, unless it says why not; every
/// `dep:` it gives names an id a task holds, and it takes none off.
fn pastes_relink(cut: &Clip, files: &impl Fn(&[u8]) -> Files) {
    // what the paste says, the todo file before and after it, the ids owed
    type Owed<'a> = (&'a [C], [&'a [u8]; 2], &'a str);
    let short = |cut, said: &[C], [before, wrote]: [&[u8]; 2]| {
        let [before, wrote] = [before, wrote].map(files);
        // each row stays where it was; the paste ends the file
        let moved: Vec<_> = (0..=before[0].len()).map(Some).collect();
        let said = [&[C::Count(Count::Pasted(1, 1, 0))], said].concat();
        let short = unrelinked(cut, &read(said), (&before, &wrote), &moved);
        let short = short.iter().map(|id| String::from_utf8_lossy(id));
        short.collect::<Vec<_>>().join(" ")
    };
    let copied: &[u8] = b"H\nB id:b";
    let told = [C::Unrestored("b".into())];
    // a write behind the list twinned the dependent, then took the twin
    let mut twinned = cut.clone();
    for write in [&b"H\nH"[..], b"H"] {
        twinned.behind(&files(write));
    }
    let rows: [Owed<'_>; 9] = [
        (&[], [b"H", b"H dep:b\nB id:b"], ""),
        (&[], [copied, b"H dep:t1\nB id:b\nB id:t1"], ""),
        // left on the copied id, or on one no task holds
        (&[], [copied, b"H dep:b\nB id:b\nB id:t1"], "b"),
        (&[], [copied, b"H dep:t9\nB id:b\nB id:t1"], "b t9"),
        (&[], [b"H", b"H\nB id:b"], "b"),
        // one no write behind the list may have moved, though told
        (&told, [b"H", b"H\nB id:b"], "b"),
        // changed since: nothing is owed
        (&[], [b"H +r", b"H +r\nB id:b"], ""),
        (&[], [b"H\nK dep:z", b"H dep:b\nK dep:z dep:b\nB id:b"], ""),
        // a link the line had, made one on an id no task holds
        (&[], [b"H\nK dep:z", b"H dep:b\nK dep:y\nB id:b"], "y z"),
    ];
    for (said, files, want) in rows {
        let wrote = String::from_utf8_lossy(files[1]);
        assert_eq!(short(cut, said, files), want, "{wrote}");
    }
    // one a write behind the list may not have kept, once told
    for (said, want) in [(&told[..], ""), (&[], "b")] {
        assert_eq!(short(&twinned, said, [b"H", b"H\nB id:b"]), want);
    }
    // an undo that gives it back on row 1 and turns the line it puts on
    // row 0 to its text: it is owed on row 1 only
    let blanked = gone::blanked(cut, files);
    let swapped = [Some(1), Some(0)];
    let back = (b" \nH x".as_slice(), b"H\nH".as_slice());
    let twin = gone::given_back(&blanked, files, back, &swapped);
    for (wrote, want) in
        [(b"H\nH dep:b\nB id:b", ""), (b"H dep:b\nH\nB id:b", "b")]
    {
        assert_eq!(short(&twin, &[], [b"H\nH", wrote]), want);
    }
}

/// A loop said holds when the key brought
/// in a link of it: a `dep:` gained, a line reopened, or a link of an id
/// that had a twin before.
fn loops_said_are_read(files: &impl Fn(&[u8]) -> Files) {
    // before, after, the paths said, whether they are what the key says
    type Said<'a> = (&'a [u8], &'a [u8], Vec<Vec<(usize, usize)>>, bool);
    // a prerequisite in done.txt blocks none, `x` or not
    let blocked =
        |done: &[u8]| blocked_at(&[b"H dep:o".into(), done.into()], (0, 0));
    assert!(!blocked(b" id:o"));
    assert!(blocked_at(&files(b"H dep:o\nO id:o"), (0, 0)));
    let rows = HashMap::new();
    let said = |before: &[u8], after: &[u8], paths: &[Vec<(usize, usize)>]| {
        let [before, after] = [before, after].map(files);
        let mut press = press(&rows, &[]);
        press.files = [&before, &after];
        let held = || loops_said(&press, paths);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let ab = || vec![vec![(0, 0), (0, 1), (0, 0)]];
    let looped: &[u8] = b"A id:a dep:b\nB id:b dep:a";
    // A twin the key brought back: the files tell neither from the other.
    let twins: &[u8] = b"A id:a dep:a\nA id:a dep:a";
    let stale: &[u8] = b"A id:a dep:b dep:c\nB id:b dep:a\nC id:c";
    // A `dep:` on twins links to the first: an id typed on the dependent
    // closes a loop through it, which the key says.
    let twinned: &[u8] = b"A id:t dep:f\nB id:t\nX dep:t";
    let typed: &[u8] = b"A id:t dep:f\nB id:t\nX dep:t id:f";
    let rows: [Said<'_>; 8] = [
        (b"A id:a\nB id:b dep:a", looped, ab(), true),
        (b"A id:a dep:b\nx B id:b dep:a", looped, ab(), true),
        (b"A id:a dep:b\nB id:b dep:a\nB id:b", looped, ab(), true),
        (b"A id:a", b"A id:a dep:a", vec![vec![(0, 0); 2]], true),
        (b"A id:a dep:a", twins, vec![vec![(0, 0); 2]], true),
        (looped, stale, ab(), false),
        (twinned, typed, vec![vec![(0, 0), (0, 2), (0, 0)]], true),
        (twinned, typed, vec![], false),
    ];
    for (before, after, paths, want) in rows {
        let got = said(before, after, &paths);
        assert_eq!(got, want, "{}", String::from_utf8_lossy(after));
    }
}

/// A prompt counts the lines it changed, left and moved, exactly (a line
/// whose text changed did not move), of the two it acted on; a yank counts
/// the lines on the clipboard, and a paste that joined another program's
/// lines into one task says how many (its undo says it again), one of what
/// the list copied never.
fn a_prompt_a_move_and_a_yank_count_what_they_did() {
    let rows = HashMap::new();
    let (board, copied) = (Board::default(), Board::default());
    board.set("A\r\nB\n");
    // The list writes what it copies, and the terminal takes it.
    let yank = b"A\nB".to_vec();
    copied.write(&yank).unwrap_or_else(|e| panic!("{e}"));
    copied.take(&[Cmd::Copy(yank)]);
    let changed = |n, c| tasks(n, Tasks::Changed(c));
    let moved = |n| vec![tasks(n, Tasks::Moved)];
    let yanked = |n| vec![C::Count(Count::Yanked(n))];
    let pasted = |n, joined| vec![C::Count(Count::Pasted(n, 0, joined))];
    let twins = C::Twins("b".into(), 2, vec![]);
    let counts = vec![
        (vec![changed(1, true), changed(1, false)], "X\nB", true),
        (vec![changed(2, true)], "X\nY", true),
        (vec![changed(2, false)], "X\nY", false),
        (moved(2), "B\nA", true),
        (moved(2), "A\nB", false),
        (moved(2), "X\nY", false),
        ([moved(1), vec![twins]].concat(), "B\nA", false),
        (yanked(2), "A\nB", true),
        (yanked(1), "A\nB", false),
        (yanked(3), "A\nB", false),
        (pasted(1, 2), "A\nB\nA B", true),
        (pasted(1, 3), "A\nB\nA B", false),
        (pasted(1, 0), "A\nB\nA B", false),
    ];
    let taken = vec![
        (pasted(2, 0), "A\nB\nA\nB", true),
        (pasted(1, 2), "A\nB\nA B", false),
    ];
    let before = [b"A\nB".to_vec(), Vec::new()];
    let boards = [&board, &copied];
    for (board, counts) in boards.into_iter().zip([counts, taken]) {
        for (said, after, holds) in counts {
            let mut press = press(&rows, &[(0, 0), (0, 1)]);
            press.said = read(said.clone());
            let after = [after.as_bytes().to_vec(), Vec::new()];
            press.files = [&before, &after];
            let held = || counts_held(&press, board);
            let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
            assert_eq!(held, holds, "{said:?} on {after:?}");
        }
    }
    // An undo says again what the paste said, whatever the clipboard holds.
    let mut press = press(&rows, &[(0, 0), (0, 1)]);
    press.said = read(again(Way::Undo, pasted(1, 3)));
    press.aim = Some(Action::Undo);
    let pasted = [b"A\nB\nA B".to_vec(), Vec::new()];
    press.files = [&pasted, &before];
    counts_held(&press, &board);
}

/// A paste moves the lines of what the list copied whose task no file
/// holds, of twins the first: `a`'s id is on a done line.
fn a_paste_counts_the_lines_it_moved() {
    let copied = Board::default();
    let yank = b"a id:1\nb\nb".to_vec();
    copied.write(&yank).unwrap_or_else(|e| panic!("{e}"));
    copied.take(&[Cmd::Copy(yank)]);
    let before = [Vec::new(), b"x a id:1".to_vec()];
    let after = [b"a id:2\nb\nb id:3".to_vec(), before[1].clone()];
    for (moved, holds) in [(1, true), (2, false), (0, false)] {
        let rows = HashMap::new();
        let mut press = press(&rows, &[]);
        press.said = read(vec![C::Count(Count::Pasted(3, moved, 0))]);
        press.files = [&before, &after];
        let held = || counts_held(&press, &copied);
        let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
        assert_eq!(held, holds, "{moved} moved");
    }
}

/// The todo files a step gives back, its undo found and wrote; the same of
/// the done files; whether the undo made no id shared.
type Shared = ([&'static [u8]; 3], [&'static [u8]; 3], bool);

/// An undo or a redo over another writer's edit makes no id shared that the
/// files its step gives back held on one line at most, in either file; a
/// `dep:` given back, or an id shared before the step, is none.
#[test]
fn an_undo_makes_no_id_shared_its_step_held_once() {
    let rows: [Shared; 6] = [
        // the holder another writer copied, put back beside it
        ([b"A id:q", b"B id:q", b"A id:q\nB id:q"], [b""; 3], false),
        // into the done file, where the copy went
        (
            [b"A id:q", b"", b"A id:q"],
            [b"", b"x B id:q", b"x B id:q"],
            false,
        ),
        // shared before the step
        (
            [b"A id:q\nB id:q", b"B id:q", b"A id:q\nB id:q"],
            [b""; 3],
            true,
        ),
        // a `dep:` given back
        (
            [b"A id:q\nB dep:q", b"A id:q", b"A id:q\nB dep:q"],
            [b""; 3],
            true,
        ),
        // on one line still
        ([b"A id:q", b"B", b"A id:q\nB"], [b""; 3], true),
        // the copy was there when the undo found the files
        (
            [b"A id:q", b"A id:q\nB id:q", b"A id:q\nB id:q"],
            [b""; 3],
            true,
        ),
    ];
    for (todo, done, holds) in rows {
        let [back, now, wrote] =
            [0, 1, 2].map(|i| [todo[i].to_vec(), done[i].to_vec()]);
        let held = none_made_shared(&back, &now, &wrote);
        assert_eq!(held, holds, "{todo:?} {done:?}");
    }
}

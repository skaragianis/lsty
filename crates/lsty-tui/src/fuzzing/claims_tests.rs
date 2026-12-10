//! The checks of the `hints` property: what a note of a claim says of the
//! lines it names.

use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
};

use lsty_core::dates::Date;

use super::*;
use crate::{
    fuzzing::{
        At, Echo, Link, Said, Same, Side, line_named, named_places, shown,
        waits::{blocked_at, closes, loops_said},
    },
    history::{Again, Way},
    msg::Cmd,
    test_util::{Board, keys},
};

/// Files that hold nothing.
static NONE: Files = [Vec::new(), Vec::new()];

const CLAIM: &str = "G started:2026-09-29T0700Z owner:agent2";
const TWO: &str = "G started:2026-09-29T0700Z owner:agent2 owner:agent3";

/// A press that read the row 1 on the line 0 and acted on `seen`, of
/// files no one changed behind the list.
fn press<'a>(rows: &'a Rows, seen: &'a [(usize, usize)]) -> Press<'a> {
    Press {
        said: Message::of(""),
        was: rows,
        listed: &NONE,
        closed: None,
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
        moved: &[],
    }
}

/// The lines a key acted on, and whether it was an undo or a redo.
type Acted<'a> = (&'a [(usize, usize)], Option<Action>);

/// The note of a claim on line 0, as the check reads it against the files
/// before and after the write: true of the lines it names, and of a task
/// the key acted on (`seen`), or an undo or a redo (`way`) wrote.
fn says(
    side: &Side,
    (note, yours): (&str, bool),
    files: (&Files, &Files),
    (seen, way): Acted<'_>,
) -> bool {
    let rows = HashMap::from([(1, (0, 0))]);
    let mut press = press(&rows, seen);
    (press.listed, press.aim) = (files.0, way);
    let body = Message::of(note);
    let (Some(name), Kind::Claim { how, holder }) =
        (&body.clauses[0].name, &body.clauses[0].kind)
    else {
        panic!("{note} is no note of a claim");
    };
    let mut claim =
        Claim::of(&press, (&rows, files), &body, (name, *how, holder));
    claim.yours = yours;
    Side::claim_held(&press, files, &claim)
        && side.claim_acted(&press, files, &claim)
}

const IS: &str = "1 is claimed by agent2";
const WAS: &str = "1 was claimed by agent2";

/// A note, whether `now yours` follows it, the line before, the line
/// after, and whether the note is true of them.
type Row = (&'static str, bool, &'static str, &'static str, bool);

/// A note of a claim is true of the lines the write left: kept only
/// when `started:` and the first `owner:` are, ended only when the line
/// before held the claim and the line after does not.
const ROWS: [Row; 20] = [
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
];

type Cut = (&'static str, Option<&'static str>, bool);

/// A line, the owner a clause names, and whether the line is `G` with the
/// claim tags dropped and was started by that owner (none: not started).
const CUTS: [Cut; 9] = [
    (CLAIM, Some("agent2"), true),
    (CLAIM, None, false),
    (CLAIM, Some("agent3"), false),
    (TWO, Some("agent2, agent3"), true),
    (TWO, Some("agent2"), false),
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
        let got = says(&side, (note, yours), files, (&[(0, 0)], None));
        assert_eq!(got, want, "{note} {yours}: {before} -> {after}");
    }
    // A note that names its task by its `id:` is read where each set of files
    // holds it, which differ when the key moved it to the done file.
    let before = [format!("{CLAIM} id:g\nB").into_bytes(), Vec::new()];
    let done = "x G started:2026-09-29T0700Z owner:agent3 id:g";
    let after = [b"B".to_vec(), done.as_bytes().to_vec()];
    let at = |seen| {
        let note = "id:g was claimed by agent2";
        says(&side, (note, false), (&before, &after), (seen, None))
    };
    assert!(at(&[(0, 0)]) && !at(&[(0, 1)]) && !at(&[]));
    // An undo or a redo acted on a task whose line it wrote.
    let redo = |after: &str| {
        let files = (&files(CLAIM), &files(after));
        says(&side, (IS, false), files, (&[], Some(Action::Redo)))
    };
    assert!(redo(&format!("{CLAIM} +p")) && !redo(CLAIM));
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
    for (line, want) in backs {
        let held = Held::of(line.as_bytes());
        assert_eq!(back_to(&held), want, "{line}");
    }
}

/// A task said reopened is the same one, open; an undo puts it back done.
#[test]
fn a_task_back_from_the_done_file_is_open() {
    let (done, twice) = ("x 2026-09-01 H", "x 2026-09-01 x H");
    let undone = "undid: 3 reopened as 1";
    let went = [
        ("3 reopened as 1", false, done, "H", true),
        ("3 reopened as 1", false, twice, "2026-09-01 x H", true),
        ("3 reopened as 1", false, twice, "2026-09-01 x J", false),
        ("3 reopened as 1", false, twice, twice, false),
        ("3 reopened as 1", false, "H", "H", false),
        (undone, true, "H", done, true),
        (undone, true, twice, twice, false),
        (undone, true, "H", "H", false),
    ];
    for (note, undo, was, now, want) in went {
        let said = Message::of(note);
        let m = said.moves().next().unwrap();
        let (from, to) = (Name::Row(3), Name::Row(1));
        assert_eq!((&m.from, &m.to), (&from, &to), "{note}");
        assert!(!m.shifts(&from), "{note}");
        let (was, now) = (Some(was.as_bytes()), Some(now.as_bytes()));
        let held =
            crate::fuzzing::held_as(m.via == Via::Reopened, undo, was, now);
        assert_eq!(held, want, "{note}: {was:?} -> {now:?}");
    }
}

/// A paste's count reads its tail into its own value.
fn pastes_are_read() {
    let pasted = |s| Message::of(s).clauses.swap_remove(0).kind;
    let count =
        |n, moved, joined| Kind::Count(n, Count::Pasted { moved, joined });
    assert_eq!(
        pasted("pasted 1 task (joined from 3 lines)"),
        count(1, 0, 3)
    );
    assert_eq!(pasted("pasted 3 tasks (2 tasks moved)"), count(3, 2, 0));
    assert_eq!(pasted("moved 2 tasks"), count(2, 2, 0));
}

/// A task given an id (`1 is id:b`) has its first `id:` replaced by it,
/// or it appended; a line with no creation date may gain its done date,
/// or else today's, in front. Nothing else of the line changes.
fn ids_are_given_as_put_id_gives_them() {
    let key = |said| {
        let kind = Message::of(said).clauses.swap_remove(0).kind;
        let Kind::Echo(Echo::Tag { key, .. }) = kind else {
            panic!("{kind:?}")
        };
        key
    };
    assert_eq!([key("1 is id:b"), key("1 due 2026-10-01")], ["id", "due"]);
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
        let same = Same::Id("id:b".into(), today);
        assert_eq!(same.holds(now.as_bytes(), was.as_bytes()), want, "{now}");
    }
}

/// A dependent stopped is its line without the claim tags, and its clause
/// names the owner of the line when it was started, none when it was not.
#[test]
fn a_stopped_clause_names_the_claim_the_line_held() {
    for (was, holder, want) in CUTS {
        let cut = claim_cut(holder, b"G", was.as_bytes());
        assert_eq!(cut, want, "{holder:?}: {was}");
    }
    waits_name_their_tasks();
    // A stopped task named by its `id:` is the line that holds it, the todo
    // file's first; an id two lines of a file hold names no task.
    let files = [
        b"A id:a\nB dep:a\nC id:c\nF id:f".to_vec(),
        b"x D id:a\nx E id:e\nx F id:f\nx G id:f".to_vec(),
    ];
    let rows = HashMap::from([(1, (0, 0))]);
    let lines = [
        Name::Id("a".into()),
        Name::Id("c".into()),
        Name::Id("e".into()),
        Name::Row(1),
    ]
    .map(|n| line_named(&n, &rows, &files, ""));
    assert_eq!(lines, [(0, 0), (0, 2), (1, 1), (0, 0)]);
    let id = Name::Id("f".into());
    let twins = catch_unwind(|| line_named(&id, &rows, &files, ""));
    // A count of tasks said in words no check knows stops the run, and so
    // do a file archived to that is not done.txt, words after it, or a
    // holder left open.
    let said = [
        "2 tasks zz",
        "archived to a.txt",
        "archived to done.txt zz",
        "2 stopped: waits for 1 (was claimed by a",
        // a paste says each tail only where it can hold
        "pasted 1 task (1 task moved)",
        "pasted 2 tasks (2 tasks moved)",
        "pasted 2 tasks (joined from 2 lines)",
        "pasted 1 task (joined from 1 lines)",
    ];
    assert!(twins.is_err());
    assert!(
        said.into_iter()
            .all(|s| catch_unwind(|| Message::of(s)).is_err())
    );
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
    let shown = closed(&side.model, None);
    assert_eq!(shown.as_deref(), Some("1"));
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
    assert!(closed(&side.model, None).is_none());
    // A move acts on the cursor task alone, whatever count is typed.
    assert_eq!(closed(&side.model, Some(Action::MoveTaskUp)), shown);
    assert_eq!(closed(&side.model, Some(Action::Repeat)), shown);
    let closed = |name: Option<String>| {
        let mut press = press(&rows, &[]);
        press.closed = name;
        press.said = Message::of("1 is done — x reopens it");
        let held = || echoes_held(&press, &rows);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    assert!(closed(shown) && !closed(Some("2".to_owned())) && !closed(None));
    // The refusal is of the range the `:` line ran with, a recalled one
    // with no selection on too.
    let refused = |ranged, selected| {
        let mut press = press(&rows, &[]);
        press.said = Message::of("sort takes no selected tasks");
        (press.ranged, press.selected) = (ranged, selected);
        let held = || echoes_held(&press, &rows);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    assert!(refused(true, false) && !refused(false, true));
}

/// A press says only what it did: of the rows it names, of the copies of a
/// move it finished, in its counts.
#[test]
fn a_press_says_only_what_it_did() {
    undos_count_what_their_key_did();
    places_say_what_their_clause_does();
    lost_rows_are_read_against_the_list();
    finished_moves_leave_one_copy_of_each_id();
    a_prompt_a_move_and_a_yank_count_what_they_did();
}

/// A key's message and the words of each task it names by its line, an
/// undo's or a redo's and its words, the stacks after it, and whether it
/// says the key again.
type Retold = (&'static str, Texts, &'static str, Texts, Stacks);
type Texts = &'static [&'static str];
type Stacks = ([usize; 2], bool);

const COUNTED: &str = "2 tasks done; 1 task already done";

/// An undo or a redo says what its key did: the tasks it counted, by count
/// or by each task's line, but no task it passed over; else each task it
/// named, by its words, with what it said of it. Each press leaves the
/// stacks as they hold the steps.
const RETOLD: [Retold; 32] = [
    (COUNTED, &[], "undid: 2 tasks done", &[], ([0, 1], true)),
    // A redo names each task the count did, and where it archived it to,
    // once a task; a key that named its task said that already.
    (
        COUNTED,
        &[],
        "redid: 1 done: A; archived to done.txt as 4; 2 done: B",
        &["A", "B"],
        ([1, 0], true),
    ),
    (
        COUNTED,
        &[],
        "redid: 1 done: A; archived to done.txt as 4; 2 done: B; archived \
         to done.txt as 5; archived to done.txt as 6",
        &["A", "B"],
        ([1, 0], false),
    ),
    (
        "1 done: A",
        &["A"],
        "redid: 1 done: A; archived to done.txt as 4",
        &["A"],
        ([1, 0], false),
    ),
    (
        COUNTED,
        &[],
        "undid: 1 done: A; 2 done: B",
        &["A", "B"],
        ([0, 1], true),
    ),
    (
        COUNTED,
        &[],
        "undid: 2 tasks done; 1 is claimed by agent2",
        &[],
        ([0, 1], false),
    ),
    (
        COUNTED,
        &[],
        "undid: 1 done: A; 2 won't do: B",
        &["A", "B"],
        ([0, 1], false),
    ),
    (COUNTED, &[], "undid: ", &[], ([0, 1], false)),
    (COUNTED, &[], "undid: 1 task done", &[], ([0, 1], false)),
    (COUNTED, &[], "undid: 1 done: A", &["A"], ([0, 1], false)),
    (
        COUNTED,
        &[],
        "undid: 2 tasks done; 1 task already done",
        &[],
        ([0, 1], false),
    ),
    (COUNTED, &[], "undid: 2 tasks done", &[], ([1, 1], false)),
    (COUNTED, &[], "1 task done", &[], ([2, 0], true)),
    (
        "1 deleted",
        &["A"],
        "undid: 2 deleted",
        &["A"],
        ([0, 1], true),
    ),
    (
        "1 deleted",
        &["A"],
        "undid: 2 deleted",
        &["B"],
        ([0, 1], false),
    ),
    (
        "1 deleted",
        &["A"],
        "undid: 2 done: A",
        &["A"],
        ([0, 1], false),
    ),
    ("1 deleted", &["A"], "undid: ", &[], ([0, 1], false)),
    (
        "1 deleted; 2 deleted",
        &["A", "B"],
        "undid: 1 deleted",
        &["A"],
        ([0, 1], false),
    ),
    (
        "1 deleted; 2 deleted",
        &["A", "B"],
        "undid: 3 deleted; 1 deleted",
        &["B", "A"],
        ([0, 1], false),
    ),
    (
        "1 deleted; 1 was claimed by agent2; relinked 2",
        &["A"],
        "redid: 1 deleted; 1 was claimed by agent2",
        &["A"],
        ([1, 0], false),
    ),
    (
        "1 deleted; relinked 2, 3",
        &["A", "B", "CD"],
        "redid: 1 deleted; relinked 2, 3",
        &["A", "BC", "D"],
        ([1, 0], false),
    ),
    (
        "1 prioritized (A)",
        &["A"],
        "undid: 1 prioritized (B)",
        &["A"],
        ([0, 1], false),
    ),
    (
        "2 no longer waits for 1",
        &["B"],
        "redid: 2 now waits for 1",
        &["B"],
        ([1, 0], false),
    ),
    (
        "1 done: A; archived to done.txt as 1",
        &["A"],
        "undid: 1 done: A; archived to done.txt as 1",
        &["A"],
        ([0, 1], false),
    ),
    (
        "3 tasks changed",
        &[],
        "undid: 1 deleted; 2 deleted; 3 deleted",
        &["A", "B", "C"],
        ([0, 1], false),
    ),
    (
        "1 started; 2 was claimed by agent2; now yours",
        &["A", "G"],
        "undid: 1 started",
        &["A"],
        ([0, 1], false),
    ),
    (
        "1 task done; id:b is on 2 lines",
        &[],
        "undid: 1 deleted",
        &["A"],
        ([0, 1], false),
    ),
    (
        "1 task done; id:b is on 2 lines",
        &[],
        "undid: 1 done: A",
        &["A"],
        ([0, 1], true),
    ),
    (
        "2 tasks done; 1 task started",
        &[],
        "undid: 1 done: A; 2 done: B; 3 done: C",
        &["A", "B", "C"],
        ([0, 1], false),
    ),
    // a paste's words on the dependents it did not put back are no step's
    (
        "moved 1 task; 1 changed since; dep:b not restored",
        &["H"],
        "undid: moved 1 task",
        &[],
        ([0, 1], true),
    ),
    (
        "moved 1 task; 2: dep:b would close a cycle; not restored",
        &["H"],
        "redid: moved 1 task",
        &[],
        ([1, 0], true),
    ),
    (
        "moved 1 task; 1 changed since; dep:b not restored",
        &["H"],
        "undid: moved 1 task; 1 changed since",
        &["H"],
        ([0, 1], false),
    ),
];

/// The clauses `press` says, each task named by the next of `words`.
fn heads(press: &Press<'_>, words: Texts) -> [Vec<Head>; 2] {
    let mut words = words.iter().map(|w| w.as_bytes().to_vec());
    let undo = press.aim == Some(Action::Undo);
    heads_of(&press.said, undo, |_, _| words.next().unwrap_or_default())
}

fn undos_count_what_their_key_did() {
    let rows = HashMap::new();
    for (key, named, said, words, (stacks, holds)) in RETOLD {
        let mut steps = Steps::default();
        let mut press = press(&rows, &[]);
        press.said = Message::of(key);
        steps.follow(&press, [1, 0], || heads(&press, named));
        press.said = Message::of(said);
        // A redo takes the step an undo put on its stack.
        let redo = said.starts_with("redid: ");
        if redo {
            steps.0.swap(0, 1);
        }
        let way = if redo { Action::Redo } else { Action::Undo };
        press.aim = press.said.undone.then_some(way);
        let follow = || steps.follow(&press, stacks, || heads(&press, words));
        let held = catch_unwind(AssertUnwindSafe(follow)).is_ok();
        assert_eq!(held, holds, "{key} {said} {stacks:?}");
    }
}

/// A message, the file before its key, the lines the key acted on, and
/// whether the message holds of them.
type Seen = (&'static str, &'static [u8], &'static [(usize, usize)], bool);

/// The todo file before a finish, the copies the done file held before and
/// holds after, the lines acted on, and whether the finish holds.
type Finish = (&'static [u8], usize, &'static [(usize, usize)], usize, bool);

/// A clause names its own row, and says whether it changed it, found it
/// already so, or left it (`changed since`), besides the rows it moves to.
fn places_say_what_their_clause_does() {
    let rows = [
        (
            "1 is already done",
            [(1, Said::Already, At::After)].to_vec(),
        ),
        ("2 changed since", [(2, Said::Left, At::After)].to_vec()),
        (
            "2 has no owner:agent2",
            [(2, Said::Already, At::After)].to_vec(),
        ),
        ("2 is archived", [(2, Said::Already, At::After)].to_vec()),
        ("2 A already B", [(2, Said::Changed, At::After)].to_vec()),
        (
            "3 moved to 1",
            [
                (1, Said::Changed, At::Placed),
                (3, Said::Changed, At::Before),
            ]
            .to_vec(),
        ),
    ];
    for (said, want) in rows {
        let body = Message::of(said);
        let places = named_places(&body, false).into_iter();
        let places = places.map(|(n, c, at)| (n, c.kind.said(), at));
        assert!(places.eq(want), "{said}");
    }
    places_hold_of_their_rows();
}

/// Each clause says what it does to the check of a press on the lines `seen`
/// of a file that is `A\nB` now and was `before`: a row the key did not act
/// on is refused when its clause says the key left the task as it was, and a
/// row it changed is a line that changed; a key that wrote nothing changed or
/// left none.
fn places_hold_of_their_rows() {
    let (first, second, same) = (b"X\nB", b"A\nX", b"A\nB");
    let rows: [Seen; 11] = [
        ("1 is already done", second, &[(0, 1)], false),
        ("1 is already done", second, &[(0, 0)], true),
        ("1 zz", second, &[], false),
        ("1 zz", first, &[], true),
        ("1 deleted", same, &[], false),
        ("1 changed since", same, &[(0, 1)], false),
        (
            "1 changed since; dep:b not restored",
            second,
            &[(0, 1)],
            true,
        ),
        ("1 deleted", first, &[(0, 1)], false),
        ("1 deleted", first, &[(0, 0)], true),
        ("1 deleted", first, &[], false),
        ("1 is already done", same, &[], false),
    ];
    let mut side = Side::new(b"A\nB", 9);
    // A cut unlinked `Z` from `b`, and a write behind the list made it
    // row 1, `A`.
    let (cut, unlinked) = (
        [b"B id:b\nZ dep:b\nX".to_vec(), vec![]],
        [b"Z\nX".to_vec(), vec![]],
    );
    let step = (false, [1, 0], &[None, Some(0), Some(1)][..]);
    let clip =
        clip_after(side.clip.clone(), step, (&cut, &unlinked), (b"B id:b", 0));
    let was = shown(&side.model);
    for (said, before, seen, holds) in rows {
        let before = [before.to_vec(), side.files()[1].clone()];
        side.clip = clip.clone();
        side.clip.behind(&before);
        let mut press = press(&was, seen);
        let moved = rows_kept((&before, &side.files()));
        (press.said, press.listed, press.moved) =
            (Message::of(said), &before, &moved);
        let named = || side.named(&press, &before);
        let held = catch_unwind(AssertUnwindSafe(named)).is_ok();
        assert_eq!(held, holds, "{said} on {seen:?}");
    }
}

/// A message of a delete, where each line went, the files before and after
/// the key, and whether the message holds.
type Lost = (
    &'static str,
    Vec<Vec<usize>>,
    &'static [u8],
    &'static [u8],
    bool,
);

/// A row whose line another writer changed, twinned or took while the list
/// had not read it is read against the list (`A\nB`): a line with its words
/// that the key wrote, and the claim it held there.
fn lost_rows_are_read_against_the_list() {
    let gone = "1 deleted";
    let claimed = "1 deleted; 1 was claimed by agent2";
    let lost: [Lost; 4] = [
        (gone, vec![vec![], vec![1]], b"A\nB", b"A\nB", false),
        (gone, vec![vec![], vec![2]], b"A\nA\nB", b"A\nB", true),
        (gone, vec![vec![], vec![1]], b"A +r\nB", b"B", false),
        (claimed, vec![vec![], vec![2]], b"A\nA\nB", b"A\nB", false),
    ];
    let mut side = Side::new(b"A\nB", 9);
    let (was, listed) = (shown(&side.model), side.files());
    for (said, moved, before, after, holds) in lost {
        side.moved = Some(moved);
        std::fs::write(side.dir.path().join("todo.txt"), after).unwrap();
        let mut press = press(&was, &[]);
        (press.said, press.rows) = (Message::of(said), &[(0, 0)]);
        press.listed = &listed;
        let before = [before.to_vec(), listed[1].clone()];
        let named = || side.named(&press, &before);
        let held = catch_unwind(AssertUnwindSafe(named)).is_ok();
        assert_eq!(held, holds, "{before:?} -> {after:?}");
    }
}

/// A key that finishes an interrupted move writes, and leaves no more done
/// lines with its id than it acted on, or than the done file held before,
/// or one: the todo file before the key, the copies the done file held
/// before and holds after, the lines acted on.
fn finished_moves_leave_one_copy_of_each_id() {
    let side = Side::new(b"A", 9);
    let copies = |n: usize| b"x 2026-09-01 Kept id:o\n".repeat(n);
    let rows: [Finish; 6] = [
        (b"B", 2, &[], 2, true),
        (b"A", 1, &[], 1, false),
        (b"A", 0, &[], 2, false),
        (b"A id:o\nB id:o", 0, &[(0, 0), (0, 1)], 2, true),
        (b"A id:o\nB", 0, &[(0, 0), (0, 1)], 2, false),
        (b"A", 0, &[], 1, true),
    ];
    let shown = HashMap::new();
    for (todo, was, seen, now, holds) in rows {
        let mut press = press(&shown, seen);
        press.said = Message::of("finished an interrupted move of id:o");
        std::fs::write(side.dir.path().join("done.txt"), copies(now)).unwrap();
        let before = [todo.to_vec(), copies(was)];
        let finish = || side.finished(&press, &before);
        let held = catch_unwind(AssertUnwindSafe(finish)).is_ok();
        assert_eq!(held, holds, "{todo:?} {was} {seen:?} {now}");
    }
    // The copy a finish wrote over is archived; one of another id, or with
    // no finish said, is not.
    let done = |text: &[u8]| [Vec::new(), text.to_vec()];
    let (copy, other) = (done(&copies(1)), done(b"x 2026-09-01 K id:p"));
    let finish = Message::of("finished an interrupted move of id:o");
    let all = |_: &Line| true;
    assert_eq!(archived([&copy, &copy], &finish, all), 1);
    assert_eq!(archived([&other, &other], &finish, all), 0);
    assert_eq!(archived([&copy, &copy], &Message::of("1 deleted"), all), 0);
}

/// Each way a message says a task waits for others or not, read once.
fn waits_name_their_tasks() {
    let rows = |n: &[usize]| n.iter().map(|n| Name::Row(*n)).collect();
    let stop = |names, holder: Option<&str>| {
        Kind::Waits(names, Link::Stopped(holder.map(str::to_owned)))
    };
    let waits =
        |names, waits, had| Kind::Waits(names, Link::Waits { waits, had });
    let blocked = "1 (A, b), 3 (C) — finish what it waits for first";
    let blocked_by = format!("is blocked by {blocked}");
    let waits = [
        (
            "stopped: waits for 1, 3 (was claimed by agent2)",
            stop(rows(&[1, 3]), Some("agent2")),
        ),
        ("stopped: waits for 1", stop(rows(&[1]), None)),
        ("now waits for 1", waits(rows(&[1]), true, false)),
        ("already waits for 1", waits(rows(&[1]), true, true)),
        (
            "no longer waits for id:a",
            waits(vec![Name::Id("a".into())], false, true),
        ),
        ("does not wait for 1", waits(rows(&[1]), false, false)),
        (blocked_by.as_str(), Kind::Blocked(blocked.to_owned())),
        (
            "→ 1 → 2 would be a dependency cycle",
            Kind::Cycle(rows(&[2, 1, 2])),
        ),
        (
            "→ done:1 → 2 is now a dependency cycle",
            Kind::Loop(vec![Name::Row(2), Name::Done(1), Name::Row(2)]),
        ),
    ];
    for (text, kind) in waits {
        let clause = Message::of(&format!("2 {text}")).clauses.remove(0);
        let got = (clause.name, clause.kind);
        assert_eq!(got, (Some(Name::Row(2)), kind), "{text}");
    }
    // a done line waits for nothing: a start of it is not refused
    let files = |todo: &[u8]| [todo.to_vec(), Vec::new()];
    assert!(blocked_at(&files(b"H dep:o\nO id:o"), (0, 0)));
    let done = files(b"x 2026-09-29 H dep:o\nO id:o");
    assert!(!blocked_at(&done, (0, 0)));
}

/// The clauses of a reopen are read once.
fn reopens_are_read_once() {
    let reopens = [
        (
            "4 reopened as 2; yours again; 2 stopped: waits for 1",
            Some((Name::Row(2), Some(Back::YoursAgain))),
        ),
        (
            "4 reopened; back to a; 5 stopped: waits for 1",
            Some((Name::Row(4), Some(Back::To("a".into())))),
        ),
        (
            "3 reopened as 2; 2 now waits for 1",
            Some((Name::Row(2), None)),
        ),
        ("4 deleted", None),
    ];
    for (said, want) in reopens {
        let said = Message::of(said);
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
    let echo = |said, before: &Files| {
        let mut press = press(&rows, &[]);
        (press.said, press.files) = (Message::of(said), [before, files]);
        let held = || echoes_held(&press, &rows);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let edit = |said| echo(said, &before);
    // An echo says what the line of its task holds, and whether the key
    // made it so (`(A) A started:…` before, `A id:a` after; `x E id:e` on
    // both sides); a twin warning only tells.
    let held = [
        "1 A id:a",
        "id:e done: E",
        "id:e is already done",
        "1 stopped",
        "1 tagged id:a",
        "1 has no owner:agent2",
        "1 deprioritized",
        "id:e is on 2 lines of todo.txt",
    ];
    let wrong = [
        "1 id:a",
        "1 B dep:a",
        "1 A",
        "id:e done: zz",
        "id:e won't do: E",
        "1 won't do: E; archived to done.txt",
        "1 started",
        "1 is not underway",
        "1 untagged id:a",
        "1 already has id:a",
        "1 untagged dep:a",
        "1 has no priority",
        "1 has no due date",
        "1 has no owner:agent3",
        "1 prioritized (A)",
        "1 is already done",
        "id:e is already won't do",
        "1 is already due 2026-09-30",
    ];
    assert!(held.into_iter().all(edit) && !wrong.into_iter().any(edit));
    // An archived echo says a done line the files did not have before.
    let archived = "1 done: E; archived to done.txt";
    let fresh = [todo.to_vec(), b"x D id:a\nx F id:f".to_vec()];
    assert!(echo(archived, &fresh) && !edit(archived));
}

/// A key counts the lines it changed and left, each in its state.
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
    let count_in = |(runs, said), todo: [&[u8]; 2], seen, archive: &[u8]| {
        let mut press = press(&rows, seen);
        press.said = Message::of(said);
        let [before, mut after] = todo.map(|t| [t.to_vec(), files[1].clone()]);
        after[1].extend_from_slice(archive);
        press.files = [&before, &after];
        press.runs = Some(runs);
        let held = || counts_held(&press, &board);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let count = |said, todo, seen| count_in(said, todo, seen, b"");
    let done = &[(0, 0), (1, 1)];
    let [x, blank] = [b"x A id:a\nB".as_slice(), b"\nB"].map(|t| [todo, t]);
    let said = (Command::Do, "1 task done; 1 task already done");
    let archive = b"\nx 2026-09-29 A id:a";
    assert!(count(said, x, done) && count_in(said, blank, done, archive));
    // A line blanked with nothing written to done.txt, or with another
    // task's words written, is not done.
    assert!(!count(said, blank, done));
    assert!(!count_in(said, blank, done, b"\nx 2026-09-29 Z"));
    let wontdo = b"\nx 2026-09-29 A id:a wontdo:true";
    assert!(!count_in(said, blank, done, wontdo));
    let stop = (Command::Stop, "1 task stopped");
    assert!(
        !count(said, x, &[(0, 0), (0, 1)]) && !count(stop, blank, &[(0, 0)])
    );
    let wrong = [
        (Command::Do, "2 tasks done"),
        (Command::Do, "2 tasks already done"),
        (Command::Do, "1 task done; 1 task already won't do"),
        (Command::Do, "1 task done; 1 task not underway"),
        (Command::Do, "1 task started; 1 task already done"),
    ];
    assert!(!wrong.into_iter().any(|said| count(said, x, done)));
    // Each count is exact: a name covers the second task, not the count.
    let both = |said| {
        let lines = [b"A\nB".as_slice(), b"x A\nx B"];
        count((Command::Do, said), lines, &[(0, 0), (0, 1)])
    };
    assert!(both("2 tasks done") && !both("1 task done; id:b is on 2 lines"));
    // A line that became `A id:a` from `A` is in none of the states, and
    // the one due today is already due.
    let wrong = [
        (Command::Do, "1 task done"),
        (Command::Wontdo, "1 task won't do"),
        (Command::Start, "1 task started"),
        (Command::Stop, "1 task stopped"),
        (Command::Due, "1 task due today"),
    ];
    let a = [b"A".as_slice(), b"A id:a"];
    assert!(!wrong.into_iter().any(|said| count(said, a, &[(0, 0)])));
    let due = [b"A due:2026-09-29\nB due:2026-09-30".as_slice(); 2];
    let said = (Command::Due, "1 task already due");
    assert!(count(said, due, &[(0, 1)]) && !count(said, due, &[(0, 0)]));
    moves_count_what_they_left_in_place(count);
}

/// A move leaves unchanged only the lines it left in their place: the
/// second `A` went down a line, though an `A` took its place.
fn moves_count_what_they_left_in_place<'a, F>(count: F)
where
    F: Fn((Command, &'a str), [&'a [u8]; 2], &'a [(usize, usize)]) -> bool,
{
    let up = [b"A\nA\nB\nC".as_slice(), b"B\nA\nA\nC"];
    let moved =
        |said| count((Command::Do, said), up, &[(0, 1), (0, 2), (0, 3)]);
    assert!(moved("2 tasks moved; 1 task unchanged"));
    assert!(!moved("2 tasks moved; 2 tasks unchanged"));
}

/// A clause that says `already` or `changed since` is read as one, the
/// latter with the id the clause after it did not restore, and holds when
/// its task's line is as it was, or not as the write that unlinked it left
/// it (the `dep:` tags aside); a line of the clipboard keeps what that write
/// left until the line comes back, and a paste says each dependent it did
/// not restore.
#[test]
fn a_clipboard_line_keeps_what_its_unlink_left() {
    let said = |text: &str| -> Vec<(Said, Option<String>)> {
        let clauses = Message::of(text).clauses;
        clauses.into_iter().map(|c| (c.kind.said(), c.of)).collect()
    };
    let says = |text, want: &[(Said, Option<&str>)]| {
        let want: Vec<_> = want
            .iter()
            .map(|(s, id)| (*s, id.map(str::to_owned)))
            .collect();
        assert_eq!(said(text), want, "{text}");
    };
    let both = "moved 2 tasks; 1 changed since; dep:b not restored; \
                2 changed since; dep:p not restored";
    let (changed, left) = ((Said::Changed, None), Said::Left);
    says(
        both,
        &[
            changed,
            (left, Some("b")),
            changed,
            (left, Some("p")),
            changed,
        ],
    );
    // A cycle that kept a `dep:` out is one clause, its `;` and all.
    let kept = "moved 2 tasks; 1: dep:b would close a cycle; not restored; \
                2 changed since; dep:p not restored";
    let kept_one = (Said::Already, None);
    says(kept, &[changed, kept_one, (left, Some("p")), changed]);
    assert!(
        said_held(Said::Already, false, false)
            && !said_held(Said::Already, true, false)
    );
    assert!(
        said_held(Said::Left, true, true)
            && !said_held(Said::Left, true, false)
    );
    let files = |todo: &[u8]| [todo.to_vec(), Vec::new()];
    let [was, gone] = [files(b"B id:b\nH dep:b\n"), files(b"\nH\n")];
    let step = (false, [1, 0], &*rows_kept((&was, &gone)));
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
    unlinks_are_read(&files);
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

/// A dependent a write behind the list twinned stays changed since, even
/// once the list's own keys gave it its words back; one only the list's
/// keys changed and gave back does not, nor one whose old words a write
/// behind the list twinned, nor one the list's own keys twinned. An undo
/// or a redo gives the dependent its line at that step; one the list
/// refused, which wrote nothing, drops the step it popped.
fn moves_are_kept(cut: &Clip, files: &impl Fn(&[u8]) -> Files) {
    // Each write: `+` a key, `u` an undo, `r` a redo, `U` and `R` the same
    // refused, and the todo file read before it and written.
    type Write<'a> = (u8, [&'a [u8]; 2]);
    let changed = |writes: &[Write<'_>]| {
        let (mut cut, mut stacks) = (cut.clone(), [1, 0]);
        for (key, [read, wrote]) in
            writes.iter().map(|(w, f)| (w, f.map(files)))
        {
            let [undo, redo] = stacks;
            let way;
            (stacks, way) = match key {
                b'u' => ([undo - 1, redo + 1], Some(Way::Undo)),
                b'r' => ([undo + 1, redo - 1], Some(Way::Redo)),
                b'U' => ([undo - 1, redo], Some(Way::Undo)),
                b'R' => ([undo, redo - 1], Some(Way::Redo)),
                _ => ([undo + 1, 0], None),
            };
            let moved = rows_kept((&read, &wrote));
            for links in &mut cut.links {
                links.follow(&moved, (&read, &wrote), (stacks, way));
            }
        }
        cut.links.iter().any(|l| l.changed_since((0, 1)))
    };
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
    let redone = [&[raised[0], other, raise_b, back_b][..], &undone].concat();
    assert!(changed(&redone));
}

/// A line of the clipboard holds the dependents a write that took it out
/// unlinked, until the clipboard changes, a paste, or a write that puts it
/// back with its `dep:`.
fn unlinks_are_read(files: &impl Fn(&[u8]) -> Files) {
    let [was, gone] = [files(b"B id:b\nH dep:b"), files(b"H")];
    let step = |cut, pasted, from: &Files, to: &Files, board: &[u8]| {
        let moved = rows_kept((from, to));
        clip_after(cut, (pasted, [1, 0], &moved), (from, to), (board, 0))
    };
    let held = |cut: &Clip| -> Vec<Vec<u8>> {
        let since = cut.links.iter().flat_map(|l| &l.since);
        since.map(|s| s.left.clone()).collect()
    };
    // The cut takes line 0 out: the dependent goes up a row.
    let (cut, none) = ((false, [1, 0], &[None, Some(0)][..]), [b""; 0]);
    let cut = clip_after(Clip::default(), cut, (&was, &gone), (b"B id:b", 0));
    assert_eq!(held(&cut), [b"H"]);
    // Not an edit, a line the clipboard lacks or one that stays.
    let not = |to: &[u8], board| {
        let cut = step(Clip::default(), false, &was, &files(to), board);
        assert_eq!(held(&cut), none, "{to:?}");
    };
    not(b"H", b"C id:b");
    not(b"B id:b\nH dep:b +r", b"B id:b");
    not(b"B id:b\nH", b"B id:b");
    // An edit keeps it; a second unlink keeps the first; a write that
    // puts the line back with its `dep:`, a paste or a new clipboard
    // ends it.
    let edited = files(b"H +r");
    let kept = step(cut.clone(), false, &gone, &edited, b"B id:b");
    let again = files(b"B id:b\nH +r dep:b");
    let again = step(kept.clone(), false, &again, &edited, b"B id:b");
    assert!(held(&kept) == [b"H"] && held(&again) == [b"H"]);
    let back = step(cut.clone(), false, &gone, &was, b"B id:b");
    let pasted = step(cut.clone(), true, &gone, &gone, b"B id:b");
    let same = (false, [1, 0], &*rows_kept((&gone, &gone)));
    let yanked = clip_after(cut.clone(), same, (&gone, &gone), (b"H", 1));
    for cut in [back, pasted, yanked] {
        assert_eq!(held(&cut), none);
    }
    pastes_say_unrestored(&cut, files);
}

/// A paste says each dependent it did not put back by its id: one the
/// lines hold other than as the cut left it.
fn pastes_say_unrestored(cut: &Clip, files: &impl Fn(&[u8]) -> Files) {
    let missing = |said: &str, before: &[u8]| {
        unrestored(cut, &Message::of(said), &files(before)).len()
    };
    let told = "moved 1 task; 1 changed since; dep:b not restored";
    assert_eq!(missing("moved 1 task", b"H"), 0);
    assert_eq!(missing("moved 1 task", b"H +r"), 1);
    assert_eq!(missing("moved 1 task; dep:p not restored", b"H +r"), 1);
    assert_eq!(missing(told, b"H +r"), 0);
    assert_eq!(missing("moved 1 task; a dependent of b is gone", b"A"), 0);
    let cycle = "moved 1 task; id:h: dep:b would close a cycle; not restored";
    assert_eq!(missing(cycle, b"H +r"), 0);
    kept_cycles_are_read(files);
}

/// A dependent a paste kept out as a cycle holds when a path of `dep:`
/// leads from the id back to the dependent, done lines too, and the
/// dependent has no `dep:` on it. A loop said holds when the key brought
/// in a link of it: a `dep:` gained, a line reopened, or a link of an id
/// that had a twin before.
fn kept_cycles_are_read(files: &impl Fn(&[u8]) -> Files) {
    let closes = |todo: &[u8]| {
        let files = files(todo);
        catch_unwind(|| closes(&files, (0, 0), "b", "")).is_ok()
    };
    assert!(closes(b"H id:h\nB id:b dep:c\nx C id:c dep:h"));
    assert!(!closes(b"H id:h\nB id:b dep:c\nC id:c"));
    assert!(!closes(b"H id:h dep:b\nB id:b dep:h"));
    let rows = HashMap::new();
    let said = |before: &[u8], after: &[u8], path: Vec<(usize, usize)>| {
        let [before, after] = [before, after].map(files);
        let mut press = press(&rows, &[]);
        press.files = [&before, &after];
        let held = || loops_said(&press, &[path]);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let ab = || vec![(0, 0), (0, 1), (0, 0)];
    let looped = b"A id:a dep:b\nB id:b dep:a";
    assert!(said(b"A id:a\nB id:b dep:a", looped, ab()));
    assert!(said(b"A id:a dep:b\nx B id:b dep:a", looped, ab()));
    assert!(said(b"A id:a dep:b\nB id:b dep:a\nB id:b", looped, ab()));
    assert!(said(b"A id:a", b"A id:a dep:a", vec![(0, 0); 2]));
    // A twin the key brought back: the files tell neither from the other.
    let twins = b"A id:a dep:a\nA id:a dep:a";
    assert!(said(b"A id:a dep:a", twins, vec![(0, 0); 2]));
    let stale = b"A id:a dep:b dep:c\nB id:b dep:a\nC id:c";
    assert!(!said(looped, stale, ab()));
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
    let counts: &[(_, &[u8], _)] = &[
        ("1 task changed; 1 task unchanged", b"X\nB", true),
        ("2 tasks changed", b"X\nY", true),
        ("2 tasks unchanged", b"X\nY", false),
        ("2 tasks moved", b"B\nA", true),
        ("2 tasks moved", b"A\nB", false),
        ("2 tasks moved", b"X\nY", false),
        ("1 task moved; id:b is on 2 lines", b"B\nA", false),
        ("yanked 2 tasks", b"A\nB", true),
        ("yanked 1 task", b"A\nB", false),
        ("yanked 3 tasks", b"A\nB", false),
        ("pasted 1 task (joined from 2 lines)", b"A\nB\nA B", true),
        ("pasted 1 task (joined from 3 lines)", b"A\nB\nA B", false),
        ("pasted 1 task", b"A\nB\nA B", false),
    ];
    let pasted: &[(_, &[u8], _)] = &[
        ("pasted 2 tasks", b"A\nB\nA\nB", true),
        ("pasted 1 task (joined from 2 lines)", b"A\nB\nA B", false),
    ];
    let before = [b"A\nB".to_vec(), Vec::new()];
    let boards = [&board, &copied];
    for (board, counts) in boards.into_iter().zip([counts, pasted]) {
        for &(said, after, holds) in counts {
            let mut press = press(&rows, &[(0, 0), (0, 1)]);
            press.said = Message::of(said);
            let after = [after.to_vec(), Vec::new()];
            press.files = [&before, &after];
            let held = || counts_held(&press, board);
            let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
            assert_eq!(held, holds, "{said} on {after:?}");
        }
    }
    // An undo says again what the paste said, whatever the clipboard holds.
    let mut press = press(&rows, &[(0, 0), (0, 1)]);
    press.said = Message::of("undid: pasted 1 task (joined from 3 lines)");
    press.aim = Some(Action::Undo);
    let pasted = [b"A\nB\nA B".to_vec(), Vec::new()];
    press.files = [&pasted, &before];
    counts_held(&press, &board);
}

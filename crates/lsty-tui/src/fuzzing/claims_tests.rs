//! The checks of the `hints` property: what a note of a claim says of the
//! lines it names.

use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
};

use lsty_core::dates::Date;

use super::*;
use crate::{
    fuzzing::{Side, held_as, line_named, said::Name},
    history::Again,
    test_util::keys,
};

const CLAIM: &str = "G started:2026-09-29T0700Z owner:agent2";

/// A press that read the row 1 on the line 0 and acted on `seen`.
fn press<'a>(rows: &'a Rows, seen: &'a [(usize, usize)]) -> Press<'a> {
    Press {
        said: Message::of(""),
        was: rows,
        closed: None,
        seen,
        way: None,
        cut: false,
        today: Date::parse("2026-09-30").unwrap(),
        name: "",
    }
}

/// The note of a claim on line 0, as the check reads it against the files
/// before and after the write: true of the lines it names, and of a task
/// the key acted on (`seen`, any when none).
fn says(
    side: &Side,
    (note, yours): (&str, bool),
    files: (&Files, &Files),
    seen: &[(usize, usize)],
) -> bool {
    let rows = HashMap::from([(1, (0, 0))]);
    let press = press(&rows, seen);
    let body = Message::of(note);
    let (Some(name), Kind::Claim { how, holder }) =
        (&body.clauses[0].name, &body.clauses[0].kind)
    else {
        panic!("{note} is no note of a claim");
    };
    let mut claim =
        Claim::of(&press, (&rows, files), &body, (name, *how, holder));
    claim.yours = yours;
    side.claim_held(&press, files, &claim)
        && side.claim_acted(&press, &body, &claim)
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

type Cut = (&'static str, Option<&'static str>, bool);

/// A line, the owner a clause names, and whether the line is `G` with the
/// claim tags dropped and was started by that owner (none: not started).
const CUTS: [Cut; 7] = [
    (CLAIM, Some("agent2"), true),
    (CLAIM, None, false),
    (CLAIM, Some("agent3"), false),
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
        let got =
            says(&side, (note, yours), (&files(before), &files(after)), &[]);
        assert_eq!(got, want, "{note} {yours}: {before} -> {after}");
    }
    // A note that names its task by its `id:` is read where each set of files
    // holds it, which differ when the key moved it to the done file.
    let before = [format!("{CLAIM} id:g\nB").into_bytes(), Vec::new()];
    let done = "x G started:2026-09-29T0700Z owner:agent3 id:g";
    let after = [b"B".to_vec(), done.as_bytes().to_vec()];
    let at = |seen| {
        let note = "id:g taken over from agent2";
        says(&side, (note, false), (&before, &after), seen)
    };
    assert!(at(&[(0, 0)]) && !at(&[(0, 1)]));
    // a reopened task says whose claim it is back to, by the line after;
    // one the stop then cut, by its line before, as reopened
    let open = "H started:2026-09-29T0700Z";
    let yours = Some(Back::YoursAgain);
    let by = |owner: &str| Some(Back::To(owner.into()));
    let backs = [
        (open, false, yours.clone()),
        (CLAIM, false, by("agent2")),
        ("H owner:agent2", false, None),
        ("H", false, None),
        ("x 2026-09-29 H started:2026-09-29T0700Z", false, None),
        ("", false, None),
        ("H started:2026-09-29T0700Z owner:a:b", false, yours.clone()),
        ("x 2026-09-01 H started:2026-09-29T0700Z", true, yours),
        (
            "x 2026-09-01 H started:2026-09-29T0700Z owner:agent2",
            true,
            by("agent2"),
        ),
        ("x 2026-09-01 H owner:agent2", true, None),
        ("x 2026-09-01 H", true, None),
    ];
    for (line, reopened, want) in backs {
        let held = Held::of(line.as_bytes());
        let held = if reopened { held.reopened() } else { held };
        assert_eq!(back_to(&held), want, "{line}");
    }
}

/// A task said reopened is open, one said back still done is as it was and
/// done; an undo puts either back.
#[test]
fn a_task_back_from_the_done_file_is_open_unless_said_still_done() {
    let (done, twice) = ("x 2026-09-01 H", "x 2026-09-01 x H");
    let still = "3 is back as 1, still done; use :replace 1, then :reopen 1";
    let undone =
        "undid: 3 is back as 1, still done; use :replace 1, then :reopen 1";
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
        let said = Message::of(note);
        let m = said.moves().next().unwrap();
        let (from, to) = (Name::Row(3), Name::Row(1));
        assert_eq!((&m.from, &m.to), (&from, &to), "{note}");
        assert!(!m.shifts(&from) && !m.lands(&to), "{note}");
        let held =
            held_as(m.via, undo, Some(was.as_bytes()), Some(now.as_bytes()));
        assert_eq!(held, want, "{note}: {was} -> {now}");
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
    let id = Name::Id("a".into());
    let waits = [
        (
            "2 stopped: waits for 1, 3 (was claimed by agent2)",
            (
                Link::Stopped,
                vec![Name::Row(1), Name::Row(3)],
                Some("agent2"),
            ),
        ),
        ("2 no longer waits for id:a", (Link::No, vec![id], None)),
        (
            "2 stopped: waits for 1",
            (Link::Stopped, vec![Name::Row(1)], None),
        ),
    ];
    for (text, (link, names, holder)) in waits {
        let clause = Message::of(text).clauses.remove(0);
        let Kind::Waits(w) = clause.kind else {
            panic!("{text} is no wait");
        };
        let got = (w.link, w.names, w.holder.as_deref());
        assert_eq!(
            (clause.name, got),
            (Some(Name::Row(2)), (link, names, holder))
        );
    }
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
    // A count of tasks said in words no check knows stops the run.
    let counted = catch_unwind(|| Message::of("2 tasks zz"));
    assert!(twins.is_err() && counted.is_err());
    // A task no row shows is named by a line no row of the list read stands
    // on, whichever of the lines another writer's copy of the row went to: a
    // line of a twin is a row too. A row stands on every line its copy
    // went to.
    let mut side = Side::new(b"A\nB\nC", 0);
    side.moved = Some(vec![vec![0, 1], vec![2], vec![3]]);
    let press = press(&rows, &[]);
    let at =
        |n| catch_unwind(AssertUnwindSafe(|| side.stood(&press, &files, &n)));
    assert!(at(Name::Line(2)).is_err());
    assert_eq!(at(Name::Line(3)).unwrap(), [(0, 2)]);
    assert_eq!(at(Name::Row(1)).unwrap(), [(0, 0), (0, 1)]);
    edits_say_their_row(&files);
    counts_say_their_lines(&files);
    reopens_are_read_once();
    a_refusal_names_a_done_task_the_list_showed();
}

/// A refusal on a done task names the one the key acts on, as the list
/// showed it before the key, even when another writer has since taken it
/// from the files, and not another done row.
fn a_refusal_names_a_done_task_the_list_showed() {
    let rows = HashMap::new();
    let mut side = Side::new(b"x D\nx E", 0);
    let shown = closed(&side.model, 1);
    assert_eq!(shown.as_deref(), Some("D"));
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
    assert!(closed(&side.model, typed).is_none());
    assert_eq!(closed(&side.model, repeat), shown);
    let closed = |name: Option<String>| {
        let mut press = press(&rows, &[]);
        press.closed = name;
        press.said = Message::of("D is done — x reopens it");
        let held = || echoes_held(&press, [&Files::default(); 2], &rows);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    assert!(closed(shown) && !closed(Some("E".to_owned())) && !closed(None));
    // A task with no id, archived, is named the same way.
    let text = "Old is archived and has no id — x reopens it first";
    assert!(matches!(Message::of(text).clauses[0].kind, Kind::Closed(_)));
}

/// The clauses of a reopen are read once; only a stop stops it.
fn reopens_are_read_once() {
    let reopens = [
        (
            "4 reopened as 2; yours again; 2 stopped: waits for 1",
            Some((Name::Row(2), Some(Name::Row(4)), Some(Back::YoursAgain))),
        ),
        (
            "4 reopened; back to a; 5 stopped: waits for 1",
            Some((Name::Row(4), None, Some(Back::To("a".into())))),
        ),
        (
            "3 reopened as 2; 2 now waits for 1",
            Some((Name::Row(2), None, None)),
        ),
        (
            "3 is back as 2, still done; back to a; \
             use :replace 2, then :reopen 2; hides when the cursor leaves it",
            Some((Name::Row(2), None, Some(Back::To("a".into())))),
        ),
        ("4 deleted", None),
    ];
    for (said, want) in reopens {
        let said = Message::of(said);
        let mut clauses = said.clauses.iter().peekable();
        let r = Reopen::of(clauses.next().unwrap(), &mut clauses);
        let got =
            r.map(|r| (r.now.clone(), r.stopped.cloned(), r.back.cloned()));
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
        press.said = Message::of(said);
        let held = || echoes_held(&press, [before, files], &rows);
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let edit = |said| echo(said, &before);
    // An echo says what the line of its task holds, and whether the key
    // made it so (`(A) A started:…` before, `A id:a` after; `x E id:e` on
    // both sides); a twin count says how many other lines it names.
    let held = [
        "1 A id:a",
        "id:e done: E",
        "id:e is already done",
        "1 stopped",
        "1 tagged id:a",
        "1 has no dep:a",
        "1 deprioritized",
        "1 is on 2 lines, also on 2",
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
        "1 prioritized (A)",
        "1 is already done",
        "id:e is already won't do",
        "1 is already due 2026-09-30",
        "1 is on 2 lines, also on 2, 3",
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
        let held = || tasks_held(&press, [&before, &after], Some(runs));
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
}

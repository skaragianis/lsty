use std::fs;

use super::{
    Actor, ClaimOpts, Placement, deduplicate, down, parse_one, parse_refs,
    reopen, reorder,
    test_util::{folder, parts, said, snapshot},
    up,
};
use crate::errs::{Code, LIST_CHANGED, Result};

/// What to run.
#[derive(Clone, Copy)]
enum Cmd {
    Down(&'static str, i64),
    Up(&'static str, i64),
    After(&'static str, &'static str),
    Before(&'static str, &'static str),
    Pos(&'static str, i64),
}

/// Name, file, the reading the command was aimed from (none: the file),
/// command, file after, messages or the refusal, whether nothing changed.
type Row = (
    &'static str,
    &'static str,
    Option<&'static str>,
    Cmd,
    &'static str,
    &'static [&'static str],
    bool,
);

const MOVES: &[Row] = &[
    (
        "a task on a cycle",
        "A id:a dep:b\nB id:b dep:a\n",
        None,
        Cmd::Down("1", 1),
        "B id:b dep:a\nA id:a dep:b\n",
        &["1 moved to 2"],
        false,
    ),
    (
        "a twin past the first, which closes a loop",
        "A id:a\nA2 id:a dep:b\nB dep:a id:b\n",
        None,
        Cmd::Up("2", 1),
        "A id:a\nA2 id:a dep:b\nB dep:a id:b\n",
        &["2 → 3 → 2 would be a dependency cycle"],
        true,
    ),
    (
        "the first twin past the other, which closes a loop",
        "A id:a\nA2 id:a dep:b\nB dep:a id:b\n",
        None,
        Cmd::Pos("1", 3),
        "A id:a\nA2 id:a dep:b\nB dep:a id:b\n",
        &["2 → 3 → 2 would be a dependency cycle"],
        true,
    ),
    (
        "down one",
        "A\nB\nC\n",
        None,
        Cmd::Down("1", 1),
        "B\nA\nC\n",
        &["1 moved to 2"],
        false,
    ),
    (
        "up one",
        "A\nB\nC\n",
        None,
        Cmd::Up("3", 1),
        "A\nC\nB\n",
        &["3 moved to 2"],
        false,
    ),
    (
        "down two",
        "A\nB\nC\nD\n",
        None,
        Cmd::Down("1", 2),
        "B\nC\nA\nD\n",
        &["1 moved to 3"],
        false,
    ),
    (
        "down past the end",
        "A\nB\nC\n",
        None,
        Cmd::Down("1", 9),
        "B\nC\nA\n",
        &["1 moved to 3"],
        false,
    ),
    (
        "top",
        "A\nB\n",
        None,
        Cmd::Up("1", 1),
        "A\nB\n",
        &["1 is already at the top"],
        true,
    ),
    (
        "end",
        "A\nB\n",
        None,
        Cmd::Down("2", 1),
        "A\nB\n",
        &["2 is already at the end"],
        true,
    ),
    (
        "down over a blank line",
        "A\n\nB\nC\n",
        None,
        Cmd::Down("1", 1),
        "\nB\nA\nC\n",
        &["1 moved to 3"],
        false,
    ),
    (
        "up over a blank line",
        "A\nB\n\nC\n",
        None,
        Cmd::Up("4", 1),
        "A\nC\nB\n\n",
        &["4 moved to 2"],
        false,
    ),
    (
        "two down in order",
        "A\nB\nC\nD\n",
        None,
        Cmd::Down("1,2", 1),
        "C\nA\nB\nD\n",
        &["1 moved to 2", "2 moved to 3"],
        false,
    ),
    (
        "two down given out of order",
        "A\nB\nC\nD\n",
        None,
        Cmd::Down("3,1", 1),
        "B\nD\nA\nC\n",
        &["1 moved to 3", "3 moved to 4"],
        false,
    ),
    (
        "two down, one apart",
        "A\nB\nC\nD\nE\n",
        None,
        Cmd::Down("1,3", 1),
        "B\nD\nA\nC\nE\n",
        &["1 moved to 3", "3 moved to 4"],
        false,
    ),
    (
        "two up, one apart",
        "A\nB\nC\nD\nE\n",
        None,
        Cmd::Up("3,5", 1),
        "A\nC\nE\nB\nD\n",
        &["3 moved to 2", "5 moved to 3"],
        false,
    ),
    (
        "after an id",
        "A id:a\nB id:b\nC id:c\n",
        None,
        Cmd::After("id:a", "id:c"),
        "B id:b\nC id:c\nA id:a\n",
        &["a moved to 3"],
        false,
    ),
    (
        "block above the anchor, anchor not last, after",
        "A\nB\nC\nD\n",
        None,
        Cmd::After("1", "3"),
        "B\nC\nA\nD\n",
        &["1 moved to 3"],
        false,
    ),
    (
        "after, already there",
        "B id:b\nC id:c\nA id:a\n",
        None,
        Cmd::After("id:a", "id:c"),
        "B id:b\nC id:c\nA id:a\n",
        &["a is already there"],
        true,
    ),
    (
        "before an id",
        "A id:a\nB id:b\nC id:c\n",
        None,
        Cmd::Before("id:c", "id:a"),
        "C id:c\nA id:a\nB id:b\n",
        &["c moved to 1"],
        false,
    ),
    (
        "after, several in file order",
        "A\nB\nC\nD\n",
        None,
        Cmd::After("4,2", "1"),
        "A\nB\nD\nC\n",
        &["2 moved to 2", "4 moved to 3"],
        false,
    ),
    (
        "to the first place",
        "A\nB\nC\nD\n",
        None,
        Cmd::Pos("4", 1),
        "D\nA\nB\nC\n",
        &["4 moved to 1"],
        false,
    ),
    (
        "to a middle place",
        "A\nB\nC\nD\n",
        None,
        Cmd::Pos("1", 3),
        "B\nC\nA\nD\n",
        &["1 moved to 3"],
        false,
    ),
    (
        "to a place past the end",
        "A\nB\nC\nD\n",
        None,
        Cmd::Pos("1", 99),
        "B\nC\nD\nA\n",
        &["1 moved to 4"],
        false,
    ),
    (
        "to the place it is in",
        "A\nB\nC\nD\n",
        None,
        Cmd::Pos("2", 2),
        "A\nB\nC\nD\n",
        &["2 is already there"],
        true,
    ),
    (
        "down past a twin",
        "A\nA\nB\n",
        None,
        Cmd::Down("1", 1),
        "A\nA\nB\n",
        &["1 is already there"],
        true,
    ),
    (
        "twins apart",
        "A\n\nA\n",
        None,
        Cmd::Down("1", 1),
        "\nA\nA\n",
        &["1 moved to 3"],
        false,
    ),
    (
        "a block among twins",
        "A\nB\nA\nB\n",
        None,
        Cmd::After("1,2", "4"),
        "A\nB\nA\nB\n",
        &["1 is already there", "2 is already there"],
        true,
    ),
    (
        "before a blank line's neighbour",
        "A\n\nB\n",
        None,
        Cmd::Before("3", "1"),
        "B\nA\n\n",
        &["3 moved to 1"],
        false,
    ),
    (
        "up of a done todo task",
        "A\nx 2026-09-01 B\n",
        None,
        Cmd::Up("2", 1),
        "x 2026-09-01 B\nA\n",
        &["2 moved to 1"],
        false,
    ),
    (
        "reorder of a done todo task",
        "x 2026-09-01 A\nB\n",
        None,
        Cmd::After("1", "2"),
        "B\nx 2026-09-01 A\n",
        &["1 moved to 2"],
        false,
    ),
    (
        "gone target is skipped",
        "A\n\nB\n",
        None,
        Cmd::Down("2", 1),
        "A\n\nB\n",
        &["2 already gone"],
        true,
    ),
    (
        "a place after a line taken out above",
        "B\nC\nD\nE\n",
        Some("A\nB\nC\nD\nE\n"),
        Cmd::Pos("5", 3),
        "B\nE\nC\nD\n",
        &["4 moved to 2"],
        false,
    ),
    (
        "a place after a line edited above",
        "A2\nB\nC\nD\nE\n",
        Some("A\nB\nC\nD\nE\n"),
        Cmd::Pos("5", 3),
        "A2\nB\nC\nD\nE\n",
        &[LIST_CHANGED],
        true,
    ),
    (
        "a place above a line edited",
        "A\nB\nC2\nD\nE\n",
        Some("A\nB\nC\nD\nE\n"),
        Cmd::Pos("5", 3),
        "A\nB\nC2\nD\nE\n",
        &[LIST_CHANGED],
        true,
    ),
    (
        "a place past the end of the reading",
        "A\nB\nC\nN\n",
        Some("A\nB\nC\n"),
        Cmd::Pos("1", 3),
        "B\nC\nN\nA\n",
        &["1 moved to 4"],
        false,
    ),
    (
        "a place past the end of the reading, a line edited before it",
        "A\nB2\nC\n",
        Some("A\nB\nC\n"),
        Cmd::Pos("1", 3),
        "B2\nC\nA\n",
        &["1 moved to 3"],
        false,
    ),
    (
        "the last place not past the end, a line edited before it",
        "A\nB2\nC\n",
        Some("A\nB\nC\n"),
        Cmd::Pos("1", 2),
        "A\nB2\nC\n",
        &[LIST_CHANGED],
        true,
    ),
];

fn run_cmd(env: &super::Env<'_>, cmd: Cmd) -> Result<super::Outcome> {
    let refs = |s: &str| parse_refs(s).expect("refs");
    let one = |s: &str| parse_one("reorder", s).expect("ref");
    match cmd {
        Cmd::Down(t, n) => down(env, &refs(t), n),
        Cmd::Up(t, n) => up(env, &refs(t), n),
        Cmd::After(t, a) => reorder(env, &refs(t), &Placement::After(one(a))),
        Cmd::Before(t, a) => {
            reorder(env, &refs(t), &Placement::Before(one(a)))
        }
        Cmd::Pos(t, p) => reorder(env, &refs(t), &Placement::Position(p)),
    }
}

#[test]
fn move_rows() {
    for (name, todo, read, cmd, want, msgs, noop) in MOVES {
        let dir = folder(todo, None);
        let shown = read.map(|read| snapshot(&dir, read.as_bytes(), b""));
        let mut env = dir.env();
        env.aim = shown.as_ref();
        match run_cmd(&env, *cmd) {
            Ok(out) => {
                assert_eq!(out.messages(), said(msgs), "{name}");
                assert_eq!(out.no_op(), *noop, "{name}");
                assert_eq!(out.undo().is_none(), *noop, "{name}");
                assert_eq!(out.renumbered(), !*noop, "{name}: renumbered");
            }
            Err(e) => {
                assert_eq!(
                    (&[e.message()][..], *noop),
                    (*msgs, true),
                    "{name}"
                );
            }
        }
        assert_eq!(dir.todo(), *want, "{name}");
    }
}

#[test]
fn down_twice_moves_twice() {
    let dir = folder("A\nB\nC\n", None);
    down(&dir.env(), &parse_refs("1").unwrap(), 1).unwrap();
    let out = down(&dir.env(), &parse_refs("2").unwrap(), 1).unwrap();
    assert_eq!(out.messages(), said(&["2 moved to 3"]));
    assert_eq!(dir.todo(), "B\nC\nA\n");
}

#[test]
fn bad_counts() {
    for n in [0, -1] {
        let dir = folder("A\nB\n", None);
        for err in [
            down(&dir.env(), &parse_refs("1").unwrap(), n).unwrap_err(),
            up(&dir.env(), &parse_refs("2").unwrap(), n).unwrap_err(),
        ] {
            assert_eq!(err.code(), Code::InvalidValue);
            assert_eq!(err.text("field"), Some("count"));
        }
        assert_eq!(dir.todo(), "A\nB\n");
    }
}

#[test]
fn bad_position() {
    let dir = folder("A\nB\n", None);
    let place = Placement::Position(0);
    let err =
        reorder(&dir.env(), &parse_refs("1").unwrap(), &place).unwrap_err();
    assert_eq!(err.code(), Code::InvalidValue);
    assert_eq!(err.text("field"), Some("position"));
}

#[test]
fn anchor_is_a_target() {
    let dir = folder("A\nB\nC\n", None);
    let place = Placement::After(parse_one("reorder", "2").unwrap());
    let err =
        reorder(&dir.env(), &parse_refs("1,2").unwrap(), &place).unwrap_err();
    assert_eq!(
        parts(&err),
        (Code::Usage, "2 is both a target and the anchor", "")
    );
    assert_eq!(dir.todo(), "A\nB\nC\n");
}

#[test]
fn anchor_errors() {
    let dir = folder("A\n\nC\n", Some("x 2026-09-01 Old id:o\n"));
    for (anchor, code) in [
        ("9", Code::NoTask),
        ("2", Code::NoTask),
        ("done:1", Code::WrongState),
    ] {
        let place = Placement::After(parse_one("reorder", anchor).unwrap());
        let err = reorder(&dir.env(), &parse_refs("1").unwrap(), &place)
            .unwrap_err();
        assert_eq!(err.code(), code, "{anchor}");
    }
    assert_eq!(dir.todo(), "A\n\nC\n");
}

#[test]
fn done_file_target() {
    let dir = folder("A\n", Some("x 2026-09-01 Old\n"));
    let place = Placement::After(parse_one("reorder", "1").unwrap());
    let err = reorder(&dir.env(), &parse_refs("done:1").unwrap(), &place)
        .unwrap_err();
    assert_eq!(err.code(), Code::WrongState);
}

#[test]
fn done_tasks_of_the_todo_file_move() {
    let dir = folder("x 2026-09-01 A\nB\n", None);
    down(&dir.env(), &parse_refs("1").unwrap(), 1).unwrap();
    assert_eq!(dir.todo(), "B\nx 2026-09-01 A\n");
}

#[test]
fn a_claimed_task_moves_with_no_word_of_its_claim() {
    let dir = folder(
        "A id:a started:2026-09-29T0900Z owner:agent2\nB id:b\n",
        None,
    );
    let mut env = dir.env();
    env.actor = Actor::named("agent1").expect("actor");
    let place = Placement::After(parse_one("reorder", "id:b").unwrap());
    let out = reorder(&env, &parse_refs("id:a").unwrap(), &place).unwrap();
    assert_eq!(out.messages(), said(&["a moved to 2"]));
    assert_eq!(
        dir.todo(),
        "B id:b\nA id:a started:2026-09-29T0900Z owner:agent2\n"
    );
}

/// The line numbers of the tasks and of their old lines.
fn nrs(out: &super::Outcome) -> (Vec<u32>, Vec<u32>) {
    let after = out.tasks_after().map(|i| i.nr().get()).collect();
    let before = out.tasks_before().map(|i| i.nr().get()).collect();
    (after, before)
}

#[test]
fn tasks_after_and_before() {
    let dir = folder("A\nB\nC\n", None);
    let out = down(&dir.env(), &parse_refs("1,2").unwrap(), 1).unwrap();
    assert_eq!(nrs(&out), (vec![2, 3], vec![1, 2]));
    let raw: Vec<&[u8]> = out
        .tasks_after()
        .map(|i| out.after().line(i).raw())
        .collect();
    assert_eq!(raw, [b"A".as_slice(), b"B".as_slice()]);
    // a task named by the line it keeps is one, whatever its copy is
    let dir = folder("x 2026-09-28 A id:a\n", Some("A id:a\n"));
    let at = parse_refs("1").unwrap();
    let out = reopen(&dir.env(), &at, ClaimOpts::default()).unwrap();
    assert_eq!(nrs(&out), (vec![1], vec![1]));
}

#[test]
fn reorder_takes_one_anchor() {
    let err = parse_one("reorder", "2,3").unwrap_err();
    assert_eq!(
        parts(&err),
        (
            Code::Usage,
            "reorder takes one reference",
            "run \"lsty help\""
        ),
    );
}

/// Name, files, file after, messages, whether nothing changed.
type DedupRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    bool,
);

const DEDUP: &[DedupRow] = &[
    (
        "several duplicates",
        "A\nB\nA\nC\nA\n",
        "A\nB\n\nC\n\n",
        &["removed 2 duplicate tasks"],
        false,
    ),
    (
        "already unique",
        "A\nB\n\nC\n\n",
        "A\nB\n\nC\n\n",
        &["no duplicates"],
        true,
    ),
    (
        "case and trailing space differ",
        "A\na\nA \n",
        "A\na\nA \n",
        &["no duplicates"],
        true,
    ),
    (
        "twins with an id",
        "A id:k\nA id:k\nB dep:k\n",
        "A id:k\n\nB dep:k\n",
        &["removed 1 duplicate task"],
        false,
    ),
    (
        "one duplicate after blank lines",
        "A\n\n\nA\n",
        "A\n\n\n\n",
        &["removed 1 duplicate task"],
        false,
    ),
];

#[test]
fn dedup_rows() {
    for (name, todo, want, msgs, noop) in DEDUP {
        let dir = folder(todo, None);
        let out = deduplicate(&dir.env()).expect(name);
        assert_eq!(dir.todo(), *want, "{name}");
        assert_eq!(out.messages(), said(msgs), "{name}");
        assert_eq!(out.no_op(), *noop, "{name}");
        assert!(!out.renumbered(), "{name}: renumbered");
        assert!(out.tasks().is_empty(), "{name}: tasks");
    }
}

#[test]
fn dedup_reports_the_blanked_lines() {
    let dir = folder("A\nB\nA\nC\nA\n", None);
    let out = deduplicate(&dir.env()).unwrap();
    let before: Vec<&[u8]> = out
        .tasks_before()
        .map(|i| out.read().line(i).raw())
        .collect();
    assert_eq!(before, [b"A".as_slice(), b"A".as_slice()]);
    assert_eq!(nrs(&out), (vec![], vec![3, 5]));
}

#[test]
fn dedup_leaves_the_done_file() {
    let dir = folder("A\n", Some("A\nA\n"));
    let done = dir.found.done.clone();
    let before = fs::metadata(&done).unwrap().modified().unwrap();
    let out = deduplicate(&dir.env()).unwrap();
    assert!(out.no_op());
    assert_eq!(dir.done(), "A\nA\n");
    assert_eq!(fs::metadata(&done).unwrap().modified().unwrap(), before);
}

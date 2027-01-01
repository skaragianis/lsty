use std::sync::Arc;

use lsty_core::{
    errs::{Nr, Source},
    ops::{Change, ChangeKind, FileRecord, UndoRecord},
    todotxt::Eol,
};

use crate::{
    test_util::{at, snapshot},
    track::{Moves, Place, Remap, Went, text},
};

const NOW: &str = "2026-09-29T0900Z";

/// (old todo, new todo, place before, place after)
type Row = (&'static str, &'static str, u32, u32);

const TODO_ROWS: [Row; 12] = [
    // Lines that stay, whatever comes above or below.
    ("A\nB\nC\n", "A\nB\nC\nD\n", 3, 3),
    ("A\nB\nC\n", "A\nB\nX\nY\nC\n", 3, 5),
    ("A\nB\nC\n", "B\nC\n", 3, 2),
    // A unique line that moved is followed.
    ("A\nB\nC\n", "C\nA\nB\n", 3, 1),
    // A line that is gone: the place after the nearest earlier line.
    ("A\nB\nC\nD\n", "A\nB\nD\n", 3, 3),
    ("A\nB\nC\nD\n", "A\nD\n", 3, 2),
    ("A\nB\nC\n", "A\nB\n", 3, 3),
    // Nothing earlier is left: the first line.
    ("A\nB\nC\n", "D\nE\n", 2, 1),
    ("A\nB\nC\n", "", 2, 1),
    // A line changed in place stays at its place.
    ("A\nB\nC\nD\n", "A\nB\nC x:1\nD\n", 3, 3),
    // A duplicate that moves counts as gone.
    ("A\nB\nC\nC\nD\n", "C\nA\nB\nC\nD\n", 4, 4),
    // A place beyond the old lines.
    ("A\n", "A\nB\n", 5, 2),
];

#[test]
fn a_todo_line_goes_where_it_went() {
    for (old, new, before, after) in TODO_ROWS {
        let map =
            Remap::new(&snapshot(old, "", NOW), &snapshot(new, "", NOW), None);
        assert_eq!(
            map.place(at(Source::Todo, before)),
            at(Source::Todo, after),
            "{old:?} to {new:?}, line {before}"
        );
    }
}

#[test]
fn the_two_files_are_followed_apart() {
    let old = snapshot("A\nB\n", "x C\nx D\n", NOW);
    let new = snapshot("B\n", "x D\n", NOW);
    let map = Remap::new(&old, &new, None);
    assert_eq!(map.place(at(Source::Todo, 2)), at(Source::Todo, 1));
    assert_eq!(map.place(at(Source::Done, 2)), at(Source::Done, 1));
    assert_eq!(map.place(at(Source::Done, 1)), at(Source::Done, 1));
}

/// (old todo, old done, new todo, new done, line before, how it went); the
/// lines are of the todo file, from 1, and `To` is from 0.
type Pairing = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    u32,
    Went,
);

const PAIRING: [Pairing; 57] = [
    // An unchanged line, beside lines that came, changed or went.
    ("A\nB\nC\n", "", "A\nB\nC\n", "", 2, Went::To(1)),
    ("A\nB\nC\n", "", "X\nA\nB\nC\n", "", 2, Went::To(2)),
    ("A\nB\nC\n", "", "A\nB1\nC\n", "", 3, Went::To(2)),
    ("A\nB\nC\n", "", "A\nC\n", "", 3, Went::To(1)),
    // A line replaced one for one in place, alone or in a run.
    ("A\nB\nC\n", "", "A\nB more\nC\n", "", 2, Went::To(1)),
    ("A\nB\nC\nD\n", "", "A\nB1\nC1\nD\n", "", 3, Went::To(2)),
    ("A\nB\nC\n", "", "X\nA\nB more\nC\n", "", 2, Went::To(2)),
    ("A\n\nB\n", "", "A\n\nB1\n", "", 3, Went::To(2)),
    // A run that is not as long on both sides pairs nothing, and is not
    // gone while the other side holds a task; a line taken out is gone.
    ("A\nB\nC\nD\n", "", "A\nB1\nD\n", "", 2, Went::Near(1)),
    ("A\nB\nC\nD\n", "", "A\nB1\nD\n", "", 3, Went::Near(1)),
    ("A\nB\nC\n", "", "A\nC\n", "", 2, Went::Gone),
    ("A\nB\nC\n", "", "A\nB more\nX\nY\n", "", 3, Went::Near(2)),
    // Blank lines count in a run, but are no task: a line taken out leaves
    // one, which is neither paired nor shifts the pairs.
    ("A\nB\nC\n", "", "A\n\nC more\nX\n", "", 3, Went::Near(2)),
    ("A\nB\nC\n", "", "A\n\nC more\nX\n", "", 2, Went::Near(1)),
    ("A\nB\nC\nD\n", "", "A\n\nC more\nD\n", "", 3, Went::To(2)),
    ("A\nB\nC\nD\n", "", "A\n\nC more\nD\n", "", 2, Went::Near(1)),
    ("A\n\nB\nC\n", "", "A\nX\nB\nC\n", "", 2, Went::Near(1)),
    // A blank line that went or came is no text the other reading finds.
    ("A\n\nB\nZ\n\n", "", "A2\n\nB2\nZ\n", "", 1, Went::To(0)),
    // The same id follows its task, to another place and another text.
    (
        "A id:a\nB id:b\nC\n",
        "",
        "C\nB2 id:b\nA id:a\n",
        "",
        2,
        Went::To(1),
    ),
    (
        "A id:a\nB id:b\nC\n",
        "",
        "C\nB2 id:b\nA id:a\n",
        "",
        1,
        Went::To(2),
    ),
    // A run pairs a line with the one at its own offset only when it stands
    // in place: at every offset an id pair with each other, or two lines
    // with no pair that the other reading does not find, by an id in use
    // there or by a changed line there of the same text. An id moved
    // across the run, out of it or into it, in this file or the other,
    // or among its own lines, leaves the others of the run unpaired.
    (
        "x K id:a\nx B\nC\n",
        "",
        "x K\nx B id:a\nC\n",
        "",
        2,
        Went::Near(0),
    ),
    (
        "x B\nx K id:a\nC\n",
        "",
        "x B id:a\nx K\nC\n",
        "",
        1,
        Went::Near(1),
    ),
    (
        "A\nB id:b\nC\n",
        "",
        "A2\nB2 id:b\nC2\n",
        "",
        3,
        Went::To(2),
    ),
    (
        "A\nB id:b\nC\nM\nD\n",
        "",
        "A2\nC2\nM\nD\nB2 id:b\n",
        "",
        3,
        Went::Near(1),
    ),
    (
        "x K id:a\nx B\nC\n",
        "",
        "x K\nC\nx B id:a\n",
        "",
        2,
        Went::Near(0),
    ),
    (
        "U\nx K id:a\nx B\n",
        "",
        "x B id:a\nU\nx K\n",
        "",
        3,
        Went::Near(2),
    ),
    (
        "x K id:a\nU\nx B\n",
        "",
        "U\nx B id:a\nx K\n",
        "",
        3,
        Went::Near(2),
    ),
    (
        "S\nK id:a\nx B\nT\nM id:m\n",
        "",
        "K2 id:a\nS\nC\nM2 id:m\nT\n",
        "",
        3,
        Went::Near(2),
    ),
    ("K id:a\nB\n", "", "B2\nN\n", "x K id:a\n", 2, Went::Near(1)),
    ("B\nC\n", "x A id:a\n", "A id:a\nB2\n", "", 2, Went::Near(1)),
    (
        "K id:a\nB\nM\n",
        "",
        "B2\nN\nM\nK2 id:a\nW id:a\n",
        "",
        2,
        Went::Near(1),
    ),
    ("T\nB\nM\nT\n", "", "B2\nN\nM\nT\n", "", 2, Went::Near(1)),
    ("x K\nB\nC\n", "", "B2\nN\nC\n", "x K\n", 2, Went::Near(1)),
    ("B\nC\n", "x A\n", "x A\nB2\n", "", 2, Went::Near(1)),
    (
        "x A\nD\n",
        "x B\nx C\nx A\n",
        "x A2\nD\n",
        "x C\nx B\nx A\n",
        1,
        Went::Near(0),
    ),
    (
        "x Q\nD\n",
        "x B\nx C\nx A\n",
        "x Q2\nD\n",
        "x C\nx B\nx A\n",
        1,
        Went::To(0),
    ),
    (
        "a id:a\nb id:b\nL\nZ\n",
        "",
        "b2 id:b\na2 id:a\nL2\nZ\n",
        "",
        3,
        Went::Near(2),
    ),
    // A line that moved without an id, or has a twin id, pairs nothing and
    // is not shown gone.
    ("A\nB\nC\n", "", "C\nA\nB\n", "", 1, Went::Unknown),
    (
        "A id:a\nB id:a\nC\n",
        "",
        "C\nA2 id:a\nB id:a\n",
        "",
        1,
        Went::Unknown,
    ),
    // Ids that differ say it is another task, and a line that lost its id
    // is the same one unless the id stands on other lines now.
    ("A id:a\nB\n", "", "A2 id:z\nB\n", "", 1, Went::Near(0)),
    ("A id:a\nB\n", "", "New\nB\n", "", 1, Went::To(0)),
    (
        "A id:a\nB\n",
        "",
        "New\nB\nD id:a\nE id:a\n",
        "",
        1,
        Went::Near(0),
    ),
    // An id moved into a run leaves the line it left gone, though the run
    // holds a task.
    (
        "S\nA\nC id:c\nT\n",
        "",
        "S\nC2 id:c\n\nT\n",
        "",
        2,
        Went::Gone,
    ),
    // The offset in a run counts the lines no id gave to another task.
    (
        "S\nA\nB id:b\nC\nT\n",
        "",
        "S\nB2 id:b\nX\nY\nZ\nT\n",
        "",
        2,
        Went::Near(2),
    ),
    // A line taken out leaves a blank one, and is gone.
    ("A\nB\nC\n", "", "A\n\nC\n", "", 2, Went::Gone),
    // A task that went to the done file is gone from the todo file, and its
    // id there is no pair for the line that took its place.
    ("A\nB\nC\n", "", "A\nC\n", "x B\n", 2, Went::Gone),
    ("A id:a\nB\n", "", "N\nB\n", "x A id:a\n", 1, Went::Near(0)),
    // A line of the other file that did not change finds no text.
    ("x A\nC\n", "x A\nx D\n", "N\nC\n", "x A\n", 1, Went::To(0)),
    // A line of only a form feed is a task to the core, as to the diff, so
    // it went to the done file and B is no pair of B2.
    ("B\n\x0c\n", "", "B2\nN\n", "\x0c\n", 1, Went::Near(0)),
    // A task moved in from the done file does not take the place of a line
    // that had no id: its id was another task's.
    (
        "A\nTail\n",
        "x B id:b\n",
        "B id:b\nTail\n",
        "",
        1,
        Went::Near(0),
    ),
    // A line kept unchanged is its own task, so its id finds the twin that
    // changed, on its line or moved; never when more than one stays untold.
    (
        "A id:b\nB id:b\n",
        "",
        "A2 id:b\nB id:b\n",
        "",
        1,
        Went::To(0),
    ),
    (
        "A id:b\nB id:b\n",
        "",
        "A id:b\nB2 id:b\n",
        "",
        2,
        Went::To(1),
    ),
    (
        "A id:b\nB id:b\n",
        "",
        "B id:b\nA2 id:b\n",
        "",
        1,
        Went::To(1),
    ),
    (
        "A id:b\nB id:b\n",
        "x C id:b\n",
        "A2 id:b\nB id:b\n",
        "x C id:b\n",
        1,
        Went::To(0),
    ),
    (
        "A id:b\nB id:b\n",
        "",
        "A2 id:b\nB id:b\nZ id:b\n",
        "",
        1,
        Went::Near(0),
    ),
    (
        "A id:b\nB id:b\n",
        "",
        "A2 id:b\nB2 id:b\n",
        "",
        1,
        Went::Near(0),
    ),
    (
        "A id:b\nB id:b\nC\n",
        "",
        "A2 id:b\nC\n",
        "",
        1,
        Went::Near(0),
    ),
];

#[test]
fn a_task_is_paired_after_an_outside_edit() {
    for (old, old_done, new, new_done, before, went) in PAIRING {
        let (old_snap, new_snap) =
            (snapshot(old, old_done, NOW), snapshot(new, new_done, NOW));
        let moves = Moves::new(&old_snap, &new_snap, None);
        let place = at(Source::Todo, before);
        let name = format!("{old:?} to {new:?}, line {before}");
        let to = match went {
            Went::To(j) => Nr::from_index(j).map(|nr| Place {
                source: Source::Todo,
                nr,
            }),
            Went::Near(_) | Went::Gone | Went::Unknown => None,
        };
        assert_eq!(moves.follow(place), to, "{name}");
        // A place is held only on its task, or on its very line when the
        // task is not told.
        let same = |now| text(&new_snap, now) == text(&old_snap, place);
        let held = moves.held(place);
        let unknown = went == Went::Unknown;
        assert!(held == to || (unknown && held.is_some_and(same)), "{name}");
        assert_eq!(moves.went(place), went, "{name}");
    }
    // The other file does not change a line of this one.
    let snap = snapshot("A\nB\n", "x C\n", NOW);
    let moves = Moves::new(&snap, &snap, None);
    assert_eq!(moves.follow(at(Source::Todo, 2)), Some(at(Source::Todo, 2)));
    // A done line follows its id only while no other line carries it that
    // the edit changed, in either file: (old todo, old done, new todo, new
    // done, where done line 1 went).
    let done = Some(at(Source::Done, 1));
    let table = [
        ("", "x A id:b\n", "", "x A2 id:b\n", done),
        ("", "x A id:b\n", "C id:b\n", "x A2 id:b\n", None),
        ("C id:b\n", "x A id:b\n", "C id:b\n", "x A2 id:b\n", done),
        ("", "x A id:b\n", "", "x A2 id:b\nx Z id:b\n", None),
        ("", "x A id:b\nx B id:b\n", "", "x A2 id:b\n", None),
    ];
    for (old_todo, old_done, todo, new_done, to) in table {
        let old = snapshot(old_todo, old_done, NOW);
        let new = snapshot(todo, new_done, NOW);
        let moves = Moves::new(&old, &new, None);
        assert_eq!(moves.follow(at(Source::Done, 1)), to, "{new_done:?}");
    }
}

fn lines(text: &str) -> Vec<Arc<[u8]>> {
    text.lines().map(|l| l.as_bytes().into()).collect()
}

fn change(
    kind: ChangeKind,
    before: Option<u32>,
    after: Option<u32>,
) -> Change {
    Change {
        kind,
        before: Vec::new(),
        after: Vec::new(),
        nr_before: before.and_then(Nr::new),
        nr_after: after.and_then(Nr::new),
        own: true,
        over: false,
        from: None,
        eol: Eol::Lf,
    }
}

fn record(pre: &str, post: &str, changes: Vec<Change>) -> UndoRecord {
    UndoRecord {
        action: "test".to_owned(),
        files: vec![FileRecord::new(
            Source::Todo,
            lines(pre),
            lines(post),
            changes,
        )],
        unwritten: None,
    }
}

/// A line that the operation moved is followed to where it went, which
/// a diff cannot tell when the line has a twin.
#[test]
fn a_moved_line_is_followed_by_its_number() {
    let (old, new) = ("A\nA\nB\n", "A\nB\nA\n");
    let rec =
        record(old, new, vec![change(ChangeKind::Moved, Some(1), Some(3))]);
    let map = Remap::new(
        &snapshot(old, "", NOW),
        &snapshot(new, "", NOW),
        Some(&rec),
    );
    assert_eq!(map.place(at(Source::Todo, 1)), at(Source::Todo, 3));
    let plain =
        Remap::new(&snapshot(old, "", NOW), &snapshot(new, "", NOW), None);
    assert_ne!(plain.place(at(Source::Todo, 1)), at(Source::Todo, 3));
}

#[test]
fn a_line_the_operation_blanked_or_removed_is_gone() {
    let (old, new) = ("A\nB\nC\n", "A\n\nC\n");
    let rec = record(
        old,
        new,
        vec![change(ChangeKind::Blanked, Some(2), Some(2))],
    );
    let map = Remap::new(
        &snapshot(old, "", NOW),
        &snapshot(new, "", NOW),
        Some(&rec),
    );
    assert_eq!(map.track(at(Source::Todo, 1)), Some(at(Source::Todo, 1)));
    assert_eq!(map.track(at(Source::Todo, 2)), None);
    assert_eq!(map.track(at(Source::Todo, 3)), Some(at(Source::Todo, 3)));
    let (old, new) = ("A\nB\nC\n", "A\nC\n");
    let rec =
        record(old, new, vec![change(ChangeKind::Removed, Some(2), None)]);
    let map = Remap::new(
        &snapshot(old, "", NOW),
        &snapshot(new, "", NOW),
        Some(&rec),
    );
    assert_eq!(map.track(at(Source::Todo, 2)), None);
    assert_eq!(map.track(at(Source::Todo, 3)), Some(at(Source::Todo, 2)));
}

/// A line that changed where it stands stays; one that another line
/// took the place of does not.
#[test]
fn a_changed_line_is_tracked_only_while_it_stands_alone() {
    let map = Remap::new(
        &snapshot("A\nB\nC\n", "", NOW),
        &snapshot("A\nB2\nC\n", "", NOW),
        None,
    );
    assert_eq!(map.track(at(Source::Todo, 2)), Some(at(Source::Todo, 2)));
    assert_eq!(map.track(at(Source::Todo, 4)), None);
}

/// The todo file before and after a write, the lines it moved (from, to)
/// or blanked, and where each line went: `0` for none.
type Written = (
    &'static str,
    &'static str,
    &'static [(u32, u32)],
    &'static [u32],
);

const WRITTEN: &[Written] = &[
    // a move past a twin: the twin takes the place the moved line left
    ("A\nX\nX\nB\n", "A\nX\nB\nX\n", &[(2, 4)], &[1, 4, 2, 3]),
    // twins blanked on both sides, above, below, and two of three
    (
        "A\nB\nB\nB\nC\n",
        "A\n\nB\n\nC\n",
        &[(2, 0), (4, 0)],
        &[1, 0, 3, 0, 5],
    ),
    ("A\nB\nB\nC\n", "A\n\nB\nC\n", &[(2, 0)], &[1, 0, 3, 4]),
    ("A\nB\nB\nC\n", "A\nB\n\nC\n", &[(3, 0)], &[1, 2, 0, 4]),
    (
        "B\nB\nB\nB\nB\n",
        "B\n\nB\n\nB\n",
        &[(2, 0), (4, 0)],
        &[1, 0, 3, 0, 5],
    ),
];

/// Every line a write kept is followed exactly, twinned or not: a moved or
/// blanked twin takes no other line's place.
#[test]
fn a_written_twin_is_followed_exactly() {
    for &(old, new, wrote, want) in WRITTEN {
        let changes = wrote
            .iter()
            .map(|&(from, to)| match to {
                0 => change(ChangeKind::Blanked, Some(from), Some(from)),
                _ => change(ChangeKind::Moved, Some(from), Some(to)),
            })
            .collect();
        let rec = record(old, new, changes);
        let map = Remap::new(
            &snapshot(old, "", NOW),
            &snapshot(new, "", NOW),
            Some(&rec),
        );
        let went: Vec<u32> = (1..=want.len())
            .map(|n| {
                let nr = u32::try_from(n).unwrap_or_default();
                map.track(at(Source::Todo, nr)).map_or(0, |p| p.nr.get())
            })
            .collect();
        assert_eq!(went, want, "{old:?} to {new:?}");
    }
}

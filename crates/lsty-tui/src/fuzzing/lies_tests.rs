use std::collections::HashMap;

use lsty_core::{
    dates::Date,
    errs::{
        Back, Before, Clause as C, Fixed, Of as O, Reach, Screen, Shown,
        Source,
    },
};

use super::{At, Lie, List, found, other_row, spoken_of, told_of};
use crate::fuzzing::{
    Files, Press, Rows,
    said::typed::{file, fixed, id, of, pri, read, row, task_words},
};

/// A press over the rows `rows` of `files`, that acted on the lines `seen`.
fn press<'a>(
    rows: &'a Rows,
    files: &'a Files,
    seen: &'a [(usize, usize)],
) -> Press<'a> {
    Press {
        said: read([]),
        was: rows,
        listed: files,
        closed: None,
        over: &[],
        rows: &[],
        seen,
        aim: None,
        runs: None,
        colon: false,
        ranged: None,
        today: Date::parse("2026-09-30").unwrap(),
        name: "",
        files: [files; 2],
        moved: [&[]; 2],
        pairs: &[],
        onto: &[],
        typed: false,
        draft: None,
        staged: None,
        archives: false,
    }
}

/// Six rows: twins of `id:x`, two plain tasks, `id:x` done, and one more.
fn list() -> (Files, Rows) {
    let files: Files = [
        b"a id:x\na id:x\nb\nc\nx 2026-09-30 a id:x\nd".to_vec(),
        Vec::new(),
    ];
    let rows = HashMap::from([
        (1, (0, 0)),
        (2, (0, 1)),
        (3, (0, 2)),
        (4, (0, 3)),
        (5, (0, 4)),
        (6, (0, 5)),
    ]);
    (files, rows)
}

/// The name lie of a task names the nearest row the press does not speak
/// of: not its own, nor a twin's with the same words or id (the same
/// task), nor one another clause or the screen words name, nor one the key
/// acted on. Typed text said to find no task is said to find a held id,
/// else a row.
#[test]
fn a_name_lie_names_a_row_not_spoken_of() {
    let (files, rows) = list();
    let other = |said: &[C], seen, near| {
        let truth: Vec<_> = said.iter().cloned().map(Into::into).collect();
        let press = press(&rows, &files, seen);
        other_row(near, &spoken_of(&truth, &press, &rows), &press, &rows)
    };
    let closed =
        C::Screen(Screen::Closed(Shown::Row(1), Reach::Key(Before::Esc(0))));
    assert_eq!(other(&[closed], &[], 1), Some(3));
    let id = || C::Of(id("x"), O::Line(b"a".to_vec()));
    assert_eq!(other(&[fixed(1, Fixed::Deleted)], &[], 1), Some(3));
    assert_eq!(other(&[fixed(1, Fixed::Deleted)], &[], 5), Some(4));
    assert_eq!(other(&[id()], &[], 0), Some(3));
    assert_eq!(other(&[id(), fixed(3, Fixed::Deleted)], &[], 1), Some(4));
    assert_eq!(other(&[fixed(4, Fixed::Deleted)], &[(0, 2)], 4), Some(5));
    let four = [id(), fixed(3, Fixed::Deleted), fixed(4, Fixed::Deleted)];
    assert_eq!(other(&four, &[], 1), Some(6));
    let found = |files| found(&press(&rows, files, &[]), &rows);
    assert_eq!(found(&files).as_deref(), Some("id:x"));
    let plain = [b"b".to_vec(), Vec::new()];
    assert_eq!(found(&plain).as_deref(), Some("1"));
}

/// Each part lies by its role, and each lie changes the clause: a name
/// where none was, each file, another priority, yours again and now yours
/// swapped, typed text as text that finds a task.
#[test]
fn each_part_lies_by_its_role() {
    let (files, rows) = list();
    let lies = |c: C| {
        let truth = [c.clone().into()];
        let press = press(&rows, &files, &[]);
        let about = spoken_of(&truth, &press, &rows);
        let at = At {
            press: &press,
            now: &rows,
            about: &about,
            list: List::After,
        };
        told_of(&c, None, &truth, &at)
    };
    let typed = C::NoTask("q".into());
    let held = C::NoTask("id:x".into());
    assert_eq!(lies(typed), [(Lie::NoTaskHeld, held)]);
    let names = |c| lies(c).into_iter().map(|l| l.0).collect::<Vec<_>>();
    let name = [Lie::NameId, Lie::NameRow, Lie::NameLine];
    let to_file = [Lie::FileName, Lie::FileOther];
    let moved = C::Moved {
        first: row(1),
        second: None,
        back: false,
    };
    assert_eq!(
        names(moved),
        [&name[..], &name[..2], &[Lie::MovedAsBack]].concat()
    );
    let both = C::IdInBoth("x".into(), file(Source::Todo), file(Source::Done));
    assert_eq!(
        names(both),
        [&[Lie::InBothId][..], &to_file, &to_file].concat()
    );
    let prioritized = of(1, O::Prioritized(pri(b'A')));
    let to = [Lie::PrioritizedPriority];
    assert_eq!(
        names(prioritized),
        [&to[..], &name, &[Lie::PrioritizedAsHas]].concat()
    );
    // a tag not kept: said with no value of its own, and as a word held
    let unkept = |bad: &[u8]| of(1, O::NotDates(vec![bad.to_vec()]));
    assert_eq!(
        lies(unkept(b"due:soon"))[..2],
        [
            (Lie::NotDatesToken, unkept(b"due:zzz")),
            (Lie::ValueHeld, unkept(b"a"))
        ]
    );
    // the words of a task: said as words no task has
    let done = |text| of(1, O::Done(false, task_words(text)));
    assert!(lies(done("A")).contains(&(Lie::DoneText, done("zzz"))));
    for back in [Back::YoursAgain, Back::NowYours] {
        let reopened = of(1, O::Reopened(None, Some(back)));
        let back = [Lie::YoursAgainAsTo, Lie::YoursSwapped];
        let sibling = [Lie::ReopenedAsIsDone];
        assert_eq!(
            names(reopened),
            [&name[..2], &back, &name, &sibling].concat()
        );
    }
}

/// The walk binds every field of every form by its name, or hands the
/// form whole to `unchecked`: no `_`, no name that starts with one, no `..`
/// (a lifetime `'_` binds no field).
#[test]
fn the_walk_binds_every_field() {
    let walk = include_str!("lies/parts.rs");
    let code = walk.lines().filter(|l| !l.trim_start().starts_with("//"));
    for line in code.map(|l| l.replace("'_", "")) {
        let mut words = line.split(|c: char| !c.is_alphanumeric() && c != '_');
        let unbound = words.any(|w| w.starts_with('_'));
        assert!(!unbound && !line.contains(".."), "{line}");
    }
}

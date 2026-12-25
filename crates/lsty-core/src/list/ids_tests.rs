use allocation_counter::measure;

use super::{
    LOOKED, Task,
    test_util::{snapshot, snapshot_of},
};
use crate::{
    errs::{Code, Error, Field, Id, Nr, Ref, Source},
    list::{finds_among, ids::finds},
};

struct Row {
    name: &'static str,
    todo: &'static [&'static str],
    done: &'static [&'static str],
    id: &'static str,
    /// The task found: source and NR.
    found: Option<(Source, u32)>,
    code: Option<Code>,
    refs: &'static [u32],
    ref_source: Source,
    warnings: &'static [&'static str],
}

const BASE: Row = Row {
    name: "",
    todo: &[],
    done: &[],
    id: "k",
    found: None,
    code: None,
    refs: &[],
    ref_source: Source::Todo,
    warnings: &[],
};

const ROWS: &[Row] = &[
    Row {
        name: "both files",
        todo: &["A id:k"],
        done: &["x 2026-09-28 A id:k"],
        found: Some((Source::Todo, 1)),
        warnings: &[
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
        ],
        ..BASE
    },
    Row {
        name: "two lines of the todo file",
        todo: &["A id:k", "B id:k"],
        code: Some(Code::Ambiguous),
        refs: &[1, 2],
        warnings: &["id:k is on 2 lines of todo.txt"],
        ..BASE
    },
    Row {
        name: "two lines of the done file",
        done: &["x 2026-09-28 A id:k", "x 2026-09-28 B id:k"],
        code: Some(Code::Ambiguous),
        refs: &[1, 2],
        ref_source: Source::Done,
        warnings: &["id:k is on 2 lines of done.txt"],
        ..BASE
    },
    Row {
        name: "two todo lines and a done copy are ambiguous",
        todo: &["A id:k", "B id:k"],
        done: &["x 2026-09-28 C id:k"],
        code: Some(Code::Ambiguous),
        refs: &[1, 2],
        warnings: &[
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of todo.txt",
        ],
        ..BASE
    },
    Row {
        name: "one todo line is found before twins in the done file",
        todo: &["A id:k"],
        done: &["x 2026-09-28 A id:k", "x 2026-09-28 B id:k"],
        found: Some((Source::Todo, 1)),
        warnings: &[
            "id:k is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of done.txt",
        ],
        ..BASE
    },
    Row {
        name: "an id lsty may not write finds its line but is not its id",
        todo: &["A id:old/k"],
        id: "old/k",
        found: Some((Source::Todo, 1)),
        ..BASE
    },
    Row {
        name: "unknown id",
        todo: &["A id:k"],
        id: "zz",
        code: Some(Code::NoTask),
        ..BASE
    },
    Row {
        name: "an id is case sensitive",
        todo: &["A id:k"],
        id: "K",
        code: Some(Code::NoTask),
        ..BASE
    },
    Row {
        name: "one line",
        todo: &["A", "B id:k"],
        found: Some((Source::Todo, 2)),
        ..BASE
    },
    Row {
        name: "an id in the done file only",
        done: &["x 2026-09-28 A id:k"],
        found: Some((Source::Done, 1)),
        ..BASE
    },
];

fn refs_of(err: &Error) -> Vec<(u32, Source)> {
    let Some(Field::Refs(refs)) = err.field("refs") else {
        return Vec::new();
    };
    refs.iter().map(|r| (r.nr.get(), r.source)).collect()
}

#[test]
fn by_id_and_warnings() {
    for row in ROWS {
        let snap = snapshot(row.todo, row.done);
        assert_eq!(
            snap.warnings().collect::<Vec<_>>(),
            row.warnings,
            "{}",
            row.name
        );
        match (snap.by_id(row.id), row.code) {
            (Ok(task), None) => {
                assert_eq!(
                    Some((task.source(), task.nr().get())),
                    row.found,
                    "{}",
                    row.name
                );
            }
            (Err(err), Some(code)) => {
                assert_eq!(err.code(), code, "{}", row.name);
                let want: Vec<(u32, Source)> =
                    row.refs.iter().map(|&n| (n, row.ref_source)).collect();
                assert_eq!(refs_of(&err), want, "{}", row.name);
            }
            (got, _) => panic!("{}: {:?}", row.name, got.map(Task::nr)),
        }
        // The id lsty names a task by is one lsty may write that finds it.
        for task in snap.tasks() {
            let finds = snap.id_text(task).is_some_and(|id| {
                Id::is_valid(id)
                    && snap.by_id(id).ok().map(Task::task_id)
                        == Some(task.task_id())
            });
            assert_eq!(snap.found_id(task).is_some(), finds, "{}", row.name);
        }
    }
}

#[test]
fn error_fields() {
    let snap = snapshot(&["A id:k", "B id:k"], &[]);
    let err = snap.by_id("k").expect_err("ambiguous");
    let fields: Vec<_> = err.fields().collect();
    assert_eq!(fields.len(), 2);
    assert!(fields.contains(&("id", &Field::Str("k".into()))));
    let want = [1, 2].map(|n| Ref {
        nr: Nr::new(n).expect("nr"),
        source: Source::Todo,
        id: None,
    });
    assert!(fields.contains(&("refs", &Field::Refs(want.to_vec()))));
    let err = snap.by_id("zz").expect_err("missing");
    let fields: Vec<_> = err.fields().collect();
    assert_eq!(fields, [("id", &Field::Str("zz".into()))]);
}

#[test]
fn error_messages() {
    let snap = snapshot(&["A id:k", "B id:k"], &[]);
    let err = snap.by_id("k").expect_err("ambiguous");
    assert_eq!(err.message(), "id:k is on 2 lines");
    let err = snap.by_id("zz").expect_err("missing");
    assert_eq!(err.message(), "no task id:zz");
}

#[test]
fn warnings_for_tasks_that_carry_the_id() {
    let snap = snapshot(
        &["A id:k", "B id:k", "C id:m", "D id:n", "E id:n"],
        &["x 2026-09-28 F id:m"],
    );
    let pick = |nrs: &[usize]| {
        let tasks = nrs.iter().filter_map(|&i| snap.tasks().get(i));
        let said = snap.warnings_for(tasks);
        said.map(|m| m.text()).collect::<Vec<_>>()
    };
    assert_eq!(pick(&[0]), ["id:k is on 2 lines of todo.txt"]);
    assert_eq!(
        pick(&[2, 3]),
        [
            "id:m is in todo.txt and done.txt; using the todo.txt copy",
            "id:n is on 2 lines of todo.txt",
        ]
    );
    assert_eq!(pick(&[]).len(), 0);
    // A task without an id costs its question nothing: no name of a file
    // is made and no line is looked at.
    let plain = snapshot(&["A", "B"], &["x 2026-09-28 C"]);
    let asked = measure(|| {
        assert_eq!(plain.warnings_for(plain.tasks()).count(), 0);
    });
    assert_eq!(asked.count_total, 0);
    LOOKED.set(0);
    assert!(plain.tasks().iter().all(|t| plain.found_id(t).is_none()));
    assert_eq!(LOOKED.get(), 0);
}

#[test]
fn warnings_come_in_a_fixed_order() {
    let snap = snapshot(
        &["A id:k", "B id:k", "C id:m"],
        &["x 2026-09-28 F id:m", "x 2026-09-28 G id:m"],
    );
    assert_eq!(
        snap.warnings().collect::<Vec<_>>(),
        [
            "id:m is in todo.txt and done.txt; using the todo.txt copy",
            "id:k is on 2 lines of todo.txt",
            "id:m is on 2 lines of done.txt",
        ]
    );
}

#[test]
fn ids_that_are_not_text_are_found_by_bytes() {
    let snap = snapshot_of(b"A id:\xff\xfe\nB dep:\xff\xfe\n");
    let task = snap.by_id(b"\xff\xfe").expect("task");
    assert_eq!(task.nr().get(), 1);
    assert!(snap.tasks().get(1).is_some_and(Task::blocked));
}

#[test]
fn an_id_is_in_use_on_any_id_tag_of_either_file() {
    let snap = snapshot(
        &["A id:aaaa", "B id:bbbb id:cccc", "C"],
        &["x 2026-09-01 Z id:dddd id:eeee id:ffff"],
    );
    for id in ["aaaa", "bbbb", "cccc", "dddd", "eeee", "ffff"] {
        assert!(snap.id_in_use(id.as_bytes()), "{id}");
    }
    for id in ["", "aaa", "aaaaa", "gggg"] {
        assert!(!snap.id_in_use(id.as_bytes()), "{id}");
    }
}

/// Every line of an id is found in each file, however long its run in
/// the index and whatever ids sort beside it.
#[test]
fn with_id_finds_every_line_of_an_id_in_each_file() {
    for (todo, done) in (0..=9).flat_map(|t| [0, 1, 4].map(|d| (t, d))) {
        let k = |line: &'static str, n| std::iter::repeat_n(line, n);
        let todo_lines: Vec<&str> = ["A id:a"]
            .into_iter()
            .chain(k("K id:k", todo))
            .chain(["Z id:z"])
            .collect();
        let done_lines: Vec<&str> = k("x 2026-09-01 K id:k", done).collect();
        let snap = snapshot(&todo_lines, &done_lines);
        let held = |id: &str| {
            let tasks = snap.tasks_with_id(id.as_bytes());
            let mut n = [0, 0];
            tasks.for_each(|t| n[t.source().pick(0, 1)] += 1);
            n
        };
        assert_eq!(held("k"), [todo, done], "{todo} {done}");
        for (id, n) in [("a", [1, 0]), ("j", [0, 0]), ("z", [1, 0])] {
            assert_eq!(held(id), n, "{id}");
            let run = snap.id_run(id.as_bytes()).map(|(_, n)| n);
            assert_eq!(run.unwrap_or_default(), n, "{id}");
        }
        let (first, n) = snap.id_run(b"k").unzip();
        assert_eq!(n.unwrap_or_default(), [todo, done], "{todo} {done}");
        let tasks = snap.tasks_with_id(b"k").map(Task::task_id).next();
        assert_eq!(
            first.and_then(|i| snap.tasks.get(i)).map(Task::task_id),
            tasks
        );
    }
}

/// `finds_among` is `finds` by counts: for a line of each file, with up to
/// two other lines of each file that carry its id.
#[test]
fn finds_among_counts_what_finds_walks() {
    for own in [Source::Todo, Source::Done] {
        for others in (0..=2).flat_map(|t| [0, 1, 2].map(|d| [t, d])) {
            let file = |source: Source| {
                let mine = usize::from(source == own);
                (0..others[source.pick(0, 1)] + mine).map(move |n| (source, n))
            };
            let held: Vec<_> =
                file(Source::Todo).chain(file(Source::Done)).collect();
            let walked = finds((own, 0), &held, |(source, _)| source);
            assert_eq!(finds_among(own, others), walked, "{own:?} {others:?}");
        }
    }
}

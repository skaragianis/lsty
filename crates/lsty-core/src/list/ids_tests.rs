use allocation_counter::measure;

use super::{
    LOOKED, Task,
    test_util::{snapshot, snapshot_of},
};
use crate::{
    errs::{Code, Error, Field, Id, Nr, Ref, Source},
    list::{Reach, TaskId, finds_among, ids::finds, reach::Found, seeded},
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

/// The lines of the todo file and of the done file, a task (its place in
/// both files), and whether `lsty id` is known to refuse it a new id. `a/k`
/// draws `nazm`, and `a` draws `bzzn`.
type Renewal = (
    &'static [&'static str],
    &'static [&'static str],
    usize,
    bool,
);

const RENEWALS: &[Renewal] = &[
    (&["A id:a/k dep:nazm"], &[], 0, true),
    // past another name as long, on its own line or on one before it
    (
        &["A id:a/k dep:q", "Q id:q dep:zzzz dep:r"],
        &["x R id:r dep:yyyy dep:nazm"],
        0,
        true,
    ),
    // named on no way from the task, which leads to another name as long
    (
        &["A id:a/k dep:q", "Q id:q dep:zzzz", "R dep:nazm"],
        &[],
        0,
        false,
    ),
    // named by one that waits for the task already: nothing is closed
    (&["A dep:bzzn dep:a id:a", "B id:a"], &[], 0, false),
    // the first line of an id alone draws a known one
    (&["A dep:bzzn id:a", "B id:a dep:bzzn"], &[], 0, true),
    (&["A dep:bzzn id:a", "B id:a dep:bzzn"], &[], 1, false),
    // and only where no id finds it
    (&["A id:a dep:bzzn"], &[], 0, false),
    (&["A dep:bzzn"], &[], 0, false),
    (&["B id:a/k"], &["x A id:a/k dep:nazm"], 1, false),
    // named past a fork, by a task that waits for this one already or not
    (
        &["A id:a/k dep:q dep:r", "Q id:q", "R id:r dep:nazm"],
        &[],
        0,
        true,
    ),
    (
        &["A id:a/k dep:q", "Q id:q dep:a/k dep:nazm"],
        &[],
        0,
        false,
    ),
    // the second draw is `cy00`, the third `zx10`: drawn where a line has
    // those before it, as its first `id:` or a later one
    (&["A id:a/k dep:cy00"], &[], 0, false),
    (&["A id:a/k dep:cy00", "N id:nazm"], &[], 0, true),
    (&["A id:a/k dep:nazm", "N id:n id:nazm"], &[], 0, false),
    (&["A id:a/k dep:cy00", "N id:n id:nazm"], &[], 0, true),
    (
        &["A id:a/k dep:zx10", "N id:nazm", "C id:cy00"],
        &[],
        0,
        true,
    ),
];

#[test]
fn a_new_id_is_known_to_close_a_loop() {
    for &(todo, done, at, want) in RENEWALS {
        let snap = snapshot(todo, done);
        let loops = snap.renewal_loops(&snap.tasks()[at], &Reach::default());
        assert_eq!(loops, want, "{todo:?} {done:?} {at}");
    }
    // the first ids it would draw are taken: after 16 of them it draws a
    // longer one
    for (taken, want) in [(15, true), (16, false)] {
        let mut ids = seeded(b"a/k");
        let lines = (0..taken).map(|_| format!("T id:{}", ids(4)));
        let mut lines: Vec<String> = lines.collect();
        lines.push(format!("A id:a/k dep:{}", ids(4)));
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let snap = snapshot(&lines, &[]);
        let task = &snap.tasks()[taken];
        let loops = snap.renewal_loops(task, &Reach::default());
        assert_eq!(loops, want, "{taken}");
    }
}

/// A walk finds each task once, whichever line of the list it is on, and at
/// most 64 besides its own: the first few, and those behind 20 others.
#[test]
fn a_walk_finds_each_task_once() {
    let many: Vec<usize> = (1..=70).collect();
    // the tasks of the list, the walk's own, those it is led to and those
    // of them it finds
    let walks: [(_, _, &[_], &[_]); 7] = [
        (200, 7, &[8, 7, 9, 8], &[8, 9]),
        (2048, 0, &[2047, 0], &[2047]),
        // tasks 2048 lines apart are told from each other
        (2049, 0, &[2048, 0], &[2048]),
        (2049, 2048, &[0, 2048], &[0]),
        (9000, 3, &[2051, 4099, 3, 2051, 4100], &[2051, 4099, 4100]),
        (200, 0, &many, &many),
        (9000, 0, &many, &many),
    ];
    for (tasks, own, waits, want) in walks {
        for others in [100..100, 100..120] {
            let task = |index| TaskId::new(index, 0);
            let led = others.clone().chain(waits.iter().copied());
            let led: Vec<TaskId> = led.map(task).collect();
            let mut found = Found::new(task(own), tasks);
            let all = others.clone().chain(want.iter().copied());
            let mut all: Vec<usize> =
                std::iter::once(own).chain(all).collect();
            all.truncate(65);
            // led there again, it finds nothing more
            for _ in 0..2 {
                found.add(&led);
                let got: Vec<usize> =
                    (0..).map_while(|at| found.get(at)).collect();
                assert_eq!(got, all, "{tasks} {own} {others:?}");
            }
        }
    }
}

/// Whether a new id of `A` is known to close a loop, and the lines looked at:
/// `n` tasks come after it, the last of which closes the loop; each of the
/// `side` that `A` waits for besides waits for the last too. Every task but
/// the last waits for the first five again.
fn asked(n: usize, side: usize, reach: &Reach) -> (bool, usize) {
    let sides = (0..side).map(|i| format!(" dep:s{i}"));
    let first = format!("A id:a/k{} dep:c1", sides.collect::<String>());
    let sides = (0..side).map(|i| format!("S id:s{i} dep:c{n}"));
    let again = "dep:c1 dep:c2 dep:c3 dep:c4 dep:c5";
    let chain = (1..n).map(|i| format!("C id:c{i} dep:c{} {again}", i + 1));
    let last = format!("C id:c{n} dep:nazm");
    let lines = [first].into_iter().chain(sides).chain(chain);
    let lines: Vec<String> = lines.chain([last]).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let snap = snapshot(&lines, &[]);
    LOOKED.set(0);
    (snap.renewal_loops(&snap.tasks()[0], reach), LOOKED.get())
}

/// Past the room of a command nothing is known, and no line is looked at.
#[test]
fn a_new_id_is_asked_within_the_room() {
    for (n, side, want) in [(60, 0, true), (61, 0, false), (1, 40, true)] {
        let (loops, _) = asked(n, side, &Reach::default());
        assert_eq!(loops, want, "{n} {side}");
    }
    // a loop one step away is known beside a chain that takes all the room
    for deps in ["dep:n dep:c1", "dep:c1 dep:n"] {
        let near = [format!("A id:a/k {deps}"), "N id:n dep:nazm".into()];
        let chain = (1..=60).map(|i| format!("C id:c{i} dep:c{}", i + 1));
        let lines: Vec<String> = near.into_iter().chain(chain).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let snap = snapshot(&lines, &[]);
        let task = &snap.tasks()[0];
        assert!(snap.renewal_loops(task, &Reach::default()), "{deps}");
    }
    // one room for all: a later line of an id takes nothing of it, and a line
    // whose new id nobody names takes the draw alone, however long a chain
    // they lead to
    let reach = Reach::default();
    let chain = (1..=70).map(|i| format!("C id:c{i} dep:c{}", i + 1));
    let first = ["A id:a", "B id:a dep:c1", "D id:d/k dep:zzzz dep:c1"];
    let first = first.map(String::from).into_iter();
    let lines: Vec<String> = first.chain(chain).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let snap = snapshot(&lines, &[]);
    let known = |at: usize| snap.renewal_loops(&snap.tasks()[at], &reach);
    assert_eq!([1, 2].map(known), [false; 2]);
    // 3 are left after this one, too few to draw an id
    assert!(asked(53, 0, &reach).0);
    let alone = snapshot(&["A id:a/k dep:nazm"], &[]);
    let alone = |reach: &Reach| {
        LOOKED.set(0);
        let loops = alone.renewal_loops(&alone.tasks()[0], reach);
        (loops, LOOKED.get())
    };
    assert_eq!(alone(&Reach::default()), (true, 2));
    let left = [alone(&reach), asked(1, 0, &reach), alone(&reach)];
    assert_eq!(left, [(false, 1), (false, 0), (false, 0)]);
}

/// What it costs to know it. No line is looked at but one that names in
/// vain an id as long as a drawn one, and only such a name has the id drawn.
#[test]
fn a_new_id_is_drawn_only_for_a_name_as_long() {
    let reach = Reach::default();
    // the lines looked at; nothing is allocated
    let lists: [(&[&str], _); 8] = [
        (&["A id:a/k", "R dep:nazm"], 0),
        (&["A id:a/k dep:b", "B id:b"], 0),
        (&["A id:a/k dep:longer"], 0),
        (&["A id:a/k dep:b", "B id:b", "R dep:nazm"], 0),
        (&["A id:a/k dep:b", "B id:b dep:longer"], 0),
        (&["A id:a/k dep:zzzz"], 2),
        // each task once, on a loop too
        (
            &[
                "A id:a/k dep:b dep:c",
                "B id:b dep:c",
                "C id:c dep:a/k",
                "R dep:q",
            ],
            0,
        ),
        // the second line of an id takes nothing, nor looks at each other
        (&["A id:a/k dep:zzzz"; 40], 0),
    ];
    for (list, want) in lists {
        let snap = snapshot(list, &[]);
        LOOKED.set(0);
        let at = usize::from(list.len() == 40);
        let cost = measure(|| {
            assert!(!snap.renewal_loops(&snap.tasks()[at], &reach));
        });
        assert_eq!((LOOKED.get(), cost.count_total), (want, 0), "{list:?}");
    }
    // 1, 1, 4 and 2 of the room are taken
    assert!(asked(52, 0, &reach).0);
    // a wide fork allocates nothing either; past 2048 tasks it does once
    for (n, want) in [(2046, 0), (2047, 1)] {
        let deps = (0..n).map(|i| format!(" dep:s{i}"));
        let first = format!("A id:a/k{}", deps.collect::<String>());
        let wide = (0..n).map(|i| format!("S id:s{i}"));
        let wide: Vec<String> =
            wide.chain([first, "R dep:q".into()]).collect();
        let wide: Vec<&str> = wide.iter().map(String::as_str).collect();
        let snap = snapshot(&wide, &[]);
        let task = &snap.tasks()[n];
        let cost = measure(|| {
            assert!(!snap.renewal_loops(task, &Reach::default()));
        });
        assert_eq!(cost.count_total, want, "{n}");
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

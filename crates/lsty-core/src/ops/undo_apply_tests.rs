use std::{collections::HashMap, fmt, fs};

use super::{
    AddParams, Back, Change, ChangeKind, ClaimOpts, DoOpts, Env, FileRecord,
    Grant, Outcome, PriPair, Target, Toggle, UndoRecord, add, archive, del,
    dep, down, finish, id, parse_refs, pri, redo, reopen, replace, restore,
    test_util::{Dir, Order, folder, lines, shared},
    undep, undo, up,
};
use crate::{
    errs::{Code, Error, FoundId, Lsty, Nr, Result, Source, Way},
    list::Task,
    todotxt::{Id, Priority},
};

pub(super) fn undo_it(env: &Env<'_>, rec: &UndoRecord) -> Result<()> {
    undo(env, rec).map(drop)
}

/// A list where an archive compacted two blank lines.
fn archived(dir: &Dir) -> UndoRecord {
    let mut outcome = archive(&dir.env()).expect("archive");
    outcome.take_undo().expect("record")
}

const ARCHIVE_TODO: &[&str] =
    &["A", "x 2026-09-01 D1", "B", "", "x 2026-09-02 D2", "C"];
const ARCHIVE_DONE: &[&str] = &["x 2026-08-01 Old"];

struct Case {
    name: &'static str,
    todo: &'static str,
    done: &'static str,
    want_todo: &'static [&'static str],
    want_done: &'static [&'static str],
}

const ARCHIVE_CASES: &[Case] = &[
    Case {
        name: "compacted archive",
        todo: "",
        done: "",
        want_todo: &["A", "x 2026-09-01 D1", "B", "x 2026-09-02 D2", "C"],
        want_done: &["x 2026-08-01 Old"],
    },
    Case {
        name: "other line in the todo file",
        todo: "A\nB +t\nC\n",
        done: "",
        want_todo: &["A", "x 2026-09-01 D1", "x 2026-09-02 D2", "B +t", "C"],
        want_done: &["x 2026-08-01 Old"],
    },
    Case {
        name: "other line in the done file",
        todo: "",
        done: "x 2026-08-01 Old +t\nx 2026-09-01 D1\nx 2026-09-02 D2\n",
        want_todo: &["A", "x 2026-09-01 D1", "B", "x 2026-09-02 D2", "C"],
        want_done: &["x 2026-08-01 Old +t"],
    },
];

pub(super) fn outside(dir: &Dir, todo: &str, done: &str) {
    if !todo.is_empty() {
        fs::write(&dir.found.todo, todo).expect("write todo");
    }
    if !done.is_empty() {
        fs::write(&dir.found.done, done).expect("write done");
    }
}

#[test]
fn undoing_an_archive_returns_the_lines() {
    for case in ARCHIVE_CASES {
        let dir = folder(lines(ARCHIVE_TODO), Some(&lines(ARCHIVE_DONE)));
        let rec = archived(&dir);
        outside(&dir, case.todo, case.done);
        undo_it(&dir.env(), &rec).expect(case.name);
        assert_eq!(dir.todo(), lines(case.want_todo), "{}", case.name);
        assert_eq!(dir.done(), lines(case.want_done), "{}", case.name);
    }
    // the blank line stays out, so the undo cannot give the archive again
    let dir = folder("A\n\nx 2026-09-01 D1\nB", None);
    let rec = archived(&dir);
    let undone = undo(&dir.env(), &rec).expect("undo").take_undo();
    let back = undone.expect("record").keep_back(rec);
    assert!(matches!(back, Back::Held(_)));
}

#[test]
fn a_changed_done_line_refuses_the_undo_of_an_archive() {
    let dir = folder(lines(ARCHIVE_TODO), Some(&lines(ARCHIVE_DONE)));
    let rec = archived(&dir);
    outside(
        &dir,
        "",
        &lines(&["x 2026-08-01 Old", "x 2026-09-01 D1 +t", "x 2026-09-02 D2"]),
    );
    let (todo, done) = (dir.todo(), dir.done());
    let err = undo_it(&dir.env(), &rec).expect_err("refused");
    assert_eq!(err.code(), Code::ExpectMismatch);
    assert_eq!(err.message(), "can't undo: the list changed — look again");
    assert_eq!((dir.todo(), dir.done()), (todo, done), "wrote");
}

pub(super) fn target(arg: &str) -> Vec<Target> {
    parse_refs(arg).expect("reference")
}

/// The files the undo renames over, in order, and its record.
fn renamed_by_undo(dir: &Dir, rec: &UndoRecord) -> (Vec<String>, UndoRecord) {
    let order = Order::default();
    let mut env = dir.env();
    env.hooks = &order;
    let undone = undo(&env, rec).expect("undo").take_undo();
    (order.seen.take(), undone.expect("record"))
}

/// All an undo of `rec` goes by.
fn told(rec: &UndoRecord) -> (&str, Vec<impl PartialEq + fmt::Debug + '_>) {
    let files = rec.files.iter().map(|f| {
        let lines = [f.pre(), f.post(), &f.elsewhere];
        (f.source, lines, &f.changes, f.open_end)
    });
    (&rec.action, files.collect())
}

/// What `run` wrote, undone: the files then and the record of the undo.
fn redone(
    todo: &str,
    done: Option<&str>,
    run: Run,
) -> (Dir, Option<UndoRecord>) {
    let mut dir = folder(todo, done);
    dir.config.auto_archive = true;
    let rec = run(&dir.env()).take_undo().expect("record");
    let undone = undo(&dir.env(), &rec).expect("undo").take_undo();
    (dir, undone)
}

/// Asserts that `undone`, the record of the undo of `rec`, gives `rec` again
/// without a line of `rec` held beside it.
fn turns_back(undone: &UndoRecord, rec: &UndoRecord) {
    let back = undone.keep_back(rec.clone());
    assert!(matches!(back, Back::Told(_)), "{:?}", told(rec));
    assert_eq!(told(&undone.clone().turned_back(back)), told(rec));
}

#[test]
fn an_undo_writes_the_file_the_lines_return_to_first() {
    let mut auto = folder("A rec:1w\nB\n", None);
    auto.config.auto_archive = true;
    let mut outcome =
        finish(&auto.env(), &target("1,2"), DoOpts::default()).expect("do");
    let kept = folder("A\n", Some("x 2026-09-01 Old\n"));
    let mut restored =
        restore(&kept.env(), &target("done:1"), ClaimOpts::default())
            .expect("restore");
    // a half move finished beside a task reopened in place
    let half_kept =
        folder("B id:b\nx 2026-09-29 C\n", Some("x 2026-09-29 B id:b\n"));
    let mut reopened =
        reopen(&half_kept.env(), &target("done:1,2"), ClaimOpts::default())
            .expect("reopen");
    // a redo: beside the next occurrence, of two tasks in another order,
    // over an older half, and of a delete and a new id in both files
    let done: Run =
        |env| finish(env, &target("1"), DoOpts::default()).expect("do");
    let (weekly, next) = redone("A rec:1w due:2026-09-29\nB\n", None, done);
    let (waits, two) =
        redone("A rec:1w due:2026-09-29 dep:c\nB dep:c\n", None, |env| {
            finish(env, &target("2,1"), DoOpts::default()).expect("do")
        });
    let (halved, half) = redone(
        "A id:a started:2026-09-29T0800Z\nB\n",
        Some("x 2026-09-29 A id:a\n"),
        done,
    );
    let (cut, both) = redone("A\n", Some("x 2026-09-01 pri:B\n"), |env| {
        del(env, &target("1,done:1"), ClaimOpts::default()).expect("del")
    });
    let (named, neither) =
        redone("A id:a/b\n", Some("x 2026-09-01 B dep:a/b\n"), |env| {
            id(env, &target("1"), None).expect("id")
        });
    // files that ended without a newline: the todo file, its last line moved;
    // the done file; both, the last line of each deleted
    let old = "x 2026-09-01 pri:B";
    let (tail, first) = redone("A\nB", None, |env| {
        finish(env, &target("2"), DoOpts::default()).expect("do")
    });
    let (below, second) = redone("A\nB\n", Some(old), done);
    let (ends, third) = redone("A\nB", Some(old), |env| {
        del(env, &target("2,done:1"), ClaimOpts::default()).expect("del")
    });
    let rows = [
        (&tail, first, ["done.txt", "todo.txt"]),
        (&below, second, ["done.txt", "todo.txt"]),
        (&ends, third, ["todo.txt", "done.txt"]),
        (&weekly, next, ["done.txt", "todo.txt"]),
        (&waits, two, ["done.txt", "todo.txt"]),
        (&halved, half, ["done.txt", "todo.txt"]),
        (&cut, both, ["todo.txt", "done.txt"]),
        (&named, neither, ["todo.txt", "done.txt"]),
        (&auto, outcome.take_undo(), ["todo.txt", "done.txt"]),
        (&kept, restored.take_undo(), ["done.txt", "todo.txt"]),
        (&half_kept, reopened.take_undo(), ["done.txt", "todo.txt"]),
    ];
    for (dir, rec, want) in rows {
        let rec = rec.expect("record");
        let (order, undone) = renamed_by_undo(dir, &rec);
        assert_eq!(order, want);
        turns_back(&undone, &rec);
        turns_back(&renamed_by_undo(dir, &undone).1, &undone);
    }
}

#[test]
fn an_undo_takes_a_wont_do_back() {
    let dir = folder("A rec:1w\nB\n", None);
    let opts = DoOpts {
        wontdo: true,
        ..DoOpts::default()
    };
    let mut done = finish(&dir.env(), &target("1"), opts).expect("wontdo");
    assert_eq!(dir.todo(), "x 2026-09-29 A rec:1w wontdo:true\nB\n");
    let rec = done.take_undo().expect("record");
    undo_it(&dir.env(), &rec).expect("undo");
    assert_eq!(dir.todo(), "A rec:1w\nB\n");
}

/// A write, undone and redone: the lists before it, the write, the todo
/// list after, the lines another writer adds below it before the undo, and
/// the loop the undo and the redo are refused for, if they are.
type Redone = (
    &'static str,
    Option<&'static str>,
    Run,
    &'static str,
    &'static str,
    [&'static str; 2],
);

/// A write that stops a claim gives it back on undo and stops it on redo.
/// An undo that would bring a loop back is refused and names it by the lines
/// as they stand; a move undone or redone keeps its task, so a loop it
/// carries refuses it only when the task would come back open.
const REDONE: [Redone; 14] = [
    ("A\nB\n", None, pri_b, "A\n(A) B\n", "", ["", ""]),
    (
        "A id:a\nB id:b started:2026-09-29T0800Z owner:agent1\n",
        None,
        |env| dep(env, &target("2"), &target("1"), None).expect("dep"),
        "A id:a\nB id:b dep:a\n",
        "",
        ["", ""],
    ),
    (
        "A id:a dep:b\nB id:b dep:c\nC id:c dep:d\nD id:d dep:c dep:a\n",
        None,
        two_undeps,
        "A id:a\nB id:b dep:c\nC id:c\nD id:d dep:c dep:a\n",
        "",
        ["1 → 2 → 3 → 4 → 1 would be", ""],
    ),
    (
        "C id:c dep:d\nD id:d dep:c dep:a\nA id:a dep:b\nB id:b dep:c\n",
        None,
        two_undeps,
        "C id:c\nD id:d dep:c dep:a\nA id:a\nB id:b dep:c\n",
        "",
        ["1 → 2 → 1 would be", ""],
    ),
    (
        "A id:a dep:b dep:d\nB id:b dep:a dep:c\nC id:c dep:a\nD id:d dep:b\n",
        None,
        |env| undep(env, &target("2,3,4"), &target("1,2")).expect("undep"),
        "A id:a dep:b dep:d\nB id:b dep:c\nC id:c\nD id:d\n",
        "",
        ["2 → 1 → 2 would be", ""],
    ),
    (
        "A id:a dep:b dep:d\nC id:c dep:a\nD id:d dep:b\nB id:b dep:a dep:c\n",
        None,
        |env| undep(env, &target("2,3,4"), &target("1,4")).expect("undep"),
        "A id:a dep:b dep:d\nC id:c\nD id:d\nB id:b dep:c\n",
        "",
        ["2 → 1 → 4 → 2 would be", ""],
    ),
    // a done task blocks nothing: its wait goes and comes back as it was
    (
        "x 2026-09-01 R id:p dep:p\nx 2026-09-01 S\n",
        None,
        |env| archive(env).expect("archive"),
        "",
        "",
        ["", ""],
    ),
    // the loop another writer made through the archived task was there
    (
        "x 2026-09-01 R id:p dep:q\n",
        None,
        |env| archive(env).expect("archive"),
        "",
        "Q id:q dep:p\n",
        ["", ""],
    ),
    // R back in todo.txt, its id names it before the done twin
    (
        "x 2026-09-01 R id:p dep:q\nQ id:q dep:p\n",
        Some("x 2026-09-01 T id:p\n"),
        |env| archive(env).expect("archive"),
        "Q id:q dep:p\n",
        "",
        ["done:2 → 1 → done:2 would be", ""],
    ),
    // back in the done file each waits as it did, whatever the order of
    // the lines reopened; the redo would reopen them
    (
        "G\n",
        Some(
            "x 2026-09-01 A id:a dep:w\nx 2026-09-01 B id:b dep:w\n\
             x 2026-09-01 C id:c dep:w\n",
        ),
        |env| {
            let at = target("done:3,done:2,done:1");
            reopen(env, &at, ClaimOpts::default()).expect("reopen")
        },
        "G\nC id:c dep:w\nB id:b dep:w\nA id:a dep:w\n",
        "W id:w dep:a dep:b dep:c\n",
        ["", "done:3 → 2 → done:3 is"],
    ),
    // R named its id in the done file too, before the twin beside it
    (
        "x 2026-09-01 R id:p dep:q\nQ id:q dep:p\nx 2026-09-01 T id:p\n",
        None,
        |env| archive(env).expect("archive"),
        "Q id:q dep:p\n",
        "",
        ["", ""],
    ),
    // moving a task on a loop writes nothing of it
    (
        "A id:a dep:b\nB id:b dep:a\nC\n",
        None,
        |env| down(env, &target("1"), 1).expect("down"),
        "B id:b dep:a\nA id:a dep:b\nC\n",
        "",
        ["", ""],
    ),
    // the undo brings the blocker back; the redo takes it away again
    (
        "G\nR id:p dep:p\n",
        None,
        |env| wont(env, "2"),
        "G\n\n",
        "",
        ["done:1 → done:1 is", ""],
    ),
    (
        "A id:a dep:b\nB id:b dep:a\n",
        None,
        |env| wont(env, "1,2"),
        "\n\n",
        "",
        ["done:1 → done:2 → done:1 is", ""],
    ),
];

#[test]
fn a_redo_does_the_action_again() {
    // an undo leaves the done file it made, empty
    let files = |dir: &Dir| {
        let done = fs::read_to_string(dir.dir().join("done.txt"));
        (dir.todo(), done.unwrap_or_default())
    };
    for (before, done, write, after, more, [back_loop, again_loop]) in REDONE {
        let dir = folder(before, done);
        let rec = write(&dir.env()).take_undo().expect("record");
        assert_eq!(dir.todo(), after);
        if !more.is_empty() {
            outside(&dir, &format!("{after}{more}"), "");
        }
        let written = files(&dir);
        // refused, nothing written
        let refused = |ran: Result<Outcome>, word: &str, looped: &str| {
            let err = ran.expect_err(looped);
            let want = format!("can't {word}: {looped} a dependency cycle");
            assert_eq!((err.code(), err.message()), (Code::Cycle, &*want));
            assert_eq!(err.hint(&Lsty::CLI), None, "{want}");
        };
        let ran = undo(&dir.env(), &rec);
        if !back_loop.is_empty() {
            refused(ran, "undo", back_loop);
            assert_eq!(files(&dir), written, "undo {before}");
            continue;
        }
        let back = ran.expect("undo").take_undo().expect("record");
        let undone = (format!("{before}{more}"), done.unwrap_or("").into());
        assert_eq!(files(&dir), undone);
        let ran = redo(&dir.env(), &back);
        if again_loop.is_empty() {
            ran.expect("redo");
            assert_eq!(files(&dir), written);
        } else {
            refused(ran, "redo", again_loop);
            assert_eq!(files(&dir), undone, "redo {before}");
        }
    }
}

fn two_undeps(env: &Env<'_>) -> Outcome {
    undep(env, &target("1,3"), &target("2,4")).expect("undep")
}

/// Finishes the tasks `at` as won't do and archives them.
fn wont(env: &Env<'_>, at: &str) -> Outcome {
    let opts = DoOpts {
        wontdo: true,
        archive: Toggle::On,
        ..DoOpts::default()
    };
    finish(env, &target(at), opts).expect("wontdo")
}

fn pri_b(env: &Env<'_>) -> Outcome {
    let pair = PriPair {
        target: target("2").remove(0),
        priority: Some(Priority::A),
    };
    pri(env, &[pair]).expect("pri")
}

#[test]
fn a_redo_says_so_when_it_is_refused() {
    let dir = folder("A\n", None);
    let pair = PriPair {
        target: target("1").remove(0),
        priority: Some(Priority::A),
    };
    let mut done = pri(&dir.env(), &[pair]).expect("pri");
    let rec = done.take_undo().expect("record");
    let mut undone = undo(&dir.env(), &rec).expect("undo");
    outside(&dir, "A +t\n", "");
    let back = undone.take_undo().expect("record");
    let err = redo(&dir.env(), &back).expect_err("refused");
    assert_eq!(err.message(), "can't redo: the list changed — look again");
}

/// A move over the copy an interrupted move left, with the same bytes or
/// others, or a restore or reopen that keeps the todo copy: the todo and
/// done files before it, the step, and the file of the copy.
type OverCopy = (&'static str, &'static str, Run, Source);

/// A step on the list.
type Run = fn(&Env<'_>) -> Outcome;

/// The undo of a step over a copy, and the redo after it, run only while
/// the copy stands as the step left it, whatever bytes it wrote there:
/// refused, nothing written, once another writer blanked it. A dry run of
/// the move records nothing.
#[test]
fn a_line_written_over_must_stand() {
    let same = "x 2026-09-29 B id:b\n";
    let finished: Run =
        |e| finish(e, &target("1"), DoOpts::default()).expect("do");
    let rows: [OverCopy; 6] = [
        ("B id:b\n", same, finished, Source::Done),
        // the copy's row is a row of the todo file too, left alone
        (
            "B id:b\nA id:a\n",
            "x 2026-09-01 Z id:z\nx 2026-09-29 B id:b\n",
            finished,
            Source::Done,
        ),
        (
            "B id:b\n",
            "x 2026-09-29 B id:b k:1\n",
            finished,
            Source::Done,
        ),
        (same, same, |e| archive(e).expect("archive"), Source::Done),
        // the todo copy kept, the done line blanked
        (
            "B id:b\n",
            same,
            |e| {
                let at = target("done:1");
                restore(e, &at, ClaimOpts::default()).expect("restore")
            },
            Source::Todo,
        ),
        (
            "B id:b\n",
            same,
            |e| {
                let at = target("done:1");
                reopen(e, &at, ClaimOpts::default()).expect("reopen")
            },
            Source::Todo,
        ),
    ];
    for row in rows {
        for (way, blanked) in [Way::Undo, Way::Redo]
            .into_iter()
            .flat_map(|way| [(way, false), (way, true)])
        {
            undone_over_copy(row, way, blanked);
        }
    }
    each_copy_must_stand();
}

/// Copies met in another order than the file's are each written over, and
/// done.txt, both written and written over, is recorded once; the step
/// stands only while each copy does, the first met and the last.
fn each_copy_must_stand() {
    let [c, b] = ["x 2026-09-29 C id:c", "x 2026-09-29 B id:b"];
    let done = &format!("{c}\n{b}\n");
    let steps: [(&str, Run); 2] = [
        ("B id:b\nC id:c\nD id:d\n", |e| {
            finish(e, &target("1,2,3"), DoOpts::default()).expect("do")
        }),
        (&format!("{b}\n{c}\n"), |e| archive(e).expect("archive")),
    ];
    for (todo, step) in steps {
        for (way, copy) in [Way::Undo, Way::Redo]
            .into_iter()
            .flat_map(|way| [(way, b), (way, c)])
        {
            let blank = |d: &Dir| outside(d, "", &d.done().replace(copy, ""));
            let rec = must_stand([todo, done], step, way, Some(blank));
            let changes = rec.files.iter().flat_map(|f| &f.changes);
            let over = changes.filter(|c| c.over).count();
            assert_eq!((rec.files.len(), over), (2, 2), "{todo:?}: {rec:?}");
        }
    }
}

/// Takes the step of `row` as [`must_stand`] does, blanking the copy's
/// file when `blanked`.
fn undone_over_copy(
    (todo, done, step, copy): OverCopy,
    way: Way,
    blanked: bool,
) {
    let blank = |dir: &Dir| {
        let [now, later] = copy.pick(["\n", ""], ["", "\n"]);
        outside(dir, now, later);
    };
    let rec = must_stand([todo, done], step, way, blanked.then_some(blank));
    // both files are in the record, which holds no other lines
    let changes = rec.files.iter().map(|f| f.changes.len()).sum::<usize>();
    let alone = rec.files.iter().all(|f| f.elsewhere.is_empty());
    let case = format!("{todo:?} {done:?} {way:?} {blanked}");
    assert_eq!((rec.files.len(), changes, alone), (2, 2, true), "{case}");
}

/// Takes `step` on the files `todo` and `done`, which a dry run of it
/// leaves unrecorded, and gives its record back; undoes it, or undoes and
/// redoes it. When `blank` is given, it is another writer's edit made just
/// before the last of those, which is refused, nothing written.
fn must_stand(
    [todo, done]: [&str; 2],
    step: Run,
    way: Way,
    blank: Option<impl Fn(&Dir)>,
) -> UndoRecord {
    let case = format!("{todo:?} {done:?} {way:?}");
    let mut dir = folder(todo, Some(done));
    dir.config.auto_archive = true;
    let dry = Env {
        dry: true,
        ..dir.env()
    };
    assert!(step(&dry).take_undo().is_none(), "{case}: dry");
    let rec = step(&dir.env()).take_undo().expect("record");
    let stepped = (dir.todo(), dir.done());
    let back;
    let last = match way {
        Way::Undo => &rec,
        Way::Redo => {
            let mut undone = undo(&dir.env(), &rec).expect(&case);
            back = undone.take_undo().expect("record");
            &back
        }
    };
    let blanked = blank.is_some();
    if let Some(blank) = blank {
        blank(&dir);
    }
    let files = (dir.todo(), dir.done());
    let case = format!("{case} from {files:?}");
    let (ran, word) = match way {
        Way::Undo => (undo(&dir.env(), last), "undo"),
        Way::Redo => (redo(&dir.env(), last), "redo"),
    };
    let want = match (blanked, way) {
        (true, _) => files,
        (false, Way::Undo) => (todo.to_owned(), done.to_owned()),
        (false, Way::Redo) => stepped,
    };
    let refused = format!("can't {word}: the list changed — look again");
    let said = ran.as_ref().err().map(Error::message);
    assert_eq!(said, blanked.then_some(refused.as_str()), "{case}");
    assert_eq!((dir.todo(), dir.done()), want, "{case}");
    rec
}

type Step = fn(&Env<'_>, &[Target], ClaimOpts) -> Result<Outcome>;

/// A step on a todo file beside [`DONE_BD`], the line it takes, what
/// another writer leaves in each file, and the hint of the undo's refusal
/// (`""` when it has none), or the loop it names.
type Outside = (
    Step,
    &'static str,
    &'static str,
    [&'static str; 2],
    Option<&'static str>,
);

const DONE_BD: &str = "x 2026-09-01 B id:b\nx 2026-09-01 D id:x\n";

/// Adds a task that waits for each of the first lines, as many as `at`, by
/// an id the same write gives it: `n`, then `m`.
fn granted(env: &Env<'_>, at: &[Target], _: ClaimOpts) -> Result<Outcome> {
    let snap = env.load()?;
    let new = |id| FoundId::new(Id::new(id).expect("an id"));
    let to = |(task, id)| Grant::new(&snap, task, new(id)).expect("a grant");
    let tasks = snap.tasks().iter().map(Task::task_id);
    let params = AddParams {
        texts: vec![["N dep:n", "N dep:n dep:m"][at.len() - 1].into()],
        grants: tasks.zip(["n", "m"]).take(at.len()).map(to).collect(),
        ..AddParams::default()
    };
    add(env, &params)
}

fn outside_writes() -> [Outside; 14] {
    let ab = "A id:a dep:b\nB id:b\n";
    let twins =
        "x 2026-09-01 B id:b\nx 2026-09-01 D id:x\nx 2026-09-01 E id:x\n";
    let kept = "x 2026-09-01 B id:b\nx 2026-09-01 D more id:x\n";
    let done_k =
        "x 2026-09-01 B id:b\nx 2026-09-01 D id:x\nx 2026-09-01 X id:k\n";
    let id_c: Step = |e, t, o| replace(e, t, "C id:c", o);
    let more: Step = |e, t, o| replace(e, t, "A more id:a", o);
    [
        (del, ab, "1", ["\nB id:b dep:a\n", ""], Some("1 → 2 → 1")),
        (
            del,
            ab,
            "1",
            ["\nB id:b\nX id:a\n", ""],
            Some("a is now on 3"),
        ),
        (restore, "B id:b\n", "done:1", ["B id:b\n", ""], None),
        // the todo copy the step kept, changed
        (restore, "B id:b\n", "done:1", ["N id:b\n", ""], Some("")),
        // a link to D put back beside D, or beside a twin of it: a link
        // never refuses
        (del, "A dep:x\n", "1", ["", kept], None),
        (del, "A dep:x\n", "1", ["", twins], None),
        // a delete of a twin, and an edit of another line
        (
            del,
            "A id:k\nB id:k\nC\n",
            "1",
            ["\nB id:k\nC +t\n", ""],
            None,
        ),
        // a delete of two ids by turns, one of them on a done line too
        (
            del,
            "A id:k\nB id:b\nC id:k\nD\n",
            "1,2,3",
            ["\n\n\nD +t\n", ""],
            None,
        ),
        // the id put on a done line, which a link then finds
        (
            del,
            "A id:k\nB\n",
            "1",
            ["\nB dep:k\n", done_k],
            Some("k is now on done:3"),
        ),
        // E's link put back, on a loop another writer closed since
        (
            del,
            "A id:a\nE id:e dep:a dep:f\nF id:f\n",
            "1",
            ["\nE id:e dep:f\nF id:f dep:e\n", ""],
            None,
        ),
        // the same beside a link to J: the later of the two, now to a twin
        // above that waits for E, closes a second loop
        (
            del,
            "A id:k\nB id:k\nJ id:j\nE id:e dep:j dep:k dep:f\nF id:f\n",
            "1,2,3",
            ["Z id:k dep:e\n\n\n\nE id:e dep:f\nF id:f dep:e\n", ""],
            Some("5 → 1 → 5"),
        ),
        // C's link put back, whatever holds the id now
        (id_c, "C dep:c\n", "1", ["C id:c\n", ""], None),
        (id_c, "C dep:c\n", "1", ["C id:c\nB id:c\n", ""], None),
        // an id the line kept, which another writer twinned
        (more, "A id:a\n", "1", ["A more id:a\nX id:a\n", ""], None),
    ]
}

/// What another writer leaves in done.txt beside [`DONE_BD`]: D copied,
/// and D's id put on B.
const DONE_COPY: &str =
    "x 2026-09-01 B id:b\nx 2026-09-01 D id:x\nx 2026-09-01 D id:x\n";
const DONE_BB: &str = "x 2026-09-01 B id:b\nx 2026-09-01 D id:b\n";

/// As [`outside_writes`], for a redo: the step is undone, another writer
/// writes, and the undo is redone.
fn outside_redos() -> [Outside; 6] {
    let dep_q: Step = |e, t, o| replace(e, t, "C dep:q", o);
    let dep_bx: Step = |e, t, o| replace(e, t, "C dep:b dep:x", o);
    let kept = "x 2026-09-01 B id:b\nx 2026-09-01 D more id:x\n";
    [
        (dep_bx, "C\n", "1", ["C\n", kept], None),
        (dep_bx, "C\n", "1", ["C\n", DONE_COPY], None),
        (dep_bx, "C\n", "1", ["C\n", DONE_BB], None),
        (dep_q, "C\nB id:q\n", "1", ["C\nB id:q +t\n", ""], None),
        // the other way round since
        (
            |e, t, o| replace(e, t, "C id:c dep:q", o),
            "C id:c\nB id:q\n",
            "1",
            ["C id:c\nB id:q dep:c\n", ""],
            Some("1 → 2 → 1"),
        ),
        // b on B alone before the step, which the redo puts in todo.txt
        // beside the X another writer gave it
        (
            restore,
            "C\n",
            "done:1",
            ["X id:b\nC\n", ""],
            Some("b is now on 1, done:1"),
        ),
    ]
}

const GRANT_HELD: &str = "T id:k dep:b\nD id:k\nB id:b dep:k\n";

/// As [`outside_writes`], for a step that gave tasks ids: the undo gives a
/// task on a loop the id it had, which is written on that loop alone;
/// another that closes is named.
fn undone_grants() -> [Outside; 4] {
    [
        // L's link put back finds Z, which waits for L; F's closes none
        (
            granted,
            "T id:k\nD id:k\nF id:f dep:f dep:k\nL id:l dep:l dep:k\n",
            "1",
            [
                "Z id:k dep:l\nT id:n\nD id:k\nF id:f dep:f dep:n\n\
                 L id:l dep:l dep:n\n2026-09-29 N dep:n id:aaaa\n",
                "",
            ],
            Some("5 → 1 → 5"),
        ),
        // T's id put back, which B's link follows: the old loop alone
        (
            granted,
            GRANT_HELD,
            "1",
            [
                "T id:n dep:b\nD id:k +t\nB id:b dep:n\n\
                 2026-09-29 N dep:n id:aaaa\n",
                "",
            ],
            None,
        ),
        // T's id put back above D, which C's link found: a second loop
        (
            granted,
            "T id:k dep:b dep:c\nD id:k\nC id:c\nB id:b\n",
            "1",
            [
                "T id:n dep:b dep:c\nD id:k\nC id:c dep:k\nB id:b dep:n\n\
                 2026-09-29 N dep:n id:aaaa\n",
                "",
            ],
            Some("1 → 3 → 1"),
        ),
        // T's id closes 2 → 6 → 7 → 8 → 2, its link the shorter one
        (
            granted,
            "T id:a/k dep:b/k dep:c\nU id:b/k\nV id:b/k\nW id:w dep:a/k\n\
             C id:c\nD id:d\nE id:e\n",
            "1,2",
            [
                "Z id:b/k dep:w\nT id:n dep:m dep:c\nU id:m\nV id:b/k\n\
                 W id:w dep:n\nC id:c dep:w dep:d\nD id:d dep:e\n\
                 E id:e dep:a/k\n2026-09-29 N dep:n dep:m id:aaaa\n",
                "",
            ],
            Some("2 → 1 → 5 → 2"),
        ),
    ]
}

/// As [`undone_grants`], for the redo of such a step.
fn redone_grants() -> [Outside; 2] {
    [
        (
            granted,
            GRANT_HELD,
            "1",
            ["T id:k dep:b\nD id:k +t\nB id:b dep:k\n", ""],
            None,
        ),
        // T gets n again, which C waits for since, and leaves k to D
        (
            granted,
            "T id:k dep:b dep:c\nD id:k\nC id:c\nB id:b\n",
            "1",
            [
                "T id:k dep:b dep:c\nD id:k\nC id:c dep:n\nB id:b dep:k\n",
                "",
            ],
            Some("1 → 3 → 1"),
        ),
    ]
}

/// An undo puts back what was there, but never makes shared a line's own
/// id that was on at most one line before the step, another writer having
/// put it on a line since: it is refused, nothing written, the hint naming
/// the lines that hold the id now. A link it puts back, an id shared
/// before the step, an edit of a line that keeps its id, or of another
/// line, is not that. Of the rules, only that no write leaves a loop holds.
#[test]
fn an_undo_does_not_run_the_rules() {
    for row in outside_writes().into_iter().chain(undone_grants()) {
        refused_after(row, Way::Undo);
    }
    for row in outside_redos().into_iter().chain(redone_grants()) {
        refused_after(row, Way::Redo);
    }
}

/// Takes the step of `row`, and undoes it first for a redo; lets the other
/// writer write, then undoes or redoes it, and checks the refusal.
fn refused_after((step, todo, at, [now, later], hint): Outside, way: Way) {
    let dir = folder(todo, Some(DONE_BD));
    let opts = ClaimOpts::default();
    let mut done = step(&dir.env(), &target(at), opts).expect("step");
    let mut rec = done.take_undo().expect("record");
    if way == Way::Redo {
        let mut undone = undo(&dir.env(), &rec).expect("undo");
        rec = undone.take_undo().expect("record");
    }
    outside(&dir, now, later);
    let files = (dir.todo(), dir.done());
    let (err, word) = match way {
        Way::Undo => (undo_it(&dir.env(), &rec).err(), "undo"),
        Way::Redo => (redo(&dir.env(), &rec).err(), "redo"),
    };
    let said = err.as_ref().map(|e| (e.message(), e.hint(&Lsty::CLI)));
    let looped = hint.filter(|h| h.contains('→'));
    let why = looped.map_or_else(
        || "the list changed — look again".into(),
        |path| format!("{path} would be a dependency cycle"),
    );
    let refused = format!("can't {word}: {why}");
    let want = hint.map(|h| {
        let id = looped.is_none() && !h.is_empty();
        let hint = id.then(|| format!("id:{h}"));
        (refused.as_str(), hint)
    });
    assert_eq!(said, want, "{todo} {now} {later}");
    if hint.is_some() {
        assert_eq!((dir.todo(), dir.done()), files, "{todo} {now}");
    }
}

/// The lists the steps are taken on, each in both files: `q` on one todo
/// line, on one done line, and on a todo line and a done line, beside a
/// plain line, a task waiting for `q` and a line of another id.
const HELD: [[&str; 2]; 3] = [
    ["A\nB id:q\nC dep:q\n", "x 2026-09-01 D id:x\n"],
    ["A\nC dep:q\n", "x 2026-09-01 Q id:q\nx 2026-09-01 D id:x\n"],
    [
        "A\nB id:q\nC dep:q\n",
        "x 2026-09-01 Q id:q\nx 2026-09-01 D id:x\n",
    ],
];

/// Each step: a list of [`HELD`], and the line it deletes: the holder, a
/// waiting task, one of two twins, in todo.txt and in done.txt. A done.txt
/// line cannot be deleted: its step restores it to todo.txt, so its undo
/// puts it back in done.txt and its redo in todo.txt.
const STEPS: [(usize, Step, &str); 6] = [
    (0, del, "2"),
    (1, restore, "done:1"),
    (0, del, "3"),
    (1, del, "2"),
    (2, del, "2"),
    (2, restore, "done:1"),
];

/// The writes another writer makes on line `at` of file `f`.
const WRITES: [Write; 12] = [
    ("reword", |l, f, at| l[f][at].push_str(" more")),
    ("start", |l, f, at| {
        l[f][at].push_str(" started:2026-09-29T0800Z owner:bob");
    }),
    ("done", |l, f, at| {
        if !l[f][at].starts_with("x ") {
            l[f][at].insert_str(0, "x 2026-09-29 ");
        }
    }),
    ("to other file", |l, f, at| {
        let line = l[f].remove(at);
        l[1 - f].push(line);
    }),
    ("move", |l, f, at| {
        let line = l[f].remove(at);
        let to = if at == l[f].len() { 0 } else { l[f].len() };
        l[f].insert(to, line);
    }),
    ("delete", |l, f, at| drop(l[f].remove(at))),
    ("id off", |l, f, at| l[f][at] = with_id(&l[f][at], None)),
    ("swap", |l, f, at| {
        let next = (at + 1) % l[f].len();
        let (a, b) = (id_word(&l[f][at]), id_word(&l[f][next]));
        let (a, b) = (a.map(String::from), b.map(String::from));
        l[f][at] = with_id(&l[f][at], b.as_deref());
        l[f][next] = with_id(&l[f][next], a.as_deref());
    }),
    ("give", |l, f, at| l[f][at] = with_id(&l[f][at], Some("q"))),
    ("add", |l, f, at| l[f].insert(at, "N id:q".into())),
    ("copy", |l, f, at| {
        let line = l[f][at].clone();
        l[f].insert(at, line);
    }),
    ("replace", |l, f, at| {
        l[f][at] = with_id("R", id_word(&l[f][at]));
    }),
];

/// The own id of `line`: its first `id:` word.
fn id_word(line: &str) -> Option<&str> {
    line.split(' ').find_map(|w| w.strip_prefix("id:"))
}

/// `line` with `id` in place of its `id:` words, or none.
fn with_id(line: &str, id: Option<&str>) -> String {
    let words = line.split(' ').filter(|w| !w.starts_with("id:"));
    let tag = id.map(|id| format!("id:{id}"));
    let words: Vec<&str> = words.chain(tag.as_deref()).collect();
    words.join(" ")
}

/// A write of [`WRITES`] on the lines of both files.
type Write = (&'static str, fn(&mut Lines, usize, usize));

/// The text of both files.
type Files = [String; 2];

/// The lines of both files.
type Lines = [Vec<String>; 2];

/// No write, and each of [`WRITES`] on each line of `files`, named.
fn written(files: &Files) -> Vec<(String, Files)> {
    let split = |text: &String| text.lines().map(String::from).collect();
    let text =
        |lines: &Vec<String>| lines.iter().map(|l| l.clone() + "\n").collect();
    let lines: Lines = [split(&files[0]), split(&files[1])];
    let mut out = vec![("nothing".to_owned(), files.clone())];
    for (name, write) in WRITES {
        for f in 0..2 {
            for at in
                (0..lines[f].len()).filter(|&at| !lines[f][at].is_empty())
            {
                let mut new = lines.clone();
                write(&mut new, f, at);
                let files = [text(&new[0]), text(&new[1])];
                out.push((format!("{name} {f}:{at}"), files));
            }
        }
    }
    out
}

/// After any write of another writer, an undo or redo of a step never
/// leaves shared an id it put back as a line's own id that was on at most
/// one line before the step; it refuses for an id only when running would
/// have, and when it runs it says each id several lines carry that a line
/// it put back holds, never one it only waits on.
#[test]
fn an_undo_never_makes_an_id_shared() {
    let mut seen = HashMap::new();
    for (list, step, at) in STEPS {
        let (dir, ways) = stepped(HELD[list], step, at);
        let runs = ways.iter().flat_map(|(way, rec, lists)| {
            let writes = written(&lists[1]).into_iter();
            writes.map(move |write| (*way, rec, lists, write))
        });
        for (way, rec, [then, from], (name, files)) in runs {
            fs::write(&dir.found.todo, &files[0]).expect("write todo");
            fs::write(&dir.found.done, &files[1]).expect("write done");
            let ran = match way {
                Way::Undo => undo(&dir.env(), rec),
                Way::Redo => redo(&dir.env(), rec),
            };
            let case = format!("{way:?} {list} {at}, {name}");
            let after = [dir.todo(), dir.done()];
            let lists = [then, from, &files, &after];
            let ran = never_made_shared(&ran, lists, &case);
            seen.insert(case, ran);
        }
    }
    // Whether each ran: an id given to another line, for a link and for a
    // holder; a third twin; a holder reworded or replaced; a redo.
    let members = [
        ("Undo 0 3, give 0:0", true),
        ("Undo 0 2, give 0:0", false),
        ("Undo 1 done:1, add 0:0", false),
        ("Undo 1 2, add 0:0", true),
        ("Undo 2 2, add 0:0", true),
        ("Undo 2 done:1, copy 0:0", true),
        ("Undo 2 2, replace 1:0", true),
        ("Undo 0 2, reword 0:0", true),
        ("Redo 1 done:1, give 0:0", false),
    ];
    for (case, ran) in members {
        assert_eq!(seen.get(case), Some(&ran), "{case}");
    }
}

/// An undo or redo and what it reverts: the list before, and the list it
/// reverts.
type Revert = (Way, UndoRecord, [Files; 2]);

/// `held` after `step` on the line `at`, and its undo and redo. The files
/// are left as the undo left them.
fn stepped(held: [&str; 2], step: Step, at: &str) -> (Dir, [Revert; 2]) {
    let dir = folder(held[0], Some(held[1]));
    let then = [dir.todo(), dir.done()];
    let opts = ClaimOpts::default();
    let mut done = step(&dir.env(), &target(at), opts).expect("step");
    let rec = done.take_undo().expect("record");
    let left = [dir.todo(), dir.done()];
    let mut undone = undo(&dir.env(), &rec).expect("undo");
    let back_rec = undone.take_undo().expect("record");
    let unleft = [dir.todo(), dir.done()];
    let ways = [
        (Way::Undo, rec, [then, left.clone()]),
        (Way::Redo, back_rec, [left, unleft]),
    ];
    (dir, ways)
}

/// How many lines of `lines` hold `id` as their own.
fn holding<'a>(lines: impl IntoIterator<Item = &'a str>, id: &str) -> usize {
    lines.into_iter().filter(|l| id_word(l) == Some(id)).count()
}

/// The lines of both files of `a` that are not in `b`, each taken once.
fn minus<'a>(a: &'a Files, b: &Files) -> Vec<&'a str> {
    let mut left: Vec<&str> = b.iter().flat_map(|f| f.lines()).collect();
    let lines = a.iter().flat_map(|f| f.lines()).filter(|l| !l.is_empty());
    lines
        .filter(|l| {
            let at = left.iter().position(|n| n == l);
            at.map(|at| left.remove(at)).is_none()
        })
        .collect()
}

/// Checks an undo or redo that ran as `ran` over another writer's write.
/// `lists` are the list before the step it reverts, the list the step
/// left, the list the writer left and the list after. Gives whether it
/// ran.
fn never_made_shared(
    ran: &Result<Outcome>,
    lists: [&Files; 4],
    case: &str,
) -> bool {
    let [then, _, files, after] = lists;
    let held =
        |files: &Files, id| holding(files.iter().flat_map(|f| f.lines()), id);
    let ran = match ran {
        Ok(out) => out,
        Err(e) => {
            let would = would_share(e, lists);
            assert!(would.is_none_or(|_| after == files), "{case} wrote");
            assert!(would.unwrap_or(true), "{case} refused: {files:?}");
            return false;
        }
    };
    let said: Vec<String> = ran
        .messages()
        .iter()
        .map(|m| String::from_utf8_lossy(m).into())
        .collect();
    let back = minus(after, files);
    let owned: Vec<&str> = back.iter().filter_map(|l| id_word(l)).collect();
    for line in back {
        let own = id_word(line);
        let made =
            own.is_some_and(|id| held(then, id) <= 1 && held(after, id) >= 2);
        assert!(!made, "{case} ran: {after:?}");
        // the notice is of an id a line put back holds, as for an edit:
        // never of one it only waits on
        let deps = line.split(' ').filter_map(|w| w.strip_prefix("dep:"));
        for id in own.into_iter().chain(deps) {
            let notice = format!("id:{id} is ");
            let told = said.iter().any(|m| m.starts_with(&notice));
            let shared = held(after, id) >= 2 && owned.contains(&id);
            assert_eq!(told, shared, "{case} said {said:?}: {after:?}");
        }
    }
    true
}

/// For a refusal `e` with a hint, whether running would have made shared
/// the id it names, as [`never_made_shared`] reads `lists`.
fn would_share(e: &Error, lists: [&Files; 4]) -> Option<bool> {
    let [then, from, files, _] = lists;
    let held =
        |files: &Files, id| holding(files.iter().flat_map(|f| f.lines()), id);
    let hint = e.hint(&Lsty::CLI)?;
    let id = hint.strip_prefix("id:").and_then(|h| h.split(' ').next());
    let id = id.expect("an id named");
    // what running would have left: the writer's list, with the lines the
    // step took put back and those it added taken
    let (back, added) = (minus(then, from), minus(from, then));
    let now = held(files, id);
    let would = now + holding(back, id) - holding(added, id).min(now);
    Some(held(then, id) <= 1 && would >= 2)
}

/// Lines of a list in which every third task is done, and some are
/// alike.
fn mixed(count: usize) -> String {
    let rows: Vec<String> = (0..count)
        .map(|i| match i {
            i if i % 3 == 0 => format!("x 2026-09-01 Same {}", i % 4),
            i => format!("Task {}", i % 5),
        })
        .collect();
    lines(&rows.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn undoing_a_large_archive_puts_every_line_back_in_its_place() {
    let todo = mixed(400);
    let dir = folder(&todo, Some("x 2026-08-01 Old\n"));
    let rec = archived(&dir);
    assert_ne!(dir.todo(), todo);
    undo_it(&dir.env(), &rec).expect("undo");
    assert_eq!(dir.todo(), todo);
    let done = dir.done();
    assert!(done.starts_with("x 2026-08-01 Old\n"));
    assert!(done.lines().skip(1).all(str::is_empty));
}

const SEVEN: &[&str] = &["L1", "L2", "L3", "L4", "L5", "L6", "L7"];

/// Which tasks are deleted, and then put back.
const DELETED: &[&str] = &[
    "1",
    "4",
    "7",
    "1,2",
    "6,7",
    "3,4",
    "1,3,5,7",
    "1,7",
    "2,3,4,5,6",
    "1,2,3,4,5,6,7",
];

/// Runs `op` on a folder holding `base`, checks that the file changed and
/// that undoing it gives `base` back, and returns the changed text.
fn round_trip(
    base: &str,
    label: &str,
    op: impl FnOnce(&Env<'_>) -> Result<Outcome>,
) -> String {
    let dir = folder(base, None);
    let rec = op(&dir.env()).expect("op").take_undo().expect("record");
    let changed = dir.todo();
    assert_ne!(changed, base, "{label}");
    undo_it(&dir.env(), &rec).expect("undo");
    assert_eq!(dir.todo(), base, "{label}");
    changed
}

#[test]
fn undoing_a_delete_puts_every_line_back_wherever_it_stood() {
    let base = lines(SEVEN);
    for refs in DELETED {
        round_trip(&base, refs, |env| {
            del(env, &target(refs), ClaimOpts::default())
        });
    }
}

#[test]
fn undoing_a_delete_gives_a_line_of_white_space_back() {
    let changed = round_trip("A\n \t\nB\n", "2,3", |env| {
        del(env, &target("2,3"), ClaimOpts::default())
    });
    assert_eq!(changed, "A\n\n\n");
}

#[test]
fn undoing_a_delete_next_to_lines_that_changed_outside_keeps_those() {
    let dir = folder(lines(SEVEN), None);
    let mut out =
        del(&dir.env(), &target("3,4"), ClaimOpts::default()).expect("del");
    let rec = out.take_undo().expect("record");
    fs::write(&dir.found.todo, "L1\nL2\nL5 outside\nL6\nL7\n").expect("write");
    undo_it(&dir.env(), &rec).expect("undo");
    assert_eq!(dir.todo(), "L1\nL2\nL3\nL4\nL5 outside\nL6\nL7\n");
}

#[test]
fn undoing_an_added_task_takes_it_out_and_a_changed_one_back() {
    let params = AddParams {
        texts: vec!["N".to_owned()],
        ..AddParams::default()
    };
    let added = "A\nB\n2026-09-29 N id:aaaa\n";
    assert_eq!(round_trip("A\nB\n", "add", |env| add(env, &params)), added);
    // A file without a final newline gets one and gives it up again.
    assert_eq!(round_trip("A\nB", "add", |env| add(env, &params)), added);
    let pair = PriPair {
        target: target("1").remove(0),
        priority: Some(Priority::A),
    };
    let set = round_trip("A\nB\n", "pri", |env| pri(env, &[pair]));
    assert_eq!(set, "(A) A\nB\n");
}

type Shift = fn(&Env<'_>, &[Target], i64) -> Result<Outcome>;

/// The tasks moved, how they are moved, and how far.
const SHIFTS: &[(&str, Shift, i64)] = &[
    ("3", up, 1),
    ("3", down, 1),
    ("1,2", down, 1),
    ("4,5", up, 2),
    ("2,4", up, 1),
    ("5", up, 4),
    ("1", down, 4),
];

#[test]
fn undoing_a_move_puts_the_lines_back_in_their_order() {
    let base = lines(&SEVEN[..5]);
    for (at, (refs, shift, n)) in SHIFTS.iter().enumerate() {
        round_trip(&base, &format!("{at} {refs}"), |env| {
            shift(env, &target(refs), *n)
        });
    }
}

/// Undoes an archive of `todo` into `done` after `appended` was written
/// to the done file; gives the folder and the record of the undo.
fn undone(todo: &str, done: &str, appended: &str) -> (Dir, UndoRecord) {
    let dir = folder(todo, Some(done));
    let rec = archived(&dir);
    let mut bytes = fs::read(&dir.found.done).expect("read done");
    bytes.extend_from_slice(appended.as_bytes());
    fs::write(&dir.found.done, bytes).expect("write done");
    let mut undone = undo(&dir.env(), &rec).expect("undo");
    let back = undone.take_undo().expect("record");
    (dir, back)
}

/// The kinds of change an undo of an archive records for the done file,
/// with `appended` written to the done file in between.
fn done_kinds(appended: &str) -> (Vec<ChangeKind>, String) {
    let (dir, back) =
        undone("A\nx 2026-09-01 D1\n", "x 2026-08-01 Old", appended);
    let kinds = back
        .files
        .iter()
        .filter(|f| f.source == Source::Done)
        .flat_map(|f| f.changes.iter().map(|c| c.kind))
        .collect();
    (kinds, dir.done())
}

#[test]
fn an_undo_removes_the_lines_an_archive_added_while_they_are_the_end() {
    let (kinds, done) = done_kinds("");
    assert_eq!(kinds, [ChangeKind::Removed]);
    assert_eq!(done, "x 2026-08-01 Old");
}

#[test]
fn undoing_an_archive_gives_back_both_files_byte_for_byte() {
    let dir = folder("A\nx 2026-09-28 B", Some("x 2026-09-01 Z"));
    let rec = archived(&dir);
    assert_eq!(dir.done(), "x 2026-09-01 Z\nx 2026-09-28 B\n");
    undo_it(&dir.env(), &rec).expect("undo");
    assert_eq!(dir.done(), "x 2026-09-01 Z");
    assert_eq!(dir.todo(), "A\nx 2026-09-28 B");
}

#[test]
fn an_undo_blanks_them_when_a_line_was_appended_after_them() {
    let (kinds, done) = done_kinds("x 2026-09-05 Later\n");
    assert_eq!(kinds, [ChangeKind::Blanked]);
    assert_eq!(done, "x 2026-08-01 Old\n\nx 2026-09-05 Later\n");
}

#[test]
fn a_duplicate_of_the_old_last_line_appended_later_keeps_its_newline() {
    let (dir, _) =
        undone("A\nx 2026-09-28 B", "x 2026-09-01 Z", "x 2026-09-01 Z\n");
    assert_eq!(dir.done(), "x 2026-09-01 Z\n\nx 2026-09-01 Z\n");
}

#[test]
fn a_redo_after_such_an_undo_archives_again() {
    let (dir, back) = undone("A\nx 2026-09-01 D1\n", "x 2026-08-01 Old", "");
    assert_eq!(dir.done(), "x 2026-08-01 Old");
    outside(&dir, "", "x 2026-08-01 Old\nx 2026-09-02 Twin\n");
    let mut again = redo(&dir.env(), &back).expect("redo");
    assert_eq!(
        dir.done(),
        "x 2026-08-01 Old\nx 2026-09-01 D1\nx 2026-09-02 Twin\n"
    );
    assert_eq!(dir.todo(), "A\n");
    // the file is as the redo left it: the undo leaves no blank line
    let rec = again.take_undo().expect("record");
    undo_it(&dir.env(), &rec).expect("undo");
    assert_eq!(dir.done(), "x 2026-08-01 Old\nx 2026-09-02 Twin\n");
}

#[test]
fn undoing_and_redoing_a_block_move_puts_every_line_back() {
    let mut rows: Vec<String> = (1..=300).map(|i| format!("L{i}")).collect();
    rows[149].clear();
    let base = lines(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    let dir = folder(&base, None);
    let refs: Vec<String> = (1..=100).map(|i| i.to_string()).collect();
    let place = super::Placement::Position(300);
    let mut moved =
        super::reorder(&dir.env(), &target(&refs.join(",")), &place)
            .expect("reorder");
    let rec = moved.take_undo().expect("record");
    let changed = dir.todo();
    assert_ne!(changed, base);
    let mut undone = undo(&dir.env(), &rec).expect("undo");
    assert_eq!(dir.todo(), base);
    let back = undone.take_undo().expect("record");
    redo(&dir.env(), &back).expect("redo");
    assert_eq!(dir.todo(), changed);
}

#[test]
fn a_moved_block_leaves_the_unstaged_lines_paired() {
    let change = |before, after| Change {
        kind: ChangeKind::Moved,
        before: Vec::new(),
        after: Vec::new(),
        nr_before: Nr::new(before),
        nr_after: Nr::new(after),
        own: true,
        over: false,
        from: None,
    };
    let rec = FileRecord::new(
        Source::Todo,
        shared(&["A", "B", "C", "D"]),
        shared(&["B", "C", "D", "A"]),
        vec![change(1, 4)],
    );
    let at = |map: &[Option<Nr>]| {
        map.iter().map(|to| to.map(Nr::index)).collect::<Vec<_>>()
    };
    let (diff, all) = (at(rec.diff_pre_to_post()), at(&rec.pre_to_post()));
    assert_eq!(diff, [None, Some(0), Some(1), Some(2)]);
    assert_eq!(all, [Some(3), Some(0), Some(1), Some(2)]);
}

/// The own changes of a record as `source kind text`, then the number
/// of changes that are not.
fn owned(rec: &UndoRecord) -> (Vec<String>, usize) {
    for f in &rec.files {
        let read: Vec<Nr> =
            f.changes.iter().filter_map(|c| c.nr_before).collect();
        let ends = read.iter().min().zip(read.iter().max());
        assert_eq!(f.read_range(), ends.map(|(&a, &b)| (a, b)), "{f:?}");
    }
    let all = rec.files.iter().flat_map(|f| {
        f.changes.iter().map(move |c| {
            let text = if c.after.is_empty() {
                &c.before
            } else {
                &c.after
            };
            let text = String::from_utf8_lossy(text);
            (c.own, format!("{:?} {:?} {text}", f.source, c.kind))
        })
    });
    let (own, side): (Vec<_>, Vec<_>) = all.partition(|(own, _)| *own);
    (own.into_iter().map(|(_, c)| c).collect(), side.len())
}

#[test]
fn a_record_marks_the_changes_the_action_made_itself() {
    let dir = folder("B\nA\n", None);
    let mut outcome =
        dep(&dir.env(), &target("1"), &target("2"), None).expect("dep");
    let rec = outcome.take_undo().expect("record");
    let (own, side) = owned(&rec);
    assert_eq!(own.len(), 1, "{own:?}");
    assert!(own[0].starts_with("Todo Changed B dep:"), "{own:?}");
    assert_eq!(side, 1, "the id given to A");
    let mut at = rec;
    for step in ["undo", "redo", "undo"] {
        let mut next = if step == "redo" {
            redo(&dir.env(), &at)
        } else {
            undo(&dir.env(), &at)
        }
        .expect(step);
        at = next.take_undo().expect("record");
        let (own, side) = owned(&at);
        assert_eq!((own.len(), side), (1, 1), "{step}: {own:?}");
        assert!(own[0].contains(" B"), "{step}: {own:?}");
    }
}

#[test]
fn a_move_to_the_done_file_is_the_actions_own_and_the_spawn_is_not() {
    let mut dir = folder("A rec:1w due:2026-09-30\nB\n", None);
    dir.config.auto_archive = true;
    let mut outcome =
        finish(&dir.env(), &target("1"), DoOpts::default()).expect("do");
    let rec = outcome.take_undo().expect("record");
    let (own, side) = owned(&rec);
    assert_eq!(own.len(), 2, "{own:?}");
    assert_eq!(side, 1, "the next occurrence");
    let mut undone = undo(&dir.env(), &rec).expect("undo");
    let (own, side) = owned(&undone.take_undo().expect("record"));
    assert_eq!((own.len(), side), (2, 1), "{own:?}");
}

//! The record of a write, given again by what is held of it beside the record
//! of its undo.

use super::*;

const BACK: Run = |env| {
    restore(env, &target("done:1"), ClaimOpts::default()).expect("restore")
};

const HIGHER: Run = |env| {
    let to = crate::ops::Placement::Position(2);
    crate::ops::reorder(env, &target("3"), &to).expect("reorder")
};

/// The files the undo renames over, in order, and its record.
fn renamed_by_undo(dir: &Dir, rec: &UndoRecord) -> (Vec<String>, UndoRecord) {
    let order = Order::default();
    let mut env = dir.env();
    env.hooks = &order;
    let undone = undo(&env, rec).expect("undo").take_undo();
    (order.seen.take(), undone.expect("record"))
}

/// All an undo of `rec` goes by: of line ends, those of lines that are gone.
fn told(rec: &UndoRecord) -> (&str, Vec<impl PartialEq + fmt::Debug + '_>) {
    let files = rec.files.iter().map(|f| {
        let lines = [f.pre(), f.post(), &f.elsewhere];
        let gone = |c: &Change| {
            (c.nr_after.is_none() || c.kind == ChangeKind::Blanked)
                .then_some(c.eol)
        };
        let eol = |c: &Change| gone(c).unwrap_or(Eol::None);
        let changes = f.changes.iter();
        let changes = changes.map(|c| Change {
            eol: eol(c),
            ..c.clone()
        });
        (f.source, lines, changes.collect::<Vec<_>>(), f.open_end)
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

// Whatever another program wrote before the undo, and before the next one.
#[test]
fn a_record_is_given_back_as_it_was() {
    let two: Run =
        |env| finish(env, &target("1,2"), DoOpts::default()).expect("do");
    let below: Run =
        |env| finish(env, &target("2,3,4"), DoOpts::default()).expect("do");
    let upward: Run =
        |env| finish(env, &target("2,1"), DoOpts::default()).expect("do");
    let all: Run = |env| archive(env).expect("archive");
    let old = "x 2026-08-01 Old\n";
    let next = "2026-09-29 A rec:1w due:2026-10-06 id:aaaa\n";
    let mixed = "x 2026-09-01 A\nB\nx 2026-09-01 C\n";
    let ends = "x 2026-09-01 A\r\nB\nx 2026-09-01 C\r\n";
    let rows = [
        // nothing, a blank line less, none left
        ("A\nB\n", None, two, "", "\n"),
        ("A\nB\n", None, two, "\n", ""),
        // blank lines with other line ends, none that a text would take
        ("A\r\r\nB\n", None, two, "\n\n", "\r\n\n"),
        ("A\nB\nC\n", None, two, "C\n", ""),
        // a last line without a line end, which the write blanked, and which
        // its redo takes out
        ("A\nB", None, two, "", ""),
        ("\nA\nB\nC", None, below, "\n\n", "\n"),
        // beside the next occurrence, there or elsewhere since
        ("A rec:1w due:2026-09-29\nB\n", None, two, "", ""),
        ("A rec:1w due:2026-09-29\nB\n", None, two, next, ""),
        // the next occurrence below the last line it read
        ("B\nA rec:1w due:2026-09-29\n", None, two, next, ""),
        // lines it took out whole
        (mixed, Some(old), all, "", ""),
        (ends, Some(old), all, "", ""),
        ("A\n", Some(old), BACK, "", ""),
    ];
    for (todo, done, run, then, again) in rows {
        let mut dir = folder(todo, done);
        dir.config.auto_archive = true;
        let rec = run(&dir.env()).take_undo().expect("record");
        outside(&dir, then, "");
        let undone = renamed_by_undo(&dir, &rec).1;
        turns_back(&undone, &rec);
        let redone = renamed_by_undo(&dir, &undone).1;
        outside(&dir, again, "");
        turns_back(&renamed_by_undo(&dir, &redone).1, &redone);
    }
    // held whole, as its undo does not tell it: a write, or its redo after
    // an undo, and what another program wrote before each undo
    let apart: Run =
        |env| finish(env, &target("1,3"), DoOpts::default()).expect("do");
    let recs = "A rec:1w due:2026-09-29\nB rec:1w due:2026-09-29\n";
    let rows: [(_, _, &[_]); 5] = [
        // a blank line it dropped, which the undo found again
        ("A\n\nB\nx 2026-09-01 D\nC\n", all, &["A\n\nB\nC\n"]),
        // a line of another program's
        (mixed, all, &["B\nNew\n"]),
        // lines it added from the last up
        (recs, upward, &[""]),
        // a line it took out, and one it blanked below it
        ("A\nX\nB\nC\n", apart, &["X\n\nC\n", "X\nC\n"]),
        // a line it moved in its file, and the blank lines around it since
        ("\n\nC\n", HIGHER, &["C\n\n\n"]),
    ];
    for (todo, run, then) in rows {
        let mut dir = folder(todo, None);
        dir.config.auto_archive = true;
        let mut rec = run(&dir.env()).take_undo().expect("record");
        for (i, then) in then.iter().enumerate() {
            if i > 0 {
                let undone = renamed_by_undo(&dir, &rec).1;
                rec = renamed_by_undo(&dir, &undone).1;
            }
            outside(&dir, then, "");
        }
        let back = renamed_by_undo(&dir, &rec).1.keep_back(rec);
        assert!(matches!(back, Back::Held(_)), "{todo:?} {then:?}");
    }
}

#[test]
fn an_undo_gives_back_both_files_byte_for_byte() {
    let all: Run = |env| archive(env).expect("archive");
    let first: Run =
        |env| finish(env, &target("1"), DoOpts::default()).expect("do");
    let old = "x 2026-09-01 Z";
    for (todo, done, run, wrote) in [
        (
            "A\nx 2026-09-28 B",
            old,
            all,
            ["A\n", "x 2026-09-01 Z\nx 2026-09-28 B\n"],
        ),
        // no line left has the line end of the one that went
        (
            "x 2026-09-28 B\r\n",
            old,
            all,
            ["", "x 2026-09-01 Z\nx 2026-09-28 B\n"],
        ),
        (
            "x 2026-09-28 B\r\nA\n",
            "",
            all,
            ["A\n", "x 2026-09-28 B\n"],
        ),
        (
            "A\r\nx 2026-09-28 B\n",
            "",
            all,
            ["A\r\n", "x 2026-09-28 B\n"],
        ),
        ("A\n", "x 2026-09-01 Z\r\n", BACK, ["A\nZ\n", "\r\n"]),
        // a text that ends with a carriage return
        (
            "x 2026-09-28 B\r\r\nA\n",
            "",
            all,
            ["A\n", "x 2026-09-28 B\r\r\n"],
        ),
        (
            "A\nx 2026-09-28 B\r",
            old,
            all,
            ["A\n", "x 2026-09-01 Z\nx 2026-09-28 B\r\r\n"],
        ),
        ("B\r\r\nA\n", "", first, ["\r\nA\n", "x 2026-09-29 B\r\r\n"]),
        // the last line without a line end moved up, one a carriage return
        ("A\nB\n\r", "", HIGHER, ["A\n\r\r\nB\n", ""]),
    ] {
        let mut dir = folder(todo, Some(done));
        dir.config.auto_archive = true;
        let mut rec = run(&dir.env()).take_undo().expect("record");
        assert_eq!([dir.todo(), dir.done()], wrote);
        for want in [[todo, done], wrote, [todo, done]] {
            rec = renamed_by_undo(&dir, &rec).1;
            assert_eq!([dir.todo(), dir.done()], want, "{todo:?} {done:?}");
        }
    }
}

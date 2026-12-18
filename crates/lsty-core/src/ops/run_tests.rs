use std::{fs, sync::Arc, time::Duration};

use super::{
    Change, ChangeKind, Env, Outcome, Target, pri,
    run::run,
    staged::{Path, Row},
    test_util::{Order, folder, pair, said, shared},
    tx::{Picked, Tx},
};
use crate::{
    discover::FileState,
    errs::{self, Code, Fixed, LineRef, Lsty, Nr, Of, Source, TaskWords},
    list::{self, FoundId, Params, TaskId},
    lock::{Cancel, Mode, tests::held_lock},
    todotxt::{Id, Priority},
};

fn id(tx: &Tx, source: Source, nr: u32) -> TaskId {
    let at = Nr::new(nr).and_then(|nr| tx.snapshot().at(source, nr));
    at.expect("task").task_id()
}

#[test]
fn missing_todo_file() {
    let mut dir = folder("", None);
    fs::remove_file(&dir.found.todo).unwrap();
    dir.found.state = FileState::Missing;
    let err = run(&dir.env(), "x", false, |_: &mut Tx| Ok(())).unwrap_err();
    assert_eq!(err.code(), Code::NoFile);
    assert_eq!(err.text("found_by"), Some("--file"));
    assert!(err.message().contains("(chosen by --file)"));

    let mut env = dir.env();
    env.create = true;
    let out = run(&env, "x", false, |_: &mut Tx| Ok(())).unwrap();
    assert!(out.no_op());
    assert_eq!(dir.todo(), "");
    assert!(out.undo().is_none());
    assert_eq!(out.messages(), said(&["nothing changed"]));
}

/// Name, the line to insert after, whether the lines renumber, the NR the
/// new line gets.
type InsertRow = (&'static str, usize, bool, u32);

const INSERTS: &[InsertRow] = &[
    ("insert after line 1", 1, true, 2),
    ("insert at the end", 3, false, 4),
];

#[test]
fn renumbered_after_an_insert() {
    for (name, after, want, nr) in INSERTS {
        let dir = folder("a\nb\nc\n", None);
        let out = run(&dir.env(), "add", false, |tx| {
            let line = tx.insert(Source::Todo, *after, *b"new", Path::Action);
            tx.push_primary(line);
            Ok(())
        })
        .expect(name);
        assert_eq!(out.renumbered(), *want, "{name}");
        let tasks: Vec<_> = out.tasks_after().collect();
        assert_eq!(tasks.len(), 1, "{name}");
        assert_eq!(tasks[0].nr().get(), *nr, "{name}");
        assert!(out.before().is_empty(), "{name}");
    }
}

/// Says a task is unchanged, named by the list read as `typed`.
fn say_as_read(tx: &mut Tx, at: TaskId, typed: &str) {
    let task = tx.task(at).expect("a task");
    let name = tx.snapshot().name(task, typed.to_owned());
    tx.say(name.of(Of::Fixed(Fixed::Unchanged)));
}

#[test]
fn a_message_names_tasks_by_the_list_each_line_belongs_to() {
    let dir = folder("a id:k1\nb\nc\nd id:k2\n", Some("x d\n"));
    let out = run(&dir.env(), "do", true, |tx| {
        let (a, b, c) = (
            id(tx, Source::Todo, 1),
            id(tx, Source::Todo, 2),
            id(tx, Source::Todo, 3),
        );
        let (kept, gone) = (tx.name(a), tx.name(b));
        let new = tx.insert(Source::Todo, 0, *b"new id:zz", Path::Action);
        let refused = tx.row_name(new);
        assert_eq!(
            (refused.place, refused.staged, refused.id),
            (None, errs::Staged::Written, None)
        );
        super::id::put_id(
            tx,
            &dir.env(),
            c,
            &super::id::NewId::Chosen(Id::new("q9").expect("id")),
        )?;
        tx.send_to(Source::Done, b, *b"x 2026-09-29 b")?;
        tx.say(kept.of(Of::Fixed(Fixed::Unchanged)));
        tx.say(gone.of(Of::Fixed(Fixed::IsArchived)));
        // As read: by no id the write gives, by its line when it takes one.
        let last = id(tx, Source::Todo, 4);
        say_as_read(tx, c, "3");
        say_as_read(tx, last, "id:k2");
        tx.set(last, "d id:k3", Path::Action);
        let err = tx.target(&Target::at(Source::Done, 1)).unwrap_err();
        let n = err.said().first_name();
        let (Some(n), Some("use lsty reopen done:1 first")) =
            (n, err.hint(&Lsty::CLI).as_deref())
        else {
            panic!("{err:?}");
        };
        assert_eq!(
            n.place,
            Some(errs::Place::Read(Nr::new(1).unwrap())),
            "{n:?}"
        );
        assert_eq!(
            (n.source, n.id.as_ref().map(FoundId::as_str)),
            (Source::Done, None)
        );
        Ok(())
    })
    .unwrap();
    let place = |m: usize| {
        let n = out.said()[m].first_name().expect("a name");
        (n.place, n.id.map(|id| id.as_str().to_owned()))
    };
    let nr = |n| Nr::new(n).unwrap();
    let w = |n| Some(errs::Place::Written(nr(n)));
    assert_eq!(place(0), (w(4), Some("q9".to_owned())));
    assert_eq!(place(1), (w(2), Some("k1".to_owned())));
    assert_eq!(place(2), (Some(errs::Place::Read(nr(2))), None));
    assert_eq!((place(3), place(4)), ((w(4), None), (w(5), None)));
    let want = "3 is id:q9|1 unchanged|2 is archived|3 unchanged|5 unchanged";
    assert_eq!(out.messages(), said(&want.split('|').collect::<Vec<_>>()));
}

/// The outcome keeps the lines as read and as left.
fn assert_outcome_lines(out: &Outcome) {
    assert_eq!(out.before().len(), 1);
    assert_eq!(out.tasks().len(), 1);
    let was = out.read().task(out.before()[0]).expect("task as read");
    let now = out.after().task(out.tasks()[0]).expect("task as left");
    assert_eq!(out.read().line(was).raw(), b"(A) Buy");
    assert_eq!(out.after().line(now).raw(), b"(B) Buy");
    assert!(!out.no_op());
    assert!(out.spawned().is_empty() && out.changed().is_empty());
}

#[test]
fn undo_record_of_a_change() {
    let dir = folder("(A) Buy\n\nCall\n", None);
    let out = pri(&dir.env(), &[pair(1, Priority::new(b'B'))]).unwrap();
    assert_outcome_lines(&out);
    let undo = out.undo().expect("an undo record");
    assert_eq!(undo.action, "pri");
    assert_eq!(undo.files.len(), 1);
    let file = &undo.files[0];
    assert_eq!(file.source, Source::Todo);
    assert_eq!(file.pre(), shared(&["(A) Buy", "", "Call"]));
    assert_eq!(file.post(), shared(&["(B) Buy", "", "Call"]));
    assert_eq!(
        file.changes,
        [Change {
            kind: ChangeKind::Changed,
            before: b"(A) Buy".to_vec(),
            after: b"(B) Buy".to_vec(),
            nr_before: Nr::new(1),
            nr_after: Nr::new(1),
            own: true,
        }]
    );
}

#[test]
fn a_line_added_at_the_top_goes_before_lines_added_elsewhere() {
    let dir = folder("a\nb\nc\n", None);
    run(&dir.env(), "add", false, |tx| {
        let a = id(tx, Source::Todo, 1);
        tx.insert(Source::Todo, 1, *b"X", Path::Action);
        tx.relocate(&[a], 3);
        tx.insert(Source::Todo, 0, *b"Y", Path::Action);
        Ok(())
    })
    .unwrap();
    assert_eq!(dir.todo(), "Y\nX\nb\nc\na\n");
}

#[test]
fn undo_record_kinds_and_numbers() {
    let dir = folder("a\nb\n \t\nc\n", None);
    let out = run(&dir.env(), "mix", false, |tx| {
        let (a, c) = (id(tx, Source::Todo, 1), id(tx, Source::Todo, 4));
        tx.blank(a);
        tx.relocate(&[c], 1);
        tx.insert(Source::Todo, 0, *b"top", Path::Action);
        tx.todo.compact();
        Ok(())
    })
    .unwrap();
    let got: Vec<_> = out.undo().expect("undo").files[0]
        .changes
        .iter()
        .map(|c| {
            (
                c.kind,
                str::from_utf8(&c.before).unwrap(),
                str::from_utf8(&c.after).unwrap(),
                c.nr_before.map_or(0, Nr::get),
                c.nr_after.map_or(0, Nr::get),
            )
        })
        .collect();
    let want = [
        (ChangeKind::Removed, "a", "", 1, 0),
        (ChangeKind::Moved, "c", "c", 4, 2),
        (ChangeKind::Added, "", "top", 0, 1),
    ];
    assert_eq!(got, want);
    assert_eq!(dir.todo(), "top\nc\nb\n");
}

#[test]
fn undo_record_of_a_blanked_line() {
    let dir = folder("a\nb\n", None);
    let out = run(&dir.env(), "del", false, |tx| {
        let first = id(tx, Source::Todo, 1);
        tx.blank(first);
        Ok(())
    })
    .unwrap();
    let changes = &out.undo().expect("undo").files[0].changes;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, ChangeKind::Blanked);
    assert_eq!(changes[0].before, b"a");
    assert_eq!(dir.todo(), "\nb\n");
}

#[test]
fn orphans_are_removed() {
    let dir = folder("Buy\n", None);
    let orphan = dir.dir().join(".todo.txt.lsty-99.tmp");
    fs::write(&orphan, "junk").unwrap();
    pri(&dir.env(), &[pair(1, Some(Priority::A))]).unwrap();
    assert!(!orphan.exists());
}

#[test]
fn lock_timeout_leaves_the_file() {
    let dir = folder("Buy\n", None);
    let mut env = dir.env();
    env.timeout = Duration::from_millis(200);
    let held = held_lock(&dir.found.todo, Mode::Exclusive);
    let err = pri(&env, &[pair(1, Some(Priority::A))]).unwrap_err();
    assert_eq!(err.code(), Code::LockTimeout);
    assert_eq!(dir.todo(), "Buy\n");
    drop(held);
}

#[test]
fn a_failed_plan_writes_nothing() {
    let dir = folder("a\nb\n", None);
    let err = run(&dir.env(), "x", false, |tx| {
        let (a, b) = (id(tx, Source::Todo, 1), id(tx, Source::Todo, 2));
        tx.set(a, "A", Path::Action);
        tx.set(b, "B", Path::Action);
        Err(errs::Error::new(Code::Io, errs::Refusal::NoFreeId))
    })
    .unwrap_err();
    assert_eq!(err.message(), "no id is free");
    assert_eq!(dir.todo(), "a\nb\n");
}

#[test]
fn the_content_is_read_under_the_lock() {
    let dir = folder("Buy\n", None);
    let params = Params::new(dir.clock.clone(), &dir.config);
    let before = list::load(
        &dir.found,
        dir.config.lock_timeout,
        &Cancel::new(),
        &params,
    )
    .unwrap();
    assert!(before.at(Source::Todo, Nr::new(1).unwrap()).is_some());
    fs::write(&dir.found.todo, "Other\nBuy\n").unwrap();
    pri(&dir.env(), &[pair(2, Some(Priority::A))]).unwrap();
    assert_eq!(dir.todo(), "Other\n(A) Buy\n");
}

#[test]
fn an_archived_target_and_a_gone_one() {
    let dir = folder("Buy\n", Some("x 2026-09-28 Fix\n\n"));
    run(&dir.env(), "show", false, |tx| {
        let archived = tx.target(&Target::at(Source::Done, 1).archived())?;
        assert!(matches!(archived, Picked::Task(_)));
        let gone = tx.target(&Target::at(Source::Done, 2))?;
        let Picked::Gone(said) = gone else {
            panic!("not gone")
        };
        assert_eq!(said.cli(), b"done:2 already gone");
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_destination_is_written_first() {
    let dir = folder("a\n", Some("b\n"));
    let hooks = Order::crashing_at(2);
    let mut env: Env<'_> = dir.env();
    env.hooks = &hooks;
    let err = run(&env, "move", true, |tx| {
        let (a, b) = (id(tx, Source::Todo, 1), id(tx, Source::Done, 1));
        tx.dest = Some(Source::Done);
        tx.set(a, "A", Path::Action);
        tx.set(b, "B", Path::Action);
        Ok(())
    })
    .unwrap_err();
    assert_eq!(err.code(), Code::Io);
    assert_eq!(*hooks.seen.borrow(), ["done.txt", "todo.txt"]);
    assert_eq!(dir.done(), "B\n");
    assert_eq!(dir.todo(), "a\n");
}

#[test]
fn a_save_keeps_the_mode_the_file_was_read_with() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("a\n", Some("b\n"));
    let env = dir.env();
    for (path, mode) in [(&env.found.todo, 0o600), (&env.found.done, 0o640)] {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    run(&env, "move", true, |tx| {
        let (a, b) = (id(tx, Source::Todo, 1), id(tx, Source::Done, 1));
        tx.dest = Some(Source::Done);
        tx.set(a, "A", Path::Action);
        tx.set(b, "B", Path::Action);
        Ok(())
    })
    .unwrap();
    // The report log is saved with its mode too.
    let log = crate::discover::report_file(env.found).unwrap();
    fs::write(&log, "old\n").unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600)).unwrap();
    super::report::report(&env).unwrap();
    for (path, mode) in [(&env.found.todo, 0o600), (&env.found.done, 0o640)]
        .into_iter()
        .chain([(&log, 0o600)])
    {
        let got = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(got, mode, "{}", path.display());
    }
}

#[test]
fn same_text_stages_nothing() {
    let dir = folder("a\n", None);
    let out = run(&dir.env(), "x", false, |tx| {
        let a = id(tx, Source::Todo, 1);
        tx.set(a, "a", Path::Text);
        Ok(())
    })
    .unwrap();
    assert!(out.no_op());
}

#[test]
fn messages_come_before_warnings() {
    let dir = folder("a id:k1\nb id:k1\n", None);
    let out = run(&dir.env(), "x", false, |tx| {
        let a = id(tx, Source::Todo, 1);
        let line = tx.line_ref(a).expect("line");
        tx.push_primary(line);
        tx.say(Fixed::NoDuplicates);
        Ok(())
    })
    .unwrap();
    assert_eq!(out.messages().len(), 2, "{:?}", out.messages());
    assert_eq!(out.messages()[0], b"no duplicates");
    let messages = out.messages();
    let warning = String::from_utf8_lossy(&messages[1]);
    assert!(warning.contains("k1"), "{warning}");
}

#[test]
fn a_message_can_carry_bytes_that_are_not_text() {
    let dir = folder(b"caf\xe9 x\n", None);
    let out = run(&dir.env(), "x", false, |tx| {
        let line = tx.line(id(tx, Source::Todo, 1)).expect("line");
        let said = Of::Done(false, TaskWords::of(line));
        tx.say(tx.name(id(tx, Source::Todo, 1)).of(said));
        Ok(())
    })
    .unwrap();
    assert_eq!(out.messages(), [b"1 done: caf\xe9 x".to_vec()]);
}

/// What a plan stages in the done file while it holds only a shared lock.
const SHARED_DONE: &[fn(&mut Tx)] = &[
    |tx| {
        let b = id(tx, Source::Done, 1);
        tx.set(b, "B", Path::Action);
    },
    |tx| tx.dest = Some(Source::Done),
];

/// A plan that stages the done file under a shared lock runs again with
/// the done file locked for writing, and only that run writes.
#[test]
fn the_done_file_is_staged_only_under_its_write_lock() {
    for (stage, done) in SHARED_DONE.iter().zip(["B\n", "b\n"]) {
        let dir = folder("a\n", Some("b\n"));
        let mut runs = 0;
        run(&dir.env(), "move", false, |tx| {
            runs += 1;
            stage(tx);
            let a = id(tx, Source::Todo, 1);
            tx.set(a, "A", Path::Action);
            Ok(())
        })
        .unwrap();
        assert_eq!(runs, 2);
        assert_eq!((dir.todo().as_str(), dir.done().as_str()), ("A\n", done));
    }
}

#[test]
fn undo_is_recorded_only_when_asked_for() {
    let dir = folder("a\nb\n", None);
    let mut env = dir.env();
    let change = |tx: &mut Tx| {
        let line = tx.append(Source::Todo, *b"c", Path::Action);
        tx.push_primary(line);
        Ok(())
    };
    env.record_undo = false;
    let quiet = run(&env, "add", false, change).unwrap();
    assert!(!quiet.no_op());
    assert!(quiet.undo().is_none());
    assert_eq!(dir.todo(), "a\nb\nc\n");

    env.record_undo = true;
    let kept = run(&env, "add", false, change).unwrap();
    let undo = kept.undo().expect("a record");
    assert_eq!(undo.action, "add");
    assert_eq!(undo.files[0].pre().len(), 3);
    assert_eq!(undo.files[0].post().len(), 4);
    assert_eq!(dir.todo(), "a\nb\nc\nc\n");
}

/// The lines of an id follow each touch of a row between two questions: a
/// row that takes the id, one that changes it again, one removed, a touch
/// that changes nothing, which costs the next question no look at an id,
/// lines that join and leave an id before and after its first, and a row
/// that drops its id, touched again before its id is first asked about; a
/// row with no id, read with none, is not filed.
#[test]
fn the_holders_of_an_id_follow_each_touch() {
    let dir = folder("A id:a\nB id:b\nC\nD id:d\nE\n", None);
    run(&dir.env(), "x", false, |tx: &mut Tx| {
        assert_eq!(lines(tx, b"a"), [0]);
        set(tx, 2, b"C id:a");
        assert_eq!(lines(tx, b"a"), [0, 2]);
        set(tx, 2, b"C id:c");
        assert_eq!((lines(tx, b"a"), lines(tx, b"c")), (vec![0], vec![2]));
        tx.todo.row_mut(0).expect("a row").removed = true;
        assert_eq!(lines(tx, b"a"), [0; 0]);
        assert_eq!(lines(tx, b"b"), [1]);
        tx.todo.row_mut(1);
        let asked = || drop(tx.holders(b"b"));
        assert_eq!(super::test_util::counted(asked).looked, 0);
        assert_eq!(lines(tx, b"b"), [1]);
        lines_join_and_leave(tx);
        Ok(())
    })
    .unwrap();
}

fn lines_join_and_leave(tx: &mut Tx) {
    set(tx, 2, b"C id:b");
    assert_eq!(lines(tx, b"b"), [1, 2]);
    set(tx, 1, b"B");
    assert_eq!(tx.holders(b"b").first().map(|at| at.index), Some(2));
    set(tx, 1, b"B id:b");
    assert_eq!(lines(tx, b"b"), [1, 2]);
    set(tx, 3, b"D");
    assert_eq!(lines(tx, b"b"), [1, 2]);
    tx.todo.row_mut(3);
    assert_eq!(lines(tx, b"d"), [0; 0]);
    set(tx, 4, b"E +p");
    assert_eq!(lines(tx, b"d"), [0; 0]);
    let e = LineRef {
        source: Source::Todo,
        index: 4,
    };
    assert!(!tx.holders.borrow().files(e));
    // twins would refuse the write
    set(tx, 2, b"C");
}

/// The todo rows that will be written with `id`, by index.
fn lines(tx: &Tx, id: &[u8]) -> Vec<usize> {
    tx.holders(id).iter().map(|at| at.index).collect()
}

/// Stages `raw` as the todo row `index`.
fn set(tx: &mut Tx, index: usize, raw: &[u8]) {
    tx.todo.row_mut(index).expect("a row").raw = Arc::from(raw);
}

#[test]
fn the_list_after_is_rebuilt_only_when_something_staged_changes() {
    let dir = folder("a\nb\n", None);
    let env = dir.env();
    run(&env, "x", false, |tx: &mut Tx| {
        let first = tx.snapshot_after(&env);
        let again = tx.snapshot_after(&env);
        assert!(Arc::ptr_eq(&first, &again));
        let at = tx.append(Source::Todo, *b"c", Path::Action);
        let added = tx.snapshot_after(&env);
        assert!(!Arc::ptr_eq(&first, &added));
        assert_eq!(added.todo().lines.len(), 3);
        // a change and its reverse still rebuild: the list is right
        // either way
        let row = tx.todo.row_mut(at.index).expect("the added row");
        row.raw = Arc::from(&b"d"[..]);
        let set = tx.snapshot_after(&env);
        assert_eq!(set.todo().lines[2].raw(), b"d");
        let row = tx.todo.row_mut(at.index).expect("the added row");
        row.raw = Arc::from(&b"c"[..]);
        let back = tx.snapshot_after(&env);
        assert!(!Arc::ptr_eq(&set, &back));
        assert_eq!(back.todo().lines[2].raw(), b"c");
        tx.done.set_order(Vec::new());
        assert!(!Arc::ptr_eq(&back, &tx.snapshot_after(&env)));
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_staged_file_never_takes_a_state_twice() {
    let dir = folder("a\n", Some("x b\n"));
    let env = dir.env();
    run(&env, "x", false, |tx: &mut Tx| {
        let mut seen = std::collections::HashSet::new();
        assert!(seen.insert(tx.todo.state()));
        assert!(seen.insert(tx.done.state()));
        let steps: [fn(&mut Tx); 8] = [
            |tx| {
                tx.append(Source::Todo, *b"c", Path::Action);
            },
            |tx| {
                tx.todo.row_mut(0);
            },
            |tx| tx.todo.end_open_after(0),
            |tx| {
                tx.todo.insert(0, Arc::from(&b"d"[..]), Path::Action);
            },
            |tx| tx.todo.relocate(&[0], 0),
            |tx| tx.todo.compact(),
            |tx| {
                tx.todo.push_row(Row::added(
                    Arc::from(&b"e"[..]),
                    Path::Action,
                    None,
                ));
            },
            |tx| tx.todo.set_order(vec![0]),
        ];
        for (i, step) in steps.into_iter().enumerate() {
            step(tx);
            assert!(seen.insert(tx.todo.state()), "step {i}");
        }
        Ok(())
    })
    .unwrap();
}

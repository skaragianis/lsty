use std::sync::Arc;

use super::{
    staged::{Path, Row, SCANNED, StagedFile},
    test_util::{folder, snapshot as test_snapshot},
    tx::Tx,
};
use crate::{
    errs::Source,
    lineid::fuzzing::Lcg,
    list::{Snapshot, Task, TaskId},
    todotxt::File,
};

/// A todo file and a done file.
type Pair = (&'static [u8], &'static [u8]);

/// Todo and done files that end in every way a file can.
const FILES: &[Pair] = &[
    (b"a\nb\nc\n", b"x 2026-01-01 d\n"),
    (b"a\nb\nc", b"x 2026-01-01 d"),
    (b"(A) a\r\nb +p\r\nc @x\r\n", b"x d\r\n"),
    (b"\xEF\xBB\xBFa\nb\n", b"\xEF\xBB\xBFx d\n"),
    (b"a\n\nb\n  \nc\n", b"\n"),
    (b"a\nb\xFF\nc\r", b""),
    (b"a\n\xEF\xBB\xBFb\nc\n", b"x d\n\xEF\xBB\xBFx e\n"),
    (b"", b""),
    (b"a\rb\nc id:c1\nd dep:c1\n", b"x 2026-01-01 e id:e1\n"),
    (b"x done here\nopen\n", b"x d\nx e"),
    (b"a\r\nb\nc\r\n", b"x d\n"),
];

type Edit = fn(&mut Tx);

fn tasks(tx: &Tx) -> Vec<TaskId> {
    tx.snap
        .in_source(Source::Todo)
        .iter()
        .map(Task::task_id)
        .collect()
}

fn first(tx: &Tx) -> Option<TaskId> {
    tasks(tx).first().copied()
}

fn last(tx: &Tx) -> Option<TaskId> {
    tasks(tx).last().copied()
}

const EDITS: &[(&str, Edit)] = &[
    ("nothing", |_| {}),
    ("set the first", |tx| {
        if let Some(id) = first(tx) {
            tx.set(id, "z +new", Path::Action);
        }
    }),
    ("set the last", |tx| {
        if let Some(id) = last(tx) {
            tx.set(id, "(B) z due:2026-01-01", Path::Action);
        }
    }),
    ("set the first to end with a carriage return", |tx| {
        if let Some(id) = first(tx) {
            tx.set(id, "q\r", Path::Action);
        }
    }),
    ("set the last to end with a carriage return", |tx| {
        if let Some(id) = last(tx) {
            tx.set(id, "q\r", Path::Action);
        }
    }),
    ("set the first to two lines", |tx| {
        if let Some(id) = first(tx) {
            tx.set(id, "p\nq", Path::Action);
        }
    }),
    ("blank the first", |tx| {
        if let Some(id) = first(tx) {
            tx.blank(id);
        }
    }),
    ("blank the last", |tx| {
        if let Some(id) = last(tx) {
            tx.blank(id);
        }
    }),
    ("blank the first and compact", |tx| {
        if let Some(id) = first(tx) {
            tx.blank(id);
        }
        tx.todo.compact();
        tx.done.compact();
    }),
    ("insert at the top", |tx| {
        tx.insert(Source::Todo, 0, *b"top", Path::Text);
    }),
    ("insert after line 1, twice", |tx| {
        tx.insert(Source::Todo, 1, *b"one", Path::Text);
        tx.insert(Source::Todo, 1, *b"two", Path::Text);
    }),
    ("append to both", |tx| {
        tx.append(Source::Todo, *b"end", Path::Text);
        tx.append(Source::Done, *b"x 2026-02-02 end", Path::Text);
    }),
    ("relocate the last to the top", |tx| {
        if let Some(id) = last(tx) {
            tx.relocate(&[id], 0);
        }
    }),
    ("relocate the first to the end", |tx| {
        if let Some(id) = first(tx) {
            tx.relocate(&[id], usize::MAX);
        }
    }),
    ("move the first to done as read", |tx| {
        if let Some(id) = first(tx) {
            let raw = tx.line(id).map_or_default(|l| l.raw().to_vec());
            tx.send_to(Source::Done, id, raw).expect("sent");
        }
    }),
    ("move the last to done, changed", |tx| {
        if let Some(id) = last(tx) {
            tx.send_to(Source::Done, id, *b"x 2026-03-03 moved")
                .expect("sent");
        }
        tx.todo.compact();
    }),
];

fn snapshot(todo: &[u8], done: &[u8]) -> Snapshot {
    test_snapshot(&folder("", None), todo, done)
}

/// Whether `line` of `after` shares its bytes with a line `snap` holds.
fn reused(snap: &Snapshot, after: &File, nr: usize) -> bool {
    let Some(line) = after.lines.get(nr - 1) else {
        return false;
    };
    let shared = line.shared();
    [snap.todo(), snap.done()]
        .into_iter()
        .flat_map(|file| &file.lines)
        .any(|read| Arc::ptr_eq(&read.shared(), &shared))
}

#[test]
fn the_file_after_a_write_is_what_its_bytes_parse_to() {
    for (todo, done) in FILES {
        for (_, edit) in EDITS {
            let mut tx = Tx::new(snapshot(todo, done), false);
            edit(&mut tx);
            // `after_file` checks itself against the parse in debug builds
            for file in [&tx.todo, &tx.done] {
                drop(file.after_file(&tx.snap));
            }
        }
    }
}

#[test]
fn lines_as_read_are_not_parsed_again() {
    let mut tx = Tx::new(snapshot(b"a\nb\nc\n", b"x d\n"), false);
    let ids = tasks(&tx);
    tx.set(ids[1], "changed", Path::Action);
    let raw = tx.line(ids[2]).map_or_default(|l| l.raw().to_vec());
    tx.send_to(Source::Done, ids[2], raw).expect("sent");
    let todo = tx.todo.after_file(&tx.snap);
    let done = tx.done.after_file(&tx.snap);
    assert!(reused(&tx.snap, &todo, 1));
    assert!(!reused(&tx.snap, &todo, 2));
    assert!(reused(&tx.snap, &done, 1));
    assert!(
        reused(&tx.snap, &done, 2),
        "a moved line is the line it was"
    );
}

#[test]
fn an_appended_line_takes_the_first_line_ending_and_keeps_the_mark() {
    for (before, after) in [
        (&b"a\r\nb"[..], &b"a\r\nb\r\nc\r\n"[..]),
        (b"a\r\nb\n", b"a\r\nb\nc\r\n"),
        (b"\xEF\xBB\xBFa\n", b"\xEF\xBB\xBFa\nc\n"),
        // a carriage return that ends a text is not taken for a line end
        (b"a\nb\r", b"a\nb\r\r\nc\n"),
    ] {
        let mut tx = Tx::new(snapshot(before, b""), false);
        tx.append(Source::Todo, *b"c", Path::Text);
        assert_eq!(tx.todo.seal().bytes, after);
    }
}

#[test]
fn a_line_that_reads_back_otherwise_makes_the_file_parse_whole() {
    // a byte order mark that opens the file once the line before is gone
    let mut tx = Tx::new(snapshot(b"a\n\xEF\xBB\xBFb\n", b""), false);
    if let Some(id) = first(&tx) {
        tx.blank(id);
    }
    tx.todo.compact();
    let after = tx.todo.after_file(&tx.snap);
    assert!(after.bom);
}

#[test]
fn a_file_is_changed_when_its_bytes_differ_from_the_file_read() {
    for (todo, done) in FILES {
        for (name, edit) in EDITS {
            let mut tx = Tx::new(snapshot(todo, done), false);
            edit(&mut tx);
            for (file, read) in [(&tx.todo, todo), (&tx.done, done)] {
                let sealed = file.seal();
                assert_eq!(
                    sealed.changed,
                    sealed.bytes != *read,
                    "{name}: {todo:?} {done:?} -> {:?}",
                    sealed.bytes,
                );
            }
        }
    }
}

#[test]
fn a_line_set_back_to_its_text_leaves_the_file_unchanged() {
    let mut tx = Tx::new(snapshot(b"a\nb\nc", b""), false);
    let ids = tasks(&tx);
    tx.set(ids[1], "other", Path::Action);
    assert!(tx.todo.seal().changed);
    tx.set(ids[1], "b", Path::Action);
    assert!(!tx.todo.seal().changed);
}

#[test]
fn staged_lines_share_the_bytes_read() {
    let mut tx = Tx::new(snapshot(b"a\nb\n", b"x d\n"), false);
    let ids = tasks(&tx);
    tx.set(ids[0], "changed", Path::Action);
    let read = tx.snap.todo();
    let [first, second] = [&tx.todo.rows()[0], &tx.todo.rows()[1]];
    assert!(Arc::ptr_eq(&first.orig, &read.lines[0].shared()));
    assert!(!Arc::ptr_eq(&first.raw, &first.orig));
    assert!(Arc::ptr_eq(&second.orig, &read.lines[1].shared()));
    assert!(Arc::ptr_eq(&second.raw, &second.orig));
}

/// Where a line goes that follows original line `nr`, worked out the
/// slow way over a plain order.
fn model_after(order: &[usize], orig_len: usize, nr: usize) -> usize {
    nr.min(orig_len)
        .checked_sub(1)
        .and_then(|i| order.iter().position(|&o| o == i))
        .map_or(0, |at| at + 1)
}

/// The order a line added after `after` makes, worked out the slow way.
fn model_insert(
    file: &StagedFile,
    orig_len: usize,
    after: usize,
) -> Vec<usize> {
    let mut order = file.order().to_vec();
    let mut at = model_after(&order, orig_len, after);
    while let Some(&next) = order.get(at) {
        let row = &file.rows()[next];
        if !(row.added && row.anchor.is_some_and(|a| a as usize == after)) {
            break;
        }
        at += 1;
    }
    order.insert(at, file.rows().len());
    order
}

/// The order random moves, inserts and appends make is the one a slow walk
/// gives, and every row they add is logged as touched.
#[test]
fn many_insertions_keep_the_order_a_slow_walk_gives() {
    let todo: Vec<u8> = (0..40)
        .flat_map(|i| {
            if i % 7 == 3 {
                "\n".to_owned()
            } else {
                format!("t{i}\n")
            }
            .into_bytes()
        })
        .collect();
    for seed in 0..4 {
        let mut tx = Tx::new(snapshot(&todo, b"x 2026-01-01 d\n"), false);
        let orig_len = tx.todo.rows().len();
        tx.todo.take_touched();
        walk(&mut tx, seed, orig_len);
        // a row not logged as touched has the text it was read with
        let logged = tx.todo.take_touched();
        let rows = tx.todo.rows();
        let unlogged = (0..rows.len())
            .filter(|&i| !rows[i].as_read())
            .find(|i| !logged.contains(i));
        assert_eq!(unlogged, None, "seed {seed}");
    }
}

/// 600 random steps of `tx.todo`, each asking where up to two rows are,
/// every eleventh all of them, of the order the slow walk gives.
fn walk(tx: &mut Tx, seed: u64, orig_len: usize) {
    let mut rng = Lcg(12345 + 977 * seed);
    for step in 0..600 {
        let file = &mut tx.todo;
        match rng.below(10) {
            0 => {
                let index = rng.below(orig_len);
                let after = rng.below(orig_len + 3);
                if after.min(orig_len).checked_sub(1) == Some(index) {
                    continue;
                }
                file.relocate(&[index], after);
            }
            1 => {
                let mut expect = file.order().to_vec();
                expect.retain(|&i| !file.rows()[i].raw.is_empty());
                file.compact();
                assert_eq!(file.order(), expect, "step {step}");
            }
            2 => {
                let index = file.rows().len();
                file.append(Arc::from(&b"tail"[..]), Path::Text);
                assert_eq!(file.order().last(), Some(&index), "step {step}");
            }
            _ => {
                // mostly the end of the file, as a move into it is
                let after = if rng.below(3) == 0 {
                    rng.below(orig_len + 3)
                } else {
                    orig_len
                };
                let index = file.rows().len();
                let mut expect = model_insert(file, orig_len, after);
                // the others of a block follow its first
                let at = expect.iter().position(|&i| i == index);
                let block = index..index + 1 + rng.below(3);
                let others = block.clone().skip(1);
                let next = at.map_or(0, |at| at + 1);
                expect.splice(next..next, others);
                for _ in block.clone() {
                    let new = Arc::from(&b"new"[..]);
                    file.hold(Row::added(new, Path::Action, None));
                }
                assert_eq!(file.place(after, index), block, "step {step}");
                assert_eq!(file.order(), expect, "step {step}");
            }
        }
        asked_after(file, &mut rng, step);
    }
}

/// Asks up to two rows where they are, and every eleventh step all.
fn asked_after(file: &StagedFile, rng: &mut Lcg, step: usize) {
    for _ in 0..rng.below(3) {
        let row = rng.below(file.rows().len());
        let slow = file.order().iter().rposition(|&o| o == row);
        assert_eq!(file.position(row), slow, "step {step} row {row}");
    }
    if step.is_multiple_of(11) {
        all_positions(file, step);
    }
}

/// Checks the position of every row against the order.
fn all_positions(file: &StagedFile, step: usize) {
    let mut all = vec![None; file.rows().len()];
    for (at, &i) in file.order().iter().enumerate() {
        all[i] = Some(at);
    }
    let held = file.positions();
    for (i, &at) in all.iter().enumerate() {
        assert_eq!(held.get(i), at, "step {step} row {i}");
    }
}

/// Asks `position` of each row of `want` and says how many rows the asks
/// made a pass over, from `start`.
fn asked(file: &StagedFile, want: &[(usize, Option<usize>)]) -> usize {
    let start = SCANNED.get();
    for &(row, at) in want {
        assert_eq!(file.position(row), at, "row {row}");
    }
    SCANNED.get() - start
}

#[test]
fn a_row_is_asked_for_without_a_pass_over_the_file() {
    let todo: String = (0..10)
        .map(|i| {
            if i == 7 {
                "\n".into()
            } else {
                format!("t{i}\n")
            }
        })
        .collect();
    let mut tx = Tx::new(snapshot(todo.as_bytes(), b""), false);
    let file = &mut tx.todo;
    let new = || Arc::from(&b"new"[..]);
    // an append to a file nobody asked about keeps nothing, empty or not
    file.append(new(), Path::Action);
    assert_eq!(file.held(), 0);
    let mut none = Tx::new(snapshot(b"", b""), false);
    none.todo.append(new(), Path::Action);
    assert_eq!(none.todo.held(), 0);
    file.compact();
    // the first three asks each walk the ten rows written and make no table
    for _ in 0..3 {
        assert_eq!(asked(file, &[(3, Some(3))]), 10);
        assert_eq!(file.held(), 0);
    }
    // the fourth fills it from the ten, the next ask none
    assert_eq!(asked(file, &[(3, Some(3))]), 10);
    assert_eq!(asked(file, &[(3, Some(3)), (8, Some(7))]), 0);
    // an append after that is held
    let tail = file.append(new(), Path::Action);
    assert_eq!(asked(file, &[(tail, Some(10))]), 0);
    inserted_after_a_fill(file);
    a_new_order_forgets_them(file);
}

/// A new order forgets the positions: the ask walks again, no table.
fn a_new_order_forgets_them(file: &mut StagedFile) {
    file.set_order(file.order().to_vec());
    assert_eq!(asked(file, &[(3, Some(4))]), 14);
    assert_eq!(file.held(), 0);
}

/// What the asks hold after two inserts after row 4 of a filled file of ten
/// rows written, row 7 not, and one more row added at its end.
fn inserted_after_a_fill(file: &mut StagedFile) {
    let new = || Arc::from(&b"new"[..]);
    // two inserts after row 4: rows above it stay, rows below it are two
    // further down, whatever the ask
    file.insert(5, new(), Path::Action);
    file.insert(5, new(), Path::Action);
    let held = [(2, Some(2)), (4, Some(4)), (5, Some(7)), (9, Some(10))];
    assert_eq!(asked(file, &held), 0);
    // a row that is not written has no place
    assert_eq!(asked(file, &[(7, None)]), 0);
    // a row added since is found by a pass from the first insert, and
    // then the rest by none
    assert_eq!(asked(file, &[(12, Some(5))]), 13 - 5);
    assert_eq!(asked(file, &held), 0);
    // an insert above them: the rows above it are held, the rows below it
    // are one further down
    let above = file.insert(2, new(), Path::Action);
    assert_eq!(asked(file, &[(1, Some(1)), (9, Some(11))]), 0);
    assert_eq!(asked(file, &[(above, Some(2))]), 14 - 2);
}

/// A todo file of 300 lines, every third done, and a done file of one.
fn many_done() -> Tx {
    let todo: String = (0..300)
        .map(|i| {
            if i % 3 == 0 {
                format!("x 2026-02-02 moved{i}\n")
            } else {
                format!("open{i}\n")
            }
        })
        .collect();
    Tx::new(snapshot(todo.as_bytes(), b"x 2026-01-01 d\n"), false)
}

fn done_ids(tx: &Tx) -> Vec<TaskId> {
    tasks(tx)
        .into_iter()
        .filter(|&id| tx.line(id).is_some_and(|l| l.raw().starts_with(b"x ")))
        .collect()
}

/// Seals the done file and checks the moved lines follow the old one in order.
fn assert_moved_in_order(tx: &Tx) {
    let bytes = tx.done.seal().bytes;
    let moved: Vec<String> = (0..300)
        .step_by(3)
        .map(|i| format!("x 2026-02-02 moved{i}\n"))
        .collect();
    let moved = moved.concat();
    let expect = format!("x 2026-01-01 d\n{moved}");
    assert_eq!(String::from_utf8_lossy(&bytes), expect);
    assert_eq!(tx.primaries().len(), 100);
}

#[test]
fn moving_many_done_lines_keeps_file_order_after_the_old_ones() {
    let mut tx = many_done();
    for id in done_ids(&tx) {
        let raw = tx.line(id).map_or_default(|l| l.raw().to_vec());
        tx.send_to(Source::Done, id, raw).expect("sent");
    }
    assert_moved_in_order(&tx);
}

#[test]
fn archiving_many_done_lines_keeps_file_order_after_the_old_ones() {
    let mut tx = many_done();
    assert_eq!(tx.move_done_lines(None).expect("moved").count, 100);
    assert_moved_in_order(&tx);
}

/// Path, text, removed, and whether a text edit made the row a line.
type Edited = (Path, &'static [u8], bool, bool);

const EDITED: &[Edited] = &[
    (Path::Text, b"a", false, true),
    (Path::Line, b"a", false, true),
    (Path::Head, b"a", false, true),
    (Path::Action, b"a", false, false),
    (Path::Text, b"a", true, false),
    (Path::Text, b"", false, false),
    (Path::Text, b" \t", false, false),
];

#[test]
fn only_a_line_set_by_text_that_is_still_there_was_edited() {
    for &(path, raw, removed, want) in EDITED {
        let mut row = Row::added(Arc::from(raw), path, None);
        row.removed = removed;
        let got = row.edited_line().map(|line| line.raw().to_vec());
        let want = want.then(|| raw.to_vec());
        assert_eq!(got, want, "{path:?} {raw:?} removed {removed}");
    }
}

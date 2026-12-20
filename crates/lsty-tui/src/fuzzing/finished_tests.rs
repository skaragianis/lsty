//! The checks of a finished move: the copies it leaves, the line it names
//! and the lines the key saw.

use super::*;

/// The todo file before a finish, the copies the done file held before and
/// holds after, the lines acted on, the undo or redo it is, and whether the
/// finish holds.
type Finish = (
    &'static [u8],
    usize,
    &'static [(usize, usize)],
    usize,
    Option<Action>,
    bool,
);

/// The files before and after a key, its pairs, the done lines it wrote over
/// with the bytes they held, and how many it archived.
type Wrote<'a> = (&'a Files, &'a [Pair], &'a [Spot], usize);

/// A key that finishes an interrupted move writes, and leaves one line with
/// its id of the two the move found, twins aside, and says each move its step
/// finished and no other; an undo or a redo gives the files back whatever ids
/// they share, and writes too: the todo file before the key, the copies the
/// done file held before and holds after, the lines acted on, the undo or
/// redo.
pub(super) fn finished_moves_leave_one_copy_of_each_id() {
    let copies = |n: usize| b"x 2026-09-01 Kept id:o\n".repeat(n);
    let rows: [Finish; 8] = [
        (b"B id:o", 2, &[], 2, None, true),
        (b"A", 1, &[], 1, None, false),
        (b"A", 1, &[], 1, Some(Action::Redo), false),
        // a twin left, a line lost
        (b"A id:o", 1, &[], 2, None, false),
        (b"A id:o", 2, &[], 1, None, false),
        (b"A", 0, &[], 2, Some(Action::Undo), true),
        (b"A id:o\nB id:o", 1, &[(0, 0), (0, 1)], 2, None, true),
        (b"A id:o\nB", 1, &[(0, 0), (0, 1)], 1, None, true),
    ];
    let shown = HashMap::new();
    let pairs = sent([&NONE, &[Vec::new(), copies(1)]]);
    let holds = |(todo, was, seen, now, aim, _): Finish,
                 told: &[u32],
                 onto: &[Spot]| {
        let before = [todo.to_vec(), copies(was)];
        let after = [b"A".to_vec(), copies(now)];
        let mut press = press(&shown, seen);
        (press.aim, press.pairs, press.onto) = (aim, &pairs, onto);
        let told = told.iter().map(|&n| line(n, true));
        press.said = read(told.map(|n| C::FinishedMove(n, b"o".to_vec())));
        (press.files, press.moved[1]) = ([&before, &after], &SAME[..was]);
        // the lines it gives are of the done file
        let finish = || finished(&press, press.files);
        catch_unwind(AssertUnwindSafe(finish))
            .is_ok_and(|had| had.iter().all(|at| at.0 == 1))
    };
    for row in rows {
        assert_eq!(holds(row, &[1], &[(1, 0)]), row.5, "{row:?}");
    }
    // none finished, another than the one said, one more
    for onto in [&[][..], &[(1, 1)], &[(1, 0), (1, 1)]] {
        assert!(!holds(rows[0], &[1], onto), "{onto:?}");
    }
    // two tasks of one id, each finished onto a copy of its own, told in the
    // order of the list
    let two = (&b"B id:o\nC id:o"[..], 2, &[][..], 2, None, true);
    for told in [[1, 2], [2, 1]] {
        assert!(holds(two, &told, &[(1, 0), (1, 1)]), "{told:?}");
    }
    opened_copies_stay();
    copies_are_seen_with_their_task();
    finished_moves_are_named(&copies(1));
    // The copy a finish wrote over is archived, though it holds the bytes
    // it held; a line beside it, one not written on or not sent is not.
    let done = |text: &[u8]| [Vec::new(), text.to_vec()];
    let other = [&copies(1)[..], b"x 2026-09-01 K id:p"].concat();
    let (copy, both) = (done(&copies(1)), done(&other));
    let pairs = sent([&done(b""), &copy]);
    // nor is a line that landed open
    let open = done(b"Kept id:o");
    let opened = sent([&done(b""), &open]);
    let cases: [Wrote<'_>; 5] = [
        (&open, &opened, &[(1, 0)], 0),
        (&copy, &pairs, &[(1, 0)], 1),
        (&both, &pairs, &[(1, 0)], 1),
        (&both, &pairs, &[], 0),
        (&copy, &[], &[(1, 0)], 0),
    ];
    for (files, pairs, onto, n) in cases {
        let mut press = press(&shown, &[]);
        (press.files, press.pairs, press.onto) = ([files; 2], pairs, onto);
        assert_eq!(archived(&press, |_| true), n, "{pairs:?} {onto:?}");
    }
}

/// A done todo line that the key opened stays, so its move is no pair of the
/// step. One that was open, that the key made, or whose done copy is still
/// there is refused; one the step moved a task onto is a pair as any.
fn opened_copies_stay() {
    let shown = HashMap::new();
    let (copy, open) = (&b"x 2026-09-29 A id:o"[..], &b"A id:o"[..]);
    let (todo, done) = (open.to_vec(), copy.to_vec());
    let pairs = [Pair { todo, done }];
    let holds = |was: &[u8], left: &[u8], to, pairs: &[Pair]| {
        let before = [was.to_vec(), copy.to_vec()];
        let after = [open.to_vec(), left.to_vec()];
        let mut press = press(&shown, &[]);
        press.said = read([C::FinishedMove(line(1, false), b"o".to_vec())]);
        (press.files, press.pairs) = ([&before, &after], pairs);
        press.moved = [to, &SAME[..1]];
        let finish = || finished(&press, press.files);
        catch_unwind(AssertUnwindSafe(finish)).is_ok()
    };
    let same = &SAME[..1];
    assert!(holds(copy, b"", same, &[]));
    assert!(holds(copy, b"", same, &pairs));
    assert!(!holds(open, b"", same, &[]));
    assert!(!holds(copy, b"", &[None], &[]));
    assert!(!holds(copy, copy, same, &[]));
}

/// A copy the key reached before the task whose move it finished onto it is
/// left as it was, and after it is that task, not seen again: the copy of no
/// other task, and of none for a done line that holds the task's bytes.
fn copies_are_seen_with_their_task() {
    let shown = HashMap::new();
    let pair = |todo: &[u8], done: &[u8]| Pair {
        todo: todo.to_vec(),
        done: done.to_vec(),
    };
    let seen = |before: [&[u8]; 2], done: &[u8], pairs: &[Pair], at| {
        let (before, after) =
            (before.map(<[u8]>::to_vec), [Vec::new(), done.to_vec()]);
        let mut press = press(&shown, at);
        (press.files, press.pairs) = ([&before, &after], pairs);
        press.moved = [&[None, None], &SAME[..2]];
        let text = |l: &[u8]| String::from_utf8(l.to_vec()).unwrap();
        let seen = seen_lines(&press).into_iter();
        seen.map(|(was, left, _)| (text(was), text(left)))
            .collect::<Vec<_>>()
    };
    let is = |was: &str, left: &str| (was.to_owned(), left.to_owned());
    let pairs = [
        pair(b"A id:a", b"x A id:a k:1"),
        pair(b"B id:b", b"x B id:b k:1"),
    ];
    assert_eq!(
        seen(
            [b"A id:a\nB id:b", b"x B id:b\nx A id:a"],
            b"x B id:b k:1\nx A id:a k:1",
            &pairs,
            &[(0, 0), (1, 0), (0, 1), (1, 1)],
        ),
        [
            is("A id:a", ""),
            is("x B id:b", "x B id:b"),
            is("B id:b", "")
        ]
    );
    let same = b"x A id:a";
    assert_eq!(
        seen(
            [same, b"x A id:a k:1\nx A id:a"],
            b"x A id:a\nx A id:a",
            &[pair(same, same)],
            &[(1, 1), (1, 0), (0, 0)],
        ),
        [
            is("x A id:a", "x A id:a"),
            is("x A id:a k:1", "x A id:a k:1"),
            is("x A id:a", ""),
        ]
    );
}

/// A finished move is named by the line it names: the row of a step and
/// the line its undo retells are one; an id names the one line that
/// holds it. That line holds an id a line the key acted on holds, or the
/// key is an undo or a redo.
fn finished_moves_are_named(copies: &[u8]) {
    let shown = HashMap::new();
    let files = [b"Blocker id:b\nC id:c\n".to_vec(), copies.to_vec()];
    let named = |n, rows: &Rows, aim| {
        let mut press = press(rows, &[(0, 0), (1, 0)]);
        (press.said, press.files) =
            (read([C::FinishedMove(n, Vec::new())]), [&files; 2]);
        press.aim = aim;
        let name = || name_finished(&mut press, rows);
        catch_unwind(AssertUnwindSafe(name)).ok()?;
        Some(press.said.clauses.swap_remove(0).kind)
    };
    let rows = HashMap::from([(1, (0, 0)), (2, (0, 1))]);
    let step = named(row(1), &rows, None);
    assert_eq!(step, Some(Kind::Finished(Name::Line(1))));
    assert_eq!(named(id("b"), &shown, None), step);
    assert_eq!(named(line(1, false), &shown, None), step);
    let done = Some(Kind::Finished(Name::Done(1)));
    assert_eq!(named(id("o"), &shown, None), done);
    assert_eq!(named(row(2), &rows, None), None);
    assert_eq!(named(id("c"), &shown, None), None);
    let undone = Some(Kind::Finished(Name::Line(2)));
    assert_eq!(named(id("c"), &shown, Some(Action::Undo)), undone);
}

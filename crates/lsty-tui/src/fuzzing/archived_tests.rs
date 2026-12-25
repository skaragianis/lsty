//! The checks of an archived task: an echo names it by the line before the
//! key, a note of its claim by the done line it went to, and an archive named
//! by its id by the done line the key wrote. A note of the claim of a task
//! taken out names it by the line it had.

use super::*;

/// An archived echo says a done line the files did not have before, and
/// names its task by the line before the key, whose words a line of only a
/// claim tag does not keep once done; the line done keeps the words it had.
pub(super) fn echoes_say_the_line_before(
    echo: impl Fn(Vec<C>, [&Files; 2]) -> bool,
) {
    let wontdo = of(1, O::Done(true, task_words("E")));
    let archived_wontdo = || vec![wontdo.clone(), archived_to(None)];
    let archived_done = |text| vec![done(1, text), archived_to(None)];
    let owner = b"owner:agent3".as_slice();
    let todos = |line: &[u8]| [line.to_vec(), b"x D id:a\nx F id:f".to_vec()];
    let (fresh, bare) = (todos(b"E id:e"), todos(owner));
    let closed = |line: &[u8]| {
        let done = [b"x D id:a\nx F id:f\n".as_slice(), line].concat();
        [Vec::new(), done]
    };
    let [after_e, after_bare] = [
        closed(b"x 2026-09-29 E id:e"),
        closed(b"x 2026-09-29 owner:agent3"),
    ];
    assert!(!echo(archived_wontdo(), [&fresh, &after_e]));
    assert!(echo(archived_done("E"), [&fresh, &after_e]));
    assert!(!echo(archived_done("E"), [&after_e, &after_e]));
    assert!(!echo(archived_done("zz"), [&fresh, &after_e]));
    assert!(echo(archived_done("owner:agent3"), [&bare, &after_bare]));
    // The same line done in place says the words of the line before it.
    let open = [owner.to_vec(), Vec::new()];
    let shut = [b"x 2026-09-29 owner:agent3".to_vec(), Vec::new()];
    assert!(echo(vec![done(1, "owner:agent3")], [&open, &shut]));
    // A line done with other words than it had is not the task done.
    let after_g = closed(b"x 2026-09-29 G id:e");
    assert!(!echo(archived_done("E"), [&fresh, &after_g]));
    let [e, g] = [b"x 2026-09-29 E id:e", b"x 2026-09-29 G id:e"]
        .map(|l| [l.to_vec(), Vec::new()]);
    let open = [b"E id:e".to_vec(), Vec::new()];
    assert!(echo(vec![done(1, "E")], [&open, &e]));
    assert!(!echo(vec![done(1, "E")], [&open, &g]));
}

/// A done line the press's step paired with todo lines is judged on each
/// of their bytes, true when any holds: no file tells apart the lines
/// a completing made the same. A todo line of those bytes is no move.
pub(super) fn sent_notes(side: &Side) {
    let pair = |todo: &str, done: &str| Pair::of(todo, done);
    let done = "x 2026-09-29 G started:2026-09-29T0700Z id:g";
    let pairs = [
        pair(&format!("{CLAIM} id:g"), done),
        pair(&done[13..], done),
    ];
    let before = [format!("{CLAIM} id:g\nB").into_bytes(), Vec::new()];
    let after = [b"B".to_vec(), done.as_bytes().to_vec()];
    let note = claim(id("g"), WAS, false);
    let sent = (&[][..], None, &pairs[..]);
    assert!(says(side, (note, false), (&before, &after), sent));
    let files = |line: &str| [line.as_bytes().to_vec(), Vec::new()];
    let (before, after) = (files("G id:g"), files(done));
    let note = claim(id("g"), WAS, false);
    let sent = (&[(0, 0)][..], None, &pairs[..]);
    assert!(!says(side, (note, false), (&before, &after), sent));
}

/// The files before and after a key, whether a row shows the done line
/// `id:b` finds, and whether `archived to done.txt as id:b` holds.
type ById<'a> = (&'a Files, Files, bool, bool);

/// `archived to done.txt as id:b` names a done line the key wrote, that the
/// id finds alone and no row shows.
pub(super) fn archived_by_id() {
    let files = |todo: &[u8], done: &[u8]| [todo.to_vec(), done.to_vec()];
    let (b, x) = (b"x 2026-09-29 B id:b".as_slice(), b"x D id:a".as_slice());
    let before = files(b"A\nB id:b", x);
    let both = [x, b"\n", b].concat();
    let d = b"x D id:b".as_slice();
    let two = files(b"A", &[d, b"\n", b].concat());
    let rows: [ById<'_>; 5] = [
        (&before, files(b"A", &both), false, true),
        (&before, files(b"A", &both), true, false),
        (&files(b"A", &both), files(b"A", &both), false, false),
        (&before, files(b"A\nC id:b", &both), false, false),
        (&before, two, false, false),
    ];
    for (before, after, shown, holds) in rows {
        let at = HashMap::from([(1, (1, 1))]);
        let now = if shown { at } else { HashMap::new() };
        let moved = [0, 1].map(|f| rows_kept((&before[f], &after[f])));
        let mut press = press(&now, &[]);
        press.said = read([C::Archived(file(Source::Done), Some(id("b")))]);
        press.files = [before, &after];
        press.moved = [&moved[0], &moved[1]];
        let held = || archived_as(&now, &press);
        let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
        assert_eq!(held, holds, "{after:?} {shown}");
    }
}

/// The name a note says a claim is gone from, the todo file before a redo and
/// after it, where it put each line, the line the row 1 shows before it and
/// after it, whether the note holds, and whether no row shows its line.
type Took<'a> = (
    lsty_core::errs::Name,
    [&'a str; 2],
    &'a [Option<usize>],
    [usize; 2],
    [bool; 2],
);

/// A note of the claim of a task the key took out, or left a blank line of,
/// is of the line it had in the list before the key, whatever stands on that
/// line now; a task that stayed is named by the line it has.
pub(super) fn took_out(side: &Side) {
    let todo = |n| line(n, false);
    let files = |todo: &str| [todo.as_bytes().to_vec(), Vec::new()];
    let held = |(name, text, moved, rows, _): &Took<'_>| {
        let [before, after] = text.map(files);
        let [was, now] = rows.map(|at| HashMap::from([(1, (0, at))]));
        let mut press = press(&was, &[]);
        (press.files, press.listed) = ([&before, &after], &before);
        (press.moved[0], press.aim) = (moved, Some(Action::Redo));
        let body = read([claim(name.clone(), WAS, false)]);
        let held = || side.claims_held(&press, &now, &body);
        let shown = || side.lines_shown(&press, &now, &body);
        [
            catch_unwind(AssertUnwindSafe(held)).is_ok(),
            catch_unwind(AssertUnwindSafe(shown)).is_ok(),
        ]
    };
    let [g_b, g_h] = ["B", CLAIM].map(|l| format!("{CLAIM} id:g\n{l}"));
    let [b_g, r_g] = ["B", "C\n +r"].map(|l| format!("{l}\n{CLAIM}"));
    let (g, g_blank) = (format!("{CLAIM} id:g"), format!("{CLAIM}\n"));
    let (same, up) = (&SAME[..2], &[None, Some(0), Some(1)][..]);
    let rows: [Took<'_>; 10] = [
        (id("g"), [&g_b, "B"], up, [1, 0], [true; 2]),
        (todo(1), [&g_b, "B"], up, [1, 0], [true; 2]),
        // the line of its number now has a claim of its own
        (todo(1), [&g_h, CLAIM], up, [1, 0], [true; 2]),
        (todo(1), [&g_b, "\nB"], same, [1, 1], [true; 2]),
        // a row showed the line before the key
        (todo(1), [&g_b, "B"], up, [0, 0], [true, false]),
        // the blank line it left has the number another line had
        (todo(3), [&r_g, " +r\n"], up, [1, 0], [true; 2]),
        (todo(2), [&r_g, " +r\n"], up, [0, 0], [false, true]),
        // a task that stayed has no `id:` to be named by
        (id("g"), [&g, "G"], same, [0, 0], [false, true]),
        // the line of a row is blank where it went, not where it was
        (
            row(1),
            [&b_g, "\nB"],
            &[Some(1), Some(0)],
            [1, 1],
            [true; 2],
        ),
        (row(1), [&b_g, &g_blank], up, [1, 0], [false, true]),
    ];
    for row in &rows {
        assert_eq!(held(row), row.4, "{row:?}");
    }
    // a line a step moved a task to is that task, not the one it had, and the
    // line it left names it no more
    let before = [CLAIM.into(), b"x 2026-09-01 A".to_vec()];
    let after = [Vec::new(), b"x 2026-09-29 G".to_vec()];
    let pairs = [Pair::of(CLAIM, &after[1])];
    let none = HashMap::new();
    let mut press = press(&none, &[]);
    (press.files, press.pairs) = ([&before, &after], &pairs);
    press.moved = [&[None]; 2];
    press.aim = Some(Action::Redo);
    for archived in [true, false] {
        let said = claim(line(1, archived), WAS, false);
        assert_eq!(reads(side, &press, (said, false)), archived);
    }
}

//! The checks of an archived task: an echo names it by the line before the
//! key, a note of its claim by the done line it went to, and an archive named
//! by its id by the done line the key wrote.

use super::*;

/// An archived echo says a done line the files did not have before, and
/// names its task by the line before the key, whose words a line of only a
/// claim tag does not keep once done.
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
}

/// A done line the press's step paired with todo lines is judged on each
/// of their bytes, true when any holds: no file tells apart the lines
/// a completing made the same. A todo line of those bytes is no move.
pub(super) fn sent_notes(side: &Side) {
    let pair = |todo: &str, done: &str| Pair {
        todo: todo.into(),
        done: done.into(),
    };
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
        let held = || archived_as(&now, &press, &[]);
        let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
        assert_eq!(held, holds, "{after:?} {shown}");
    }
}

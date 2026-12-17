//! The checks of an archived task: an echo names it by the line before the
//! key, a note of its claim by the done line it went to.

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

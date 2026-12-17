//! The checks of the `hints` property: what a key counts of the lines it
//! moved.

use super::*;

/// A key counts the tasks it moved by their text where it moved them: two it
/// swapped kept their text, moved, not changed; one it took out changed,
/// unless done.txt took it (`summarize`).
pub(super) fn moved_tasks_count_by_their_text() {
    let (swap, out): (&[_], &[_]) = (&[Some(1), Some(0)], &[None, Some(0)]);
    let changed = |n, c| tasks(n, Tasks::Changed(c));
    let both = vec![changed(1, true), changed(1, false)];
    let (kept, none) = (vec![changed(2, false)], &[Some(0)][..]);
    let shown = HashMap::new();
    let rows = [
        (
            vec![tasks(2, Tasks::Moved)],
            "A\nB",
            ["B\nA", ""],
            swap,
            true,
        ),
        (vec![changed(2, true)], "A\nB", ["B\nA", ""], swap, false),
        (both.clone(), "A\nB", ["B", ""], out, true),
        // a spot with no line is changed; a line gone to done.txt is kept
        (both, "A", ["A", ""], none, true),
        (kept, "A\nB", ["B", "A"], out, true),
    ];
    for (said, before, [todo, done], moved, holds) in rows {
        let before = [before.as_bytes().to_vec(), Vec::new()];
        let after = [todo, done].map(|f| f.as_bytes().to_vec());
        let mut press = press(&shown, &[(0, 0), (0, 1)]);
        (press.said, press.files) = (read(said), [&before, &after]);
        press.moved[0] = moved;
        let held = || counts_held(&press, &Board::default(), &Clip::default());
        assert_eq!(catch_unwind(AssertUnwindSafe(held)).is_ok(), holds);
    }
}

/// A paste moves the lines of what the list copied whose task no file
/// holds, of twins the first: `a`'s id is on a done line, and `b`, with no
/// id, moves as many times as the todo file it was copied from had it
/// beyond the todo file now: a twin left takes one, a cut of both moves
/// both, and a `b` copied from the done file never moves (`clip::had`).
pub(super) fn a_paste_counts_the_lines_it_moved() {
    let copied = Board::default();
    let yank = b"a id:1\nb\nb".to_vec();
    copied.write(&yank).unwrap_or_else(|e| panic!("{e}"));
    copied.take(&[Cmd::Copy(yank.clone())]);
    let done = b"x a id:1\nb".to_vec();
    let listed = [yank.clone(), done.clone()];
    let (all, archived) = ([(0, 0), (0, 1), (0, 2)], [(0, 0), (0, 1), (1, 1)]);
    for (over, todo, moves) in [(all, "b", 1), (all, "", 2), (archived, "", 1)]
    {
        let before = [todo.as_bytes().to_vec(), done.clone()];
        let after =
            [format!("{todo}\na id:2\nb\nb").into_bytes(), done.clone()];
        let mut clip = Clip::default();
        clip.had = clip::had(&yank, &over, &listed);
        for moved in [moves - 1, moves, moves + 1] {
            let rows = HashMap::new();
            let mut press = press(&rows, &[]);
            press.said = read(vec![C::Count(Count::Pasted(3, moved, 0))]);
            press.files = [&before, &after];
            let held = || counts_held(&press, &copied, &clip);
            let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
            assert_eq!(
                held,
                moved == moves,
                "{moved} moved of {:?}",
                clip.had
            );
        }
    }
}

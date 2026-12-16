//! The checks of the `hints` property: what a refused key says of the
//! task it names, and that it writes nothing.

use super::*;

/// A key refused writes nothing, whatever it says of the task it names:
/// an undo's `id:b is now on` too.
pub(super) fn writes_nothing() {
    let rows: Rows = (1..=5).map(|n| (n, (0, n - 1))).collect();
    let lines: &[u8] = b"dep:b\nA x\n(A) a (B)\n+p dep:b\nE id:b";
    let files: Files = [lines.to_vec(), Vec::new()];
    let wrote: Files = [[lines, b"\nB"].concat(), Vec::new()];
    let now_on = C::Tail(Hint::NowOn("b".into(), vec![row(5)]));
    // a stamp is changed by text only, and a word becomes one only right
    // after the stamps of its line; a task is emptied of tags only
    for (said, aim, held) in [
        (fixed(1, Fixed::WouldBeEmpty), Action::ToggleComplete, true),
        (fixed(4, Fixed::WouldBeEmpty), Action::ToggleComplete, false),
        (fixed(2, Fixed::StampByText), Action::Commit, true),
        (fixed(2, Fixed::StampByText), Action::MoveTaskUp, false),
        (fixed(3, Fixed::StampByText), Action::Commit, false),
        (fixed(2, Fixed::AlreadyThere), Action::MoveTaskUp, true),
        (now_on, Action::Undo, true),
    ] {
        let refused = |after| {
            let mut press = press(&rows, &[]);
            (press.files, press.aim) = ([&files, after], Some(aim));
            press.said = read([said.clone()]);
            let held = || echoes_held(&press, &rows, &Board::default());
            catch_unwind(AssertUnwindSafe(held)).is_ok()
        };
        assert!(refused(&files) == held && !refused(&wrote), "{said:?}");
    }
}

/// A refusal on one done task names it as the list showed it (`shown`),
/// and is said of the done line of todo.txt the rule read, not of an open
/// one or one in done.txt; it writes nothing.
pub(super) fn closed_lines(shown: Option<Shown>) {
    let rows = HashMap::new();
    let listed: Files = [b"x D\nE".to_vec(), b"x D".to_vec()];
    let closed = |name: Option<Shown>, at, after| {
        let (mut press, over) = (press(&rows, &[]), [at]);
        (press.closed, press.listed, press.over) = (name, &listed, &over);
        press.files = [&NONE, after];
        press.said = read([C::Screen(Screen::Closed(Shown::Row(1)))]);
        let held = || echoes_held(&press, &rows, &Board::default());
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    let table = [
        (shown.clone(), (0, 0), &NONE),
        (shown.clone(), (0, 1), &NONE),
        (shown.clone(), (1, 0), &NONE),
        (shown, (0, 0), &listed),
        (Some(Shown::Row(2)), (0, 0), &NONE),
        (None, (0, 0), &NONE),
    ];
    let held = table.map(|(name, at, after)| closed(name, at, after));
    assert_eq!(held, [true, false, false, false, false, false]);
}

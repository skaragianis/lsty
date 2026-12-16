//! The checks of the `hints` property: what a refused key says of the
//! task it names, and that it writes nothing.

use super::*;

/// A key refused writes nothing, whatever it says of the task it names.
pub(super) fn writes_nothing() {
    let rows = HashMap::from([(1, (0, 0)), (2, (0, 1))]);
    let files: Files = [b"dep:b\nA x".to_vec(), Vec::new()];
    let wrote: Files = [b"dep:b\nA x\nB".to_vec(), Vec::new()];
    let fixed = [Fixed::WouldBeEmpty, Fixed::StampByText, Fixed::AlreadyThere];
    for (row, fixed) in [1, 2, 2].into_iter().zip(fixed) {
        let refused = |after| {
            let mut press = press(&rows, &[]);
            (press.files, press.aim) =
                ([&files, after], Some(Action::MoveTaskUp));
            press.said = read([of(row, O::Fixed(fixed))]);
            let held = || echoes_held(&press, &rows, &Board::default());
            catch_unwind(AssertUnwindSafe(held)).is_ok()
        };
        assert!(refused(&files) && !refused(&wrote), "{fixed:?}");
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

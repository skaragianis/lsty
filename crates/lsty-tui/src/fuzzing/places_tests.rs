//! The checks of the `hints` property: which list each name of a message is
//! of.

use super::*;
use crate::fuzzing::{named_lines, named_places};

/// A clause names its own row, and says whether it changed it, found it
/// already so, or left it (`changed since`), besides the rows it moves to.
pub(super) fn places_say_what_their_clause_does() {
    let rows = [
        (
            of(1, O::Pass(Pass::AlreadyDone, None)),
            [(1, Said::Already, At::After)].to_vec(),
        ),
        (
            fixed(2, Fixed::ChangedSince),
            [(2, Said::Left, At::After)].to_vec(),
        ),
        (
            of(2, O::HasNo(b"owner:agent2".to_vec())),
            [(2, Said::Already, At::After)].to_vec(),
        ),
        (of(2, O::NotDates(vec![b"due:soon".to_vec()])), Vec::new()),
        (of(2, O::NotValid(vec![b"rec:x".to_vec()])), Vec::new()),
        (
            fixed(2, Fixed::IsArchived),
            [(2, Said::Already, At::After)].to_vec(),
        ),
        (
            of(2, O::Line(b"A already B".to_vec())),
            [(2, Said::Changed, At::After)].to_vec(),
        ),
        (
            C::Moved {
                first: row(3),
                second: Some(row(1)),
                back: false,
            },
            [
                (1, Said::Changed, At::Placed),
                (3, Said::Changed, At::Before),
            ]
            .to_vec(),
        ),
    ];
    for (said, want) in rows {
        let body = read([said]);
        let places = named_places(&body, false).into_iter();
        let places = places.map(|(n, c, at)| (n, c.kind.said(), at));
        assert!(places.eq(want), "{body:?}");
    }
    places_hold_of_their_rows();
}

/// Each name of a clause that is a line of a file (`line N`, `done:N`) is read
/// on the list its clause names it by: the left name of a move on the list
/// before the key, in an undo too; a hint's twins and the task it renews, on
/// the list after; a clause checked alone, as any other.
pub(super) fn lines_are_named_on_the_list_their_clause_reads() {
    let (todo, done) = (|n| line(n, false), |n| line(n, true));
    let moved = |first, second, back| C::Moved {
        first,
        second,
        back,
    };
    let rows = [
        (
            vec![C::Of(todo(1), O::Line(b"a".to_vec()))],
            false,
            vec![((0, 0), At::After)],
        ),
        (
            vec![C::Of(done(2), O::Line(b"a".to_vec()))],
            false,
            vec![((1, 1), At::After)],
        ),
        (vec![of(1, O::Line(b"a".to_vec()))], false, Vec::new()),
        (
            vec![moved(todo(3), Some(row(4)), false)],
            false,
            vec![((0, 2), At::Before)],
        ),
        (
            vec![moved(row(2), Some(todo(3)), true)],
            true,
            vec![((0, 2), At::Before)],
        ),
        (
            vec![C::Twins("b".into(), 2, vec![todo(2)])],
            false,
            vec![((0, 1), At::After)],
        ),
        (
            vec![C::Screen(Screen::RenewId(Shown::Line(
                lsty_core::errs::Nr::new(4).unwrap(),
            )))],
            false,
            vec![((0, 3), At::After)],
        ),
        (
            vec![claim(todo(1), Phrase::Was, false)],
            false,
            vec![((0, 0), At::After)],
        ),
    ];
    for (said, undo, want) in rows {
        let body = read(said);
        assert_eq!(named_lines(&body, undo), want, "{body:?}");
    }
}

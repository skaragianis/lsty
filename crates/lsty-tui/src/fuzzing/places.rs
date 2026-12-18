//! The names of a message that are the place of a row or a line, and the
//! list each is of.

use super::{At, Clause, Kind, Message, Name, Of, Spot, Via};

/// The tasks the clauses of `body` name by their place: the first number of
/// a clause (`N`, `task N`; not a line, `line N`, or a count, `N task` or
/// `N tasks`), the tasks after `unblocked `, `relinked `, ` moved to ` and
/// ` reopened as ` and ` moved back from `. Each with what its clause says
/// of the task, and the list its row is of: as a press that writes names
/// them, but an `undo` turns the rows of a delete, a move and a reopening
/// round, the list before for the list after.
pub(super) fn named_places(
    body: &Message,
    undo: bool,
) -> Vec<(usize, &Clause, At)> {
    body.clauses.iter().flat_map(|c| places(c, undo)).collect()
}

/// The places `named_places` finds in a clause.
fn places(c: &Clause, undo: bool) -> Vec<(usize, &Clause, At)> {
    if checked_alone(&c.kind) {
        return Vec::new();
    }
    let names = names_at(c, undo);
    let rows = names
        .into_iter()
        .filter_map(|(n, at)| Some((n.row()?, c, at)));
    rows.collect()
}

/// The lines `named_lines` finds in a clause.
fn lines_of(c: &Clause, undo: bool) -> Vec<(Spot, At)> {
    let mut names = names_at(c, undo);
    // the names of a hint's tail, read on the list after the key
    let tail = if let Kind::Twins(t) = &c.kind {
        t.names()
    } else if let Kind::Renew(n) = &c.kind {
        vec![n]
    } else {
        Vec::new()
    };
    names.extend(tail.into_iter().map(|n| (n, At::After)));
    // the second name of a move back is a line of the list before the key
    let back = matches!(&c.kind, Kind::Moved(m) if m.via == Via::Back);
    let place = |(n, at): (&Name, At)| {
        Some((
            n.line()?,
            if back && at == At::Placed {
                At::Before
            } else {
                at
            },
        ))
    };
    names.into_iter().filter_map(place).collect()
}

/// Every name a clause says besides its hint's tail, each with the list its
/// row, or the line of a task no row shows, is of: the first name, then
/// the names of a move, dependents or relinked. A clause checked alone is
/// read too: it names no row, but may name a line.
fn names_at(c: &Clause, undo: bool) -> Vec<(&Name, At)> {
    let turned = c.kind.turned();
    let side = |at: At| at.seen(undo, turned);
    let own = own(&c.kind, undo);
    let (rest, list) = listed(&c.kind, side).unwrap_or((Vec::new(), own));
    let rest = rest.into_iter().map(|n| (n, list));
    rest.chain(c.name.as_ref().map(|n| (n, own))).collect()
}

/// The lines the clauses of `body` name by a line of a file (`line N`,
/// `done:N`), as `named_places` finds the rows they name, each with the list
/// that clause reads its names on: no row of it may show the line.
pub(super) fn named_lines(body: &Message, undo: bool) -> Vec<(Spot, At)> {
    body.clauses
        .iter()
        .flat_map(|c| lines_of(c, undo))
        .collect()
}

/// Whether a clause of `kind` is checked by its own arm alone, and by no
/// reading of the places it names: `claims_held` checks a note of a claim,
/// `loop_in` one of a loop.
pub(super) fn checked_alone(kind: &Kind) -> bool {
    matches!(kind, Kind::Claim { .. } | Kind::Loop(_))
}

/// The list the first task of a clause of `kind` is a row of, in an undo or
/// not.
pub(super) fn own(kind: &Kind, undo: bool) -> At {
    let turned = kind.turned();
    // The task an undo takes out was a row of the list before it.
    if undo && matches!(kind, Kind::Added { .. }) {
        return At::Before;
    }
    (if turned { At::Before } else { At::After }).seen(undo, turned)
}

/// Names of a clause with the list they are of.
type Named<'a> = (Vec<&'a Name>, At);

/// The names a clause says besides its first, and the list they are of.
fn listed(kind: &Kind, side: impl Fn(At) -> At) -> Option<Named<'_>> {
    if let Kind::Names(Of::Dependents | Of::Relinked, names) = kind {
        dependents(names);
        return Some((names.iter().collect(), At::After));
    }
    let Kind::Moved(m) = kind else {
        return None;
    };
    let reopened = m.via == Via::Reopened;
    let list = if reopened {
        side(At::After)
    } else {
        At::Placed
    };
    Some((m.named().into_iter().collect(), list))
}

/// Fails when a list of dependents names a task twice.
fn dependents(names: &[Name]) {
    let rows: Vec<_> = names.iter().filter_map(Name::row).collect();
    let mut once = rows.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), rows.len(), "{names:?} names a task twice");
}

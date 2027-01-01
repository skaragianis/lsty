//! What a clause says of the dependents a paste did not give back.

use lsty_core::errs::{Losses, Role};

use super::{Clause, Kind, Name};

/// Reads `all` into `out`: of each id how many of its dependents are gone,
/// how many changed since, each row that did, and that its `dep:` is not
/// restored.
pub(super) fn unrestored(all: &[Losses], role: Role, out: &mut Vec<Clause>) {
    for Losses {
        id,
        gone,
        lost,
        changed,
    } in all
    {
        let mut say = |kind| out.push(Clause::new(None, kind, role));
        if *gone > 0 {
            say(Kind::Gone(id.clone(), *gone));
        }
        if *lost > 0 {
            say(Kind::ChangedSince(id.clone(), *lost));
        }
        out.extend(changed.iter().map(|name| Clause {
            of: Some(id.clone()),
            ..Clause::new(Some(Name::of(name)), Kind::Left, role)
        }));
        if *lost > 0 || !changed.is_empty() {
            let unrestored = Kind::Unrestored(id.clone());
            out.push(Clause::new(None, unrestored, role));
        }
    }
}

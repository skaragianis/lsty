//! What a clause says of the dependents a paste did not give back.

use lsty_core::errs::{Losses, Role};

use super::{Clause, Kind, Name};

/// Reads `all` into `out`: of each id how many of its dependents are gone,
/// how many changed since, each row that did, each other left off for a loop,
/// with the one that is named, and that its `dep:` is not restored.
pub(super) fn unrestored(all: &[Losses], role: Role, out: &mut Vec<Clause>) {
    let say = |kind| Clause::new(None, kind, role);
    for Losses {
        id,
        gone,
        lost,
        changed,
        path,
        looped,
    } in all
    {
        if *gone > 0 {
            out.push(say(Kind::Gone(id.clone(), *gone)));
        }
        let n = out.len();
        if *lost > 0 {
            out.push(say(Kind::ChangedSince(id.clone(), *lost)));
        }
        out.extend(changed.iter().map(|name| Clause {
            of: Some(id.clone()),
            ..Clause::new(Some(Name::of(name)), Kind::Left, role)
        }));
        let named = Some(&path[..]).filter(|path| !path.is_empty());
        out.extend(named.into_iter().chain(looped.chunks(1)).map(|path| {
            let path = path.iter().map(Name::of).collect();
            say(Kind::LeftOff(path, id.clone()))
        }));
        if out.len() > n {
            out.push(say(Kind::Unrestored(id.clone())));
        }
    }
}

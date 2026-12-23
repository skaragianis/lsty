//! Giving the dependents of a moved task their `dep:` back.

use std::collections::{HashMap, HashSet};

use super::{
    cascade::follow,
    landing::Stand,
    staged::{Path, Row, StagedFile},
    tx::Tx,
};
use crate::{
    errs::{Clause, Fixed, FoundId, Msg, Name, Nr, Of, lossy},
    todotxt::Line,
};

/// A dependent that a delete unlinked: where its line is now, and its
/// text before the delete and after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relink {
    /// The number of its line in the todo file; `None` when the line is
    /// known to be gone.
    pub nr: Option<Nr>,
    /// An outside edit moved the line or made it a twin: it is not to be
    /// written on, whatever it reads.
    pub lost: bool,
    /// The line before the delete took `dep:` from it.
    pub before: Vec<u8>,
    /// The line as the delete left it.
    pub after: Vec<u8>,
}

/// An own line that went in as a move, or as a copy.
pub(super) struct Moved<'a> {
    /// Its id, or empty.
    pub(super) id: Vec<u8>,
    /// The new id of a copy, which its dependents wait for instead.
    pub(super) copy: Option<FoundId>,
    pub(super) relink: &'a [Relink],
}

/// What the restores of one paste share: for each id that went in only as
/// a copy, the copy's id; and, once built, where each row of the todo file
/// is written (a restore moves none).
struct Shared {
    copies: HashMap<Vec<u8>, FoundId>,
    named: bool,
    positions: Option<Vec<Option<usize>>>,
}

impl Shared {
    /// Where row `index` of `todo` is written: the first by a scan, the
    /// next from the positions of every row, built once.
    fn position(&mut self, todo: &StagedFile, index: usize) -> Option<usize> {
        if !std::mem::replace(&mut self.named, true) {
            return todo.position(index);
        }
        let positions = self.positions.get_or_insert_with(|| todo.positions());
        positions.get(index).copied().flatten()
    }
}

/// Restores the dependents of the pasted lines and says so.
pub(super) fn relink(tx: &mut Tx, moved: &[Moved<'_>]) {
    let mut shared = Shared {
        copies: copies_of(moved),
        named: false,
        positions: None,
    };
    let mut nrs = Vec::new();
    let mut back = HashSet::new();
    let mut warns = Vec::new();
    for line in moved {
        for dependent in line.relink {
            match tx.restore(&mut shared, line, dependent) {
                Ok(Some(nr)) if back.insert(nr.row()) => nrs.push(nr),
                Ok(_) => {}
                Err(warning) => warns.push(warning),
            }
        }
    }
    if !nrs.is_empty() {
        tx.say(Clause::Relinked(nrs));
    }
    for warning in warns {
        tx.say(warning);
    }
}

/// For each id of `moved` that went in only as a copy, the copy's id.
fn copies_of(moved: &[Moved<'_>]) -> HashMap<Vec<u8>, FoundId> {
    let mut copies: HashMap<_, _> = (moved.iter())
        .filter_map(|m| Some((m.id.clone(), m.copy.clone()?)))
        .collect();
    for line in moved.iter().filter(|m| m.copy.is_none()) {
        copies.remove(&line.id);
    }
    copies
}

impl Tx {
    /// Puts the dependent of `relink` back as it was, each `dep:` it lost on
    /// an id copied made one on the copy: its number, or the warning why
    /// not. A copy's dependent that waits for the line's id again is left
    /// as it is, unsaid; a loop a link closes is written, and the paste
    /// says it with every loop it makes. A dependent several lines
    /// unlinked is written once: each of its links holds it as the cut
    /// found it, and gone, changed since and lost are of the dependent,
    /// so its links agree; the first writes it with all of them back and
    /// the rest find it written.
    fn restore(
        &mut self,
        shared: &mut Shared,
        line: &Moved<'_>,
        relink: &Relink,
    ) -> Result<Option<Name>, Msg> {
        let text = lossy(&line.id);
        let gone = || Msg::from(Clause::DependentGone(text.clone()));
        let index = self.dependent_of(relink, &text)?.ok_or_else(gone)?;
        let at = self.todo.line_ref(index);
        let position = shared.position(&self.todo, index);
        let name = Self::named_at(at, position).map_err(|_| gone())?;
        let row = &self.todo.rows()[index];
        // whether it waits for `id` already: that link no cut took
        let waits = |id: &[u8]| {
            Line::parse_shared(&row.orig).deps().any(|dep| dep == id)
        };
        if line.copy.is_some() && waits(&line.id) {
            return Ok(None);
        }
        let copy = |id: &[u8]| shared.copies.get(id).filter(|_| !waits(id));
        let back = follow(copy, &Line::parse(&relink.before));
        if back.as_ref().is_some_and(|b| *row.raw == *b.raw()) {
            return Ok(Some(name));
        }
        let unchanged = *row.orig == *relink.after;
        let Some(back) = back.filter(|_| unchanged) else {
            let said = name.of(Of::Fixed(Fixed::ChangedSince));
            return Err(said.with(Clause::Unrestored(text)));
        };
        if let Some(row) = self.todo.rows_mut().get_mut(index) {
            row.raw = back.shared();
            row.path = row.path.max(Path::Action);
        }
        self.side.push(at);
        Ok(Some(name))
    }

    /// The row the dependent of `relink` stands on, none when it is gone
    /// (taken out, here or behind the action), or the warning that the
    /// list lost it: moved, twinned or edited behind the action.
    fn dependent_of(
        &self,
        relink: &Relink,
        text: &str,
    ) -> Result<Option<usize>, Msg> {
        let lost = || {
            let said = Msg::from(Clause::DependentChanged(text.to_owned()));
            said.with(Clause::Unrestored(text.to_owned()))
        };
        if relink.lost {
            return Err(lost());
        }
        let index = match &self.landing {
            Some(landing) => match landing.stand(relink.nr.map(Nr::index)) {
                Stand::At(index) => index,
                Stand::Gone => return Ok(None),
                Stand::Lost => return Err(lost()),
            },
            None => match relink.nr {
                Some(nr) => nr.index(),
                None => return Ok(None),
            },
        };
        let blank = |row: &Row| Line::is_blank_text(&row.orig);
        if self.todo.rows().get(index).is_none_or(blank) {
            return Ok(None);
        }
        Ok(Some(index))
    }
}

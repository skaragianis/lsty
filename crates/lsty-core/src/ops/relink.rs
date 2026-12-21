//! Giving the dependents of a moved task their `dep:` back.

use std::{
    collections::{HashMap, HashSet},
    iter,
    sync::Arc,
};

use super::{
    cascade::follow,
    landing::Stand,
    staged::{Path, Row},
    tx::Tx,
};
use crate::{
    errs::{Clause, FoundId, Msg, Name, Nr, lossy},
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
    pub before: Box<[u8]>,
    /// The line as the delete left it.
    pub after: Box<[u8]>,
    /// The same, of the delete before it that unlinked the dependent from
    /// the id, when no paste took that.
    pub older: Option<Box<Self>>,
}

/// An own line that went in as a move, or as a copy.
pub(super) struct Moved<'a> {
    /// Its id, or empty.
    pub(super) id: Vec<u8>,
    /// The new id of a copy, which its dependents wait for instead.
    pub(super) copy: Option<FoundId>,
    /// The dependents of the id, each once, on one line of the id alone.
    pub(super) relink: &'a [Relink],
}

/// Why a dependent was not given its `dep:` back.
enum Loss {
    /// It is on no line.
    Gone,
    /// The list lost it: it names no row.
    Lost,
    /// Its row, which changed since.
    Changed(Box<Name>),
}

/// The dependents of one pasted line not given back.
#[derive(Default)]
struct Losses {
    gone: usize,
    lost: usize,
    changed: Vec<Name>,
}

impl Losses {
    fn add(&mut self, loss: Loss) {
        match loss {
            Loss::Gone => self.gone += 1,
            Loss::Lost => self.lost += 1,
            Loss::Changed(name) => self.changed.push(*name),
        }
    }

    /// Adds to `said` how many dependents of `id` are gone, then which
    /// changed since, and that its `dep:` is not restored.
    fn say(mut self, id: &[u8], said: &mut Vec<Msg>) {
        if self.gone > 0 {
            said.push(Clause::DependentGone(lossy(id), self.gone).into());
        }
        let mut since = Msg::default();
        if self.lost > 0 {
            since = since.with(Clause::DependentChanged(lossy(id), self.lost));
        }
        if !self.changed.is_empty() {
            self.changed.sort_by_key(|n| n.place);
            since = since.with(Clause::ChangedSince(self.changed));
        }
        if !since.clauses().is_empty() {
            said.push(since.with(Clause::Unrestored(lossy(id))));
        }
    }
}

/// Restores the dependents of the pasted lines and says so.
pub(super) fn relink(tx: &mut Tx, moved: &[Moved<'_>]) {
    let copies = copies_of(moved);
    let mut nrs = Vec::new();
    let mut back = HashSet::new();
    let mut unrestored = Vec::new();
    for line in moved {
        let mut losses = Losses::default();
        for dependent in line.relink {
            match tx.restore(&copies, line, dependent) {
                Ok(Some(nr)) if back.insert(nr.row()) => nrs.push(nr),
                Ok(_) => {}
                Err(loss) => losses.add(loss),
            }
        }
        losses.say(&line.id, &mut unrestored);
    }
    if !nrs.is_empty() {
        nrs.sort_by_key(|n| n.place);
        tx.say(Clause::Relinked(nrs));
    }
    for said in unrestored {
        tx.say(said);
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
    /// Puts the dependent of `relink` back as a cut that left it as it is
    /// found it, each `dep:` it lost on an id copied made one on the copy:
    /// its name, or why not. A dependent that waits for the line's id again
    /// is left as it is, unsaid; a loop a link closes is written, and the
    /// paste says it with every loop it makes. One another line of the paste
    /// put back gets only the `dep:` it lacks.
    fn restore(
        &mut self,
        copies: &HashMap<Vec<u8>, FoundId>,
        line: &Moved<'_>,
        relink: &Relink,
    ) -> Result<Option<Name>, Loss> {
        let index = self.dependent_of(relink)?;
        let at = self.todo.line_ref(index);
        let position = self.todo.position(index);
        let name =
            Self::named_at(at, position, None).map_err(|_| Loss::Gone)?;
        let row = &self.todo.rows()[index];
        let waits = |text: &Arc<[u8]>, id: &[u8]| {
            Line::parse_shared(text).tags().deps.contains(&id)
        };
        if waits(&row.orig, &line.id) {
            return Ok(None);
        }
        let written = !row.as_read();
        let id = copies.get(&line.id).map_or(&line.id[..], FoundId::bytes);
        if written && waits(&row.raw, id) {
            return Ok(Some(name));
        }
        let cut = iter::successors(Some(relink), |r| r.older.as_deref())
            .find(|r| *row.orig == *r.after);
        let back = cut.and_then(|cut| {
            if written {
                let dep = [b"dep:", id].concat();
                Line::parse_shared(&row.raw).append_token(&dep).ok()
            } else {
                // a `dep:` it still has, no cut took
                let copy =
                    |d: &[u8]| copies.get(d).filter(|_| !waits(&row.orig, d));
                follow(copy, &Line::parse(&cut.before))
            }
        });
        let Some(back) = back else {
            return Err(Loss::Changed(Box::new(name)));
        };
        if let Some(row) = self.todo.row_mut(index) {
            row.raw = back.shared();
            row.path = row.path.max(Path::Action);
        }
        self.side.push(at);
        Ok(Some(name))
    }

    /// The row the dependent of `relink` stands on, or whether it is gone
    /// (taken out, here or behind the action) or the list lost it: moved,
    /// twinned or edited behind the action.
    fn dependent_of(&self, relink: &Relink) -> Result<usize, Loss> {
        if relink.lost {
            return Err(Loss::Lost);
        }
        let index = match self.landing.stand(relink.nr.map(Nr::index)) {
            Stand::At(index) => index,
            Stand::Gone => return Err(Loss::Gone),
            Stand::Lost => return Err(Loss::Lost),
        };
        let blank = |row: &Row| Line::is_blank_text(&row.orig);
        if self.todo.rows().get(index).is_none_or(blank) {
            return Err(Loss::Gone);
        }
        Ok(index)
    }
}

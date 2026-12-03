//! The cascade: an id that no line carries any more is removed from the
//! `dep:` tokens of the todo file, in the same write.

use std::collections::{BTreeSet, HashMap};

use super::{
    staged::{LineRef, Path},
    tokens::cut_where,
    tx::Tx,
};
use crate::{
    errs::{Msg, Name, Nr, Source},
    query::contains,
    todotxt::{Line, TokenView},
};

/// What every line with a `dep:` tag contains.
const DEP: &[u8] = b"dep:";

impl Tx {
    /// Says a message about an id the operation may remove. When the
    /// cascade unblocks dependents, the message tells which.
    pub(super) fn say_lost(&mut self, id: &[u8], message: impl Into<Msg>) {
        self.lost.push((self.messages.len(), id.to_vec()));
        self.did(message);
    }

    /// The ids a line carried when read and no line will carry.
    fn lost_ids(&self) -> BTreeSet<Vec<u8>> {
        let mut lost = self.gone_ids();
        if lost.is_empty() {
            return lost;
        }
        for (_, id) in self.live_ids() {
            lost.remove(&id);
        }
        lost
    }

    /// The ids of the lines that were removed or changed.
    fn gone_ids(&self) -> BTreeSet<Vec<u8>> {
        [Source::Todo, Source::Done]
            .into_iter()
            .flat_map(|source| self.file(source).rows().iter())
            .filter(|row| row.removed || row.raw != row.orig)
            .filter_map(|row| self.id_bytes(row.was()?))
            .collect()
    }

    /// Removes the `dep:` of every lost id from the todo file, and adds
    /// the numbers of the tasks it freed to the messages about the ids.
    pub(super) fn cascade(&mut self) {
        let lost = self.lost_ids();
        if lost.is_empty() {
            return;
        }
        let mut freed: HashMap<Vec<u8>, Vec<Name>> = HashMap::new();
        for index in self.todo.order().to_vec() {
            let Some(cut) = self.unlink(index, &lost) else {
                continue;
            };
            let at = LineRef {
                source: Source::Todo,
                index,
            };
            let nr = self.row_nr(at).map_or(0, Nr::get);
            let name = self.row_name(at).typed(nr.to_string());
            for id in cut {
                freed.entry(id).or_default().push(name.clone());
            }
        }
        for (at, id) in std::mem::take(&mut self.lost) {
            let Some(names) = freed.remove(&id) else {
                continue;
            };
            if let Some(message) = self.messages.get_mut(at) {
                let said = std::mem::take(message);
                *message = said.then("; unblocked ").and_list(names.clone());
                self.notes.push(Msg::from("unblocked ").and_list(names));
            }
        }
    }

    /// Takes the `dep:` tokens of `lost` ids out of row `index`. Gives
    /// the ids it cut; nothing when the row had none, or when removing
    /// them would change a stamp.
    fn unlink(
        &mut self,
        index: usize,
        lost: &BTreeSet<Vec<u8>>,
    ) -> Option<BTreeSet<Vec<u8>>> {
        let row = self.todo.rows().get(index)?;
        if !contains(&row.raw, DEP, <[u8]>::eq) {
            return None;
        }
        let line = Line::parse_shared(&row.raw);
        let cut: BTreeSet<Vec<u8>> = line
            .tokens()
            .filter(|t| is_lost_dep(t, lost))
            .map(|t| t.value.to_vec())
            .collect();
        if cut.is_empty() {
            return None;
        }
        let (next, _) = cut_where(&line, |t| is_lost_dep(t, lost))?;
        let row = self.todo.rows_mut().get_mut(index)?;
        row.raw = next.shared();
        row.path = row.path.max(Path::Action);
        let line_ref = self.todo.line_ref(index);
        self.side.push(line_ref);
        Some(cut)
    }
}

/// Whether `tok` is a `dep:` of an id in `lost`.
fn is_lost_dep(tok: &TokenView<'_>, lost: &BTreeSet<Vec<u8>>) -> bool {
    tok.is_tag(b"dep") && lost.contains(tok.value)
}

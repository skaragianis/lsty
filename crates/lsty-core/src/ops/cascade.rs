//! The cascade: an id that no line carries any more is removed from the
//! `dep:` tokens of the todo file, in the same write; and a task the write
//! leaves started and blocked loses its claim, as a blocked task is never
//! underway.

use std::collections::{BTreeSet, HashMap};

use super::{
    claim::{held_by_other, holder_name},
    env::Env,
    staged::{LineRef, Path},
    tokens::{cut_where, is_claim_tag},
    tx::{Tx, gone},
};
use crate::{
    errs::{Msg, Name, Nr, Result, Source},
    list::{Snapshot, State, Task},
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

    /// Takes the claim off every task of the todo file that the write
    /// leaves started and blocked when it was not both before, and says
    /// `2 stopped: waits for 1`. A task that was both when read, by an
    /// outside edit, stays as it is.
    pub(super) fn stop_blocked(&mut self, env: &Env<'_>) -> Result<()> {
        let after = self.snapshot_after(env);
        let order = self.todo.order().to_vec();
        for task in after.in_source(Source::Todo) {
            if task.state() != State::Doing || !task.blocked() {
                continue;
            }
            let Some(&index) = order.get(task.nr().index()) else {
                continue;
            };
            let Some((line, stopped)) = self.stopped(index)? else {
                continue;
            };
            let at = self.todo.line_ref(index);
            let name = self.name_written(&after, task);
            self.restate(&name, &line, &stopped);
            let holder = held_by_other(&after, &env.actor, task)
                .then(|| holder_name(&after, task));
            let (said, theirs) = self.stop_clause(&after, task, holder);
            if let Some(row) = self.todo.rows_mut().get_mut(index) {
                row.raw = stopped.shared();
            }
            if !self.primary.contains(&at) {
                self.side.push(at);
            }
            self.say_stopped(said, theirs);
        }
        Ok(())
    }

    /// The line of row `index` and the line without its claim, when the
    /// row was not started and blocked when read.
    fn stopped(&self, index: usize) -> Result<Option<(Line, Line)>> {
        let row = self.todo.rows().get(index).ok_or_else(gone)?;
        // The row's own task as read, not the line a move came from.
        let was = row.task.and_then(|id| self.snap.task(id));
        if was.is_some_and(|t| t.state() == State::Doing && t.blocked()) {
            return Ok(None);
        }
        let line = Line::parse_shared(&row.raw);
        let (stopped, _) =
            cut_where(&line, is_claim_tag).ok_or_else(|| {
                row.was()
                    .map_or_else(gone, |id| self.stamp_word_refusal(id))
            })?;
        Ok(Some((line, stopped)))
    }

    /// A text edit says the line it wrote: says the line `stopped` leaves
    /// of `line`, for the task `name`, in its place.
    fn restate(&mut self, name: &Name, line: &Line, stopped: &Line) {
        let echo = name.clone().then(" ").then(line.raw());
        let fixed = name.clone().then(" ").then(stopped.raw());
        for m in self.messages.iter_mut().filter(|m| **m == echo) {
            *m = fixed.clone();
        }
    }

    /// The clause that says the stop of `task`, and the note of the claim
    /// of another that the edit left (`holder` is its name), which the
    /// clause takes the place of.
    fn stop_clause(
        &self,
        after: &Snapshot,
        task: &Task,
        holder: Option<&[u8]>,
    ) -> (Msg, Option<Msg>) {
        let name = self.name_written(after, task);
        let waits = task
            .blockers()
            .iter()
            .filter_map(|id| after.task(*id))
            .map(|b| self.name_written(after, b));
        let said = name.clone().then(" stopped: waits for ").and_list(waits);
        let Some(holder) = holder else {
            return (said, None);
        };
        let said = said.then(" (was claimed by ").then(holder).then(")");
        (said, Some(name.then(" is claimed by ").then(holder)))
    }

    /// Adds the clause of a stop as a note, in the place of `theirs`, the
    /// note of the same claim, when the write said one.
    fn say_stopped(&mut self, said: Msg, theirs: Option<Msg>) {
        let at = theirs
            .as_ref()
            .and_then(|t| self.messages.iter().position(|m| m == t));
        let (Some(at), Some(theirs)) = (at, theirs) else {
            return self.note(said);
        };
        self.messages[at] = said.clone();
        self.notes.retain(|n| *n != theirs);
        self.notes.push(said);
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

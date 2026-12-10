//! The cascade: an id that no line carries any more is removed from the
//! `dep:` tokens of the todo file, in the same write, or, for a renamed
//! id, followed with the line it found to that line's new id in both
//! files; and a task the write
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
    errs::{Msg, Name, NoteKind, Part, Phrase, Result, Source, lossy},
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

    /// Says `message` about the id `now` put in place of `was` on the
    /// line a `dep:` on `was` found when read. Each such `dep:` follows
    /// that line to `now`, and the message tells which.
    pub(super) fn say_renamed(&mut self, was: &[u8], now: &str, message: Msg) {
        self.lost.push((self.messages.len(), was.to_vec()));
        self.renamed.insert(was.to_vec(), now.into());
        self.say(message);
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
            .filter(|row| row.changed())
            .filter_map(|row| self.id_bytes(row.was()?))
            .collect()
    }

    /// Removes the `dep:` of every lost id from the todo file, or, in
    /// either file, makes it follow the line it found to its new id, and
    /// adds the names of the tasks it touched to the messages about the
    /// ids.
    pub(super) fn cascade(&mut self) {
        let mut lost = self.lost_ids();
        lost.extend(self.renamed.keys().cloned());
        if lost.is_empty() {
            return;
        }
        let mut freed: HashMap<Vec<u8>, Vec<Name>> = HashMap::new();
        for at in self.dep_lines() {
            let Some(cut) = self.unlink(at, &lost) else {
                continue;
            };
            let nr = self.row_nr(at).map(|nr| at.source.numbered(nr));
            let name = self.row_name(at).typed(nr.unwrap_or_default());
            for id in cut {
                freed.entry(id).or_default().push(name.clone());
            }
        }
        for (at, id) in std::mem::take(&mut self.lost) {
            let Some(names) = freed.remove(&id) else {
                continue;
            };
            let now = self.renamed.get(&id).map(|now| lossy(now));
            if let Some(message) = self.messages.get_mut(at) {
                let said = std::mem::take(message).then("; ");
                *message = touched(said, &names, now.as_deref());
                let note = touched(Msg::default(), &names, now.as_deref());
                self.notes.push(note);
            }
        }
    }

    /// The lines the cascade may change, in the order written. A done
    /// line only follows a renamed id, so only one that names it is read.
    fn dep_lines(&self) -> Vec<LineRef> {
        let renamed: Vec<Vec<u8>> =
            self.renamed.keys().map(|id| [DEP, id].concat()).collect();
        let names = |index: &&usize| {
            let row = self.done.rows().get(**index);
            row.is_some_and(|r| {
                renamed.iter().any(|n| contains(&r.raw, n, <[u8]>::eq))
            })
        };
        let todo = self.todo.order().iter().map(|&i| self.todo.line_ref(i));
        let done = self.done.order().iter().filter(names);
        todo.chain(done.map(|&i| self.done.line_ref(i))).collect()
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
            let said = self.stop_clause(&after, task, &name);
            if let Some(row) = self.todo.rows_mut().get_mut(index) {
                row.raw = stopped.shared();
            }
            if !self.primary.iter().any(|p| p.line == at) {
                self.side.push(at);
            }
            self.say_stopped(said, &name, holder);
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

    /// The clause that says the stop of `task`, named `name`.
    fn stop_clause(&self, after: &Snapshot, task: &Task, name: &Name) -> Msg {
        let waits =
            after.blockers_of(task).map(|b| self.name_written(after, b));
        name.clone().then(" stopped: waits for ").and_list(waits)
    }

    /// Adds the clause of a stop of the task `name` as a note, saying whose
    /// claim it was when `holder` has it, in the place of the note of that
    /// claim, when the write said one.
    fn say_stopped(&mut self, said: Msg, name: &Name, holder: Option<&[u8]>) {
        let Some(holder) = holder else {
            return self.note(said);
        };
        let said = said.then(" (was claimed by ").then(holder).then(")");
        let first = Part::Name(name.clone());
        let at = self.messages.iter().position(|m| {
            m.kind() == Some(NoteKind::Claim(Phrase::Is))
                && m.parts().first() == Some(&first)
        });
        let Some(at) = at else {
            return self.note(said);
        };
        let theirs = std::mem::replace(&mut self.messages[at], said.clone());
        self.notes.retain(|n| *n != theirs);
        self.notes.push(said);
    }

    /// Takes the `dep:` tokens of `lost` ids out of the todo line `at`,
    /// and points each one the operation renamed at the new id in either
    /// file. Gives the ids it touched; nothing when the row had none, or
    /// when removing them would change a stamp.
    fn unlink(
        &mut self,
        at: LineRef,
        lost: &BTreeSet<Vec<u8>>,
    ) -> Option<BTreeSet<Vec<u8>>> {
        let row = self.file(at.source).rows().get(at.index)?;
        if !contains(&row.raw, DEP, <[u8]>::eq) {
            return None;
        }
        let todo = at.source == Source::Todo;
        let line = Line::parse_shared(&row.raw);
        let mut out = line.clone();
        let mut cut = BTreeSet::new();
        for (i, tok) in line.tokens().enumerate() {
            if !is_lost_dep(&tok, lost) {
                continue;
            }
            if let Some(now) = self.renamed.get(tok.value) {
                out = out.replace_token(i, &[DEP, now].concat())?;
            } else if !todo {
                continue;
            }
            cut.insert(tok.value.to_vec());
        }
        if cut.is_empty() {
            return None;
        }
        let (next, _) = cut_where(&out, |t| todo && is_lost_dep(t, lost))?;
        let row = self.file_mut(at.source).rows_mut().get_mut(at.index)?;
        row.raw = next.shared();
        row.path = row.path.max(Path::Action);
        self.side.push(at);
        Some(cut)
    }
}

/// `said` and the `names` of the dependents the cascade touched: freed,
/// or waiting for the id `now` put in the place of the one they named.
fn touched(said: Msg, names: &[Name], now: Option<&str>) -> Msg {
    let Some(now) = now else {
        return said.then("unblocked ").and_list(names.iter().cloned());
    };
    // An archived task waits for nothing: its line only names the id.
    let says = [
        (Source::Todo, "waits for", "wait for"),
        (Source::Done, "links to", "link to"),
    ];
    let (mut said, mut sep) = (said, "");
    for (source, one, more) in says {
        let names: Vec<Name> = names
            .iter()
            .filter(|n| n.source == source)
            .cloned()
            .collect();
        let verb = match names.len() {
            0 => continue,
            1 => one,
            _ => more,
        };
        said = said.then(sep).and_list(names);
        said = said.then(format!(" now {verb} id:{now}"));
        sep = "; ";
    }
    said
}

/// Whether `tok` is a `dep:` of an id in `lost`.
fn is_lost_dep(tok: &TokenView<'_>, lost: &BTreeSet<Vec<u8>>) -> bool {
    tok.is_tag(b"dep") && lost.contains(tok.value)
}

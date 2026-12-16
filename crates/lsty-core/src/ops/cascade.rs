//! The cascade: an id that no line carries any more is removed from the
//! `dep:` tokens of the todo file, in the same write, or, for an id `lsty
//! id` replaced, followed with the line it found to that line's new id in
//! both files; and a task the write leaves started and blocked loses its
//! claim, as a blocked task is never underway.

use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap},
};

use super::{
    claim::{ByRow, other_holder},
    env::{Actor, Env},
    lifecycle::for_actor,
    staged::{LineRef, Path, Row},
    tokens::is_claim_tag,
    tx::Tx,
};
use crate::{
    errs::{Clause, Msg, Name, Of, Source},
    list::{FoundId, State, Task, TaskId},
    todotxt::{Line, Stamp, TokenView, anchored, is_gap},
};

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
    ///
    /// `was` is the id as the line carried it, whatever it finds: a `dep:`
    /// on it is followed, not checked; `now` is the id it finds.
    pub(super) fn say_renamed(
        &mut self,
        was: &[u8],
        now: FoundId,
        message: Msg,
    ) {
        self.lost.push((self.messages.len(), was.to_vec()));
        self.renamed.insert(was.to_vec(), now);
        self.say(message);
    }

    /// The ids a line carried when read and no line will carry, and the
    /// ids `lsty id` replaced, followed whether a line keeps them or not:
    /// only for the others are the lines of both files read.
    fn lost_ids(&self) -> BTreeSet<Vec<u8>> {
        let mut lost = self.gone_ids();
        lost.retain(|id| !self.renamed.contains_key(id));
        if !lost.is_empty() {
            let held = self.held_ids();
            lost.retain(|id| self.holders(id, &held).is_empty());
        }
        lost.extend(self.renamed.keys().cloned());
        lost
    }

    /// The ids of the lines that were removed or changed.
    fn gone_ids(&self) -> BTreeSet<Vec<u8>> {
        [Source::Todo, Source::Done]
            .into_iter()
            .flat_map(|source| self.file(source).rows().iter())
            .filter(|row| row.changed())
            .filter_map(|row| self.id_text(row.was()?))
            .collect()
    }

    /// Removes the `dep:` of every lost id from the todo file, or, in
    /// either file, makes it follow the line it found to its new id, and
    /// adds the names of the tasks it touched to the messages about the
    /// ids.
    pub(super) fn cascade(&mut self, env: &Env<'_>) {
        let lost = self.lost_ids();
        if lost.is_empty() {
            return;
        }
        let today = env.clock.today_stamp();
        let mut freed: HashMap<Vec<u8>, Vec<LineRef>> = HashMap::new();
        let (todo, done) = self.dep_lines();
        let at = |source| move |index| LineRef { source, index };
        let todo = todo.into_iter().map(at(Source::Todo));
        let said = ByRow::of(&self.messages);
        for at in todo.chain(done.into_iter().map(at(Source::Done))) {
            let Some(cut) = self.unlink((&said, at), &lost, today) else {
                continue;
            };
            for id in cut {
                freed.entry(id).or_default().push(at);
            }
        }
        let mut freed = self.freed_names(env, freed);
        for (at, id) in std::mem::take(&mut self.lost) {
            let Some(names) = freed.remove(&id) else {
                continue;
            };
            let clauses = self.touched(&id, names);
            if let Some(message) = self.messages.get_mut(at) {
                let said = std::mem::take(message);
                *message = clauses.iter().cloned().fold(said, Msg::with);
                let note = clauses.into_iter().fold(Msg::default(), Msg::with);
                self.notes.push(note);
            }
        }
    }

    /// The tasks each lost id freed, by number in the list the write
    /// leaves, and for an agent by the id that finds each.
    fn freed_names(
        &mut self,
        env: &Env<'_>,
        freed: HashMap<Vec<u8>, Vec<LineRef>>,
    ) -> HashMap<Vec<u8>, Vec<Name>> {
        if freed.is_empty() {
            return HashMap::new();
        }
        let after = self.snapshot_after(env);
        let human = env.actor.is_human();
        let task = self.task_after(&after);
        let name = |at: &LineRef| {
            let nr = self.row_nr(*at).map(|nr| at.source.numbered(nr));
            let name = self.row_name(*at).typed(nr.unwrap_or_default());
            match task(*at) {
                Some(task) => for_actor(&after, task, name, human),
                None => name,
            }
        };
        let names = |at: Vec<LineRef>| at.iter().map(name).collect();
        freed.into_iter().map(|(id, at)| (id, names(at))).collect()
    }

    /// The clauses of the `names` the cascade touched for the id `id`:
    /// unblocked, or, for a renamed id, now waiting for the new one.
    fn touched(&self, id: &[u8], names: Vec<Name>) -> Vec<Clause> {
        match self.renamed.get(id) {
            None => vec![Clause::Unblocked(names)],
            Some(now) => followed(names, now.as_str()),
        }
    }

    /// The rows the cascade may change, of the todo file and of the done
    /// file. A line `lsty id` gave a new id is followed by the tasks that
    /// waited for it when read, in either file; any other lost id is cut
    /// from the todo file, read in the order written.
    fn dep_lines(&self) -> (Vec<usize>, Vec<usize>) {
        if self.renamed.is_empty() {
            return (self.todo.order().to_vec(), Vec::new());
        }
        // A task waits for the first line of an id, the one that is renamed.
        let firsts: Vec<TaskId> = (self.renamed.keys())
            .filter_map(|id| self.snap.tasks_with_id(id).next())
            .map(Task::task_id)
            .collect();
        let follows = |t: &&Task| t.waits().iter().any(|w| firsts.contains(w));
        let rows = |source| {
            let tasks = self.snap.in_source(source).iter().filter(follows);
            tasks.map(|t| t.line_ref().index).collect()
        };
        (rows(Source::Todo), rows(Source::Done))
    }

    /// Takes the claim off every task of the todo file that the write
    /// leaves started and blocked when it was not both before, and gives
    /// the clause of each stop: `2 stopped: waits for 1`, with whose claim
    /// its line held when read.
    pub(super) fn stop_blocked(
        &mut self,
        env: &Env<'_>,
    ) -> Vec<(LineRef, Msg)> {
        let after = self.snapshot_after(env);
        let today = env.clock.today_stamp();
        let order = self.todo.order().to_vec();
        let said = OnceCell::<ByRow>::new();
        let mut stops = Vec::new();
        for task in after.in_source(Source::Todo) {
            if task.state() != State::Doing || !task.blocked() {
                continue;
            }
            let Some(&index) = order.get(task.nr().index()) else {
                continue;
            };
            let Some((line, stopped)) = self.stopped(index, today) else {
                continue;
            };
            let at = self.todo.line_ref(index);
            let said = said.get_or_init(|| ByRow::of(&self.messages));
            self.restate((said, at), &line, &stopped);
            let human = env.actor.is_human();
            let named =
                |t| for_actor(&after, t, self.name_written(&after, t), human);
            let waits = after.blockers_of(task).map(named).collect();
            let holder = self.holder(index, &env.actor);
            let said = named(task).of(Of::Stopped(waits, holder));
            if let Some(row) = self.todo.rows_mut().get_mut(index) {
                row.raw = stopped.shared();
            }
            if !self.primary.iter().any(|p| p.line == at) {
                self.side.push(at);
            }
            stops.push((at, said));
        }
        stops
    }

    /// Whose claim the line of row `index` held when read, when it is not
    /// the actor's.
    fn holder(&self, index: usize, actor: &Actor) -> Option<Vec<u8>> {
        let was = self.todo.rows().get(index).and_then(Row::was);
        let read = was.and_then(|id| self.line(id));
        read.and_then(|l| other_holder(l, actor))
            .map(<[u8]>::to_vec)
    }

    /// The line of row `index` and the line without its claim, unless the
    /// row was started and blocked when read and keeps that claim: an owner,
    /// when it had one (the write gives it no new claim, the rules refuse
    /// that).
    fn stopped(&self, index: usize, today: Stamp) -> Option<(Line, Line)> {
        let row = self.todo.rows().get(index)?;
        let line = Line::parse_shared(&row.raw);
        // The row's own task as read, not the line a move came from.
        let was = row.task.and_then(|id| self.snap.task(id));
        let held = was.filter(|t| t.state() == State::Doing && t.blocked());
        let owned = |l: &Line| l.tags().owner.is_some();
        let kept = |t: &Task| owned(&line) || !owned(self.snap.line(t));
        if held.is_some_and(kept) {
            return None;
        }
        let stopped = anchored(&line.parts(), today, |l| l.cut(is_claim_tag));
        Some((line, stopped))
    }

    /// A text edit says the line it wrote: says `now`, the line a claim
    /// stopped or a `dep:` followed or cut leaves of `line`, for the row
    /// `at`, in its place, as `said` finds it. The row is named only once a
    /// message about it says `line`: a delete asks for each task it frees.
    pub(super) fn restate(
        &mut self,
        (said, at): (&ByRow, LineRef),
        line: &Line,
        now: &Line,
    ) {
        for &i in said.each(Some(at)) {
            if let Some(Clause::Of(name, Of::Line(text))) =
                self.messages.get(i).and_then(Msg::clause)
                && text == line.raw()
                && *name == self.row_name(at)
            {
                let fixed = name.clone().of(Of::Line(now.raw().to_vec()));
                self.messages[i] = fixed;
            }
        }
    }

    /// Points each `dep:` token of an id `lsty id` replaced at its new id,
    /// in the line `at` of either file, and takes those of the other
    /// `lost` ids out of a todo line, saying the line it leaves where the
    /// write said the line (`said` finds it). Gives the ids it touched;
    /// nothing when the row had none.
    fn unlink(
        &mut self,
        (said, at): (&ByRow, LineRef),
        lost: &BTreeSet<Vec<u8>>,
        today: Stamp,
    ) -> Option<BTreeSet<Vec<u8>>> {
        let row = self.row_at(at)?;
        let is_lost =
            |t: &TokenView<'_>| t.is_tag(b"dep") && lost.contains(t.value);
        if !may_name(&row.raw, |id| lost.contains(id)) {
            return None;
        }
        let line = Line::parse_shared(&row.raw);
        let touched: BTreeSet<Vec<u8>> = (line.tokens())
            .filter(is_lost)
            .map(|t| t.value.to_vec())
            .collect();
        if touched.is_empty() {
            return None;
        }
        let mut next = follow(|id| self.renamed.get(id), &line)?;
        if at.source == Source::Todo {
            let cut = anchored(&next.parts(), today, |l| l.cut(is_lost));
            // A done line with no completion date keeps a `dep:` that holds
            // its text off a stamp (see `anchored`): nothing to write.
            if cut.tokens().any(|t| is_lost(&t)) {
                return None;
            }
            next = cut;
        }
        self.restate((said, at), &line, &next);
        let row = self.file_mut(at.source).rows_mut().get_mut(at.index)?;
        row.raw = next.shared();
        row.path = row.path.max(Path::Action);
        self.side.push(at);
        Some(touched)
    }
}

/// `line` with each `dep:` of an id `renamed` gives a new one made one on it,
/// or dropped where the line names that id already, as `lsty dep` adds no
/// `dep:` a line has (`with_dep`). One that holds the text off a stamp
/// can't be dropped: it points at the new id too.
pub(super) fn follow<'a>(
    renamed: impl Fn(&[u8]) -> Option<&'a FoundId>,
    line: &Line,
) -> Option<Line> {
    let tokens = line.tokens().enumerate();
    let deps: Vec<_> = tokens.filter(|(_, t)| t.is_tag(b"dep")).collect();
    let mut next = line.clone();
    for (k, (i, tok)) in deps.iter().enumerate().rev() {
        let Some(now) = renamed(tok.value) else {
            continue;
        };
        let named = deps.iter().any(|(_, t)| t.value == now.bytes());
        let before = deps.get(..k).unwrap_or_default();
        let to = |(_, t): &(_, TokenView<'_>)| renamed(t.value);
        let twice = named || before.iter().any(|d| to(d) == Some(now));
        next = if twice && let Ok(dropped) = next.remove_token(*i) {
            dropped
        } else {
            next.replace_token(*i, now.dep_word().as_bytes())?
        };
    }
    Some(next)
}

/// Whether some `dep:` in `raw` is followed, up to the next colon or gap,
/// by an id `named` takes. A tag's value runs to a gap and has no colon,
/// so every line whose `dep:` names one is kept, without parsing the many
/// that do not.
fn may_name(raw: &[u8], named: impl Fn(&[u8]) -> bool) -> bool {
    let mut parts = raw.split(|b| *b == b':');
    let mut key = parts.next().unwrap_or_default();
    parts.any(|rest| {
        let value = rest.split(|b| is_gap(*b)).next().unwrap_or_default();
        let found = key.ends_with(b"dep") && named(value);
        key = rest;
        found
    })
}

/// The clauses of the `names` whose `dep:` followed a line to the id
/// `now`: those of the todo file, then those of the done file.
fn followed(names: Vec<Name>, now: &str) -> Vec<Clause> {
    let (todo, done): (Vec<Name>, Vec<Name>) =
        names.into_iter().partition(|n| n.source == Source::Todo);
    [todo, done]
        .into_iter()
        .filter(|names| !names.is_empty())
        .map(|names| Clause::Followed(names, now.to_owned()))
        .collect()
}

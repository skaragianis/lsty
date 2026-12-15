//! The claim guard: who may act on a task that is underway, and what a
//! note says when the action takes the claim of another.

use super::{
    env::Actor,
    lifecycle::ClaimOpts,
    refs::Target,
    staged::LineRef,
    tx::{Tx, gone},
};
use crate::{
    errs::{
        Clause, Code, Error, Field, Msg, Name, Of, Phrase, Result, Words,
        lossy,
    },
    list::{Snapshot, Task, TaskId},
    todotxt::Line,
};

/// What the holder of a task that is not the actor's own is called when
/// it is the human.
pub(super) const HUMAN_NAME: &[u8] = b"the human";

/// Who acts, how the claim of another is treated and whether the actor
/// takes it over.
#[derive(Clone, Copy, Debug)]
pub(super) struct Guard<'a> {
    /// Who acts.
    pub(super) actor: &'a Actor,
    /// How a claim of another is treated.
    pub(super) mode: ClaimMode,
    /// The claim flags.
    pub(super) opts: ClaimOpts,
}

impl<'a> Guard<'a> {
    /// The guard of a metadata edit by `actor`.
    pub(super) fn edit(actor: &'a Actor) -> Self {
        Self {
            actor,
            mode: ClaimMode::Edit,
            opts: ClaimOpts::default(),
        }
    }
}

/// How an operation treats a claim held by another actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClaimMode {
    /// A metadata edit: allowed for everyone.
    Edit,
    /// Refuses an agent without `takeover`.
    Guarded,
}

/// The `owner:` of a task, empty when it has none.
pub(super) fn owner_of<'s>(snap: &'s Snapshot, task: &Task) -> &'s [u8] {
    snap.tags(task).owner.unwrap_or_default()
}

/// Who holds `task`, when it is underway and not the actor's own claim.
pub(super) fn held_by_other<'s>(
    snap: &'s Snapshot,
    actor: &Actor,
    task: &Task,
) -> Option<&'s [u8]> {
    let line = snap.line(task);
    other_holder(line, actor).filter(|_| !line.is_done())
}

/// Refuses an agent that acts on a task another actor holds, unless it
/// takes the claim over. `handle` names the task in the message.
pub(super) fn check_task_claim(
    snap: &Snapshot,
    actor: &Actor,
    task: &Task,
    handle: &str,
    opts: ClaimOpts,
) -> Result<()> {
    if actor.is_human()
        || opts.takeover
        || held_by_other(snap, actor, task).is_none()
    {
        return Ok(());
    }
    Err(claimed_error(snap, task, handle))
}

impl Tx {
    /// Runs `act` on the task after the guard of `mode` has passed, then
    /// says whose claim it touched.
    pub(super) fn guarded<F>(
        &mut self,
        guard: Guard<'_>,
        id: TaskId,
        act: F,
    ) -> Result<()>
    where
        F: FnOnce(&mut Self) -> Result<()>,
    {
        let Guard { actor, mode, opts } = guard;
        if mode != ClaimMode::Edit {
            let task = self.task(id).ok_or_else(gone)?;
            check_task_claim(&self.snap, actor, task, &self.handle(id), opts)?;
        }
        let passes = self.passes.len();
        act(self)?;
        // A task left as it was has no claim touched.
        if self.passes.len() == passes {
            self.note_claim(actor, id);
        }
        Ok(())
    }

    /// [`Tx::each_task`] with every task passed through the guard.
    pub(super) fn each_guarded<F>(
        &mut self,
        targets: &[Target],
        guard: Guard<'_>,
        mut each: F,
    ) -> Result<()>
    where
        F: FnMut(&mut Self, TaskId) -> Result<()>,
    {
        self.each_task(targets, |tx, id| {
            tx.guarded(guard, id, |tx| each(tx, id))
        })
    }

    /// [`Tx::each_guarded`] for a metadata edit.
    pub(super) fn each_edit<F>(
        &mut self,
        targets: &[Target],
        actor: &Actor,
        each: F,
    ) -> Result<()>
    where
        F: FnMut(&mut Self, TaskId) -> Result<()>,
    {
        self.each_guarded(targets, Guard::edit(actor), each)
    }

    /// Says that the claim someone else held on the task is gone from its
    /// line, when the action took it: nothing while the line holds it.
    pub(super) fn note_claim(&mut self, actor: &Actor, id: TaskId) {
        let task = self.task(id);
        let Some(holder) =
            task.and_then(|t| held_by_other(&self.snap, actor, t))
        else {
            return;
        };
        let name = self.name(id);
        let line = self.written(&name);
        if line.as_ref().and_then(|l| other_holder(l, actor)) == Some(holder) {
            return;
        }
        let claim =
            Of::Claim(claim_phrase(actor), holder.to_vec(), false, None);
        self.note(name.of(claim));
    }

    /// Says every claim the write touched once, by the lines it leaves: a
    /// note says whether the human has the claim now, a reopen whose task
    /// is left without a claim says no whose it is back to, and a task
    /// stopped says the claim its line held in its stop, in the place of
    /// the note of it.
    pub(super) fn say_claims(&mut self, stops: Vec<(LineRef, Msg)>) {
        for at in 0..self.messages.len() {
            let said = &self.messages[at];
            let Some((name, _)) = said.claimed() else {
                continue;
            };
            if let Some(now) = said_after(said, self.written(name).as_ref()) {
                self.restate_note(at, now);
            }
        }
        for (at, said) in stops {
            self.say_stop(at, said);
        }
    }

    /// Says the stop of the task at row `at`, `said`, in the place of the
    /// note of its claim, when the write said one.
    fn say_stop(&mut self, at: LineRef, said: Msg) {
        let theirs = self.messages.iter().position(|m| {
            matches!(m.clause(),
                Some(Clause::Of(name, Of::Claim(..))) if name.row == Some(at))
        });
        match theirs {
            Some(at) => self.restate_note(at, said),
            None => self.note(said),
        }
    }

    /// The line the task `name` has as the write leaves it; none when it
    /// left it, when it is done or when it has no `started:`: it holds no
    /// claim then, and a line that says so is not parsed.
    fn written(&self, name: &Name) -> Option<Line> {
        let row = self.row_at(name.row?)?;
        let raw = &row.raw;
        let open = !raw.starts_with(b"x ");
        let started = || raw.windows(8).any(|w| w == b"started:");
        (!row.removed && open && started())
            .then(|| Line::parse_shared(&row.raw))
    }

    /// Says `now` in the place of message `at`, a note too when it was one.
    fn restate_note(&mut self, at: usize, now: Msg) {
        let Some(was) = self.messages.get_mut(at) else {
            return;
        };
        let was = std::mem::replace(was, now.clone());
        if let Some(note) = self.notes.iter_mut().find(|n| **n == was) {
            *note = now;
        }
    }
}

/// Who holds the claim `line` carries, done or not, when it is not
/// `actor`'s own: its owner, the human for a claim without one.
pub(super) fn other_holder<'l>(
    line: &'l Line,
    actor: &Actor,
) -> Option<&'l [u8]> {
    let tags = line.tags();
    let owner = tags.owner.unwrap_or_default();
    let other = tags.underway && owner != actor.name().as_bytes();
    other.then_some(if owner.is_empty() { HUMAN_NAME } else { owner })
}

/// What a line says of the claim of `owner`.
#[derive(PartialEq, Eq)]
enum Held {
    /// It still holds it.
    Still,
    /// It does not: the task is not underway, or another owner is first.
    Gone,
    /// The owner is gone and `started:` stays on an open task: the
    /// human's now.
    Yours,
}

fn held(left: &Line, owner: &[u8]) -> Held {
    let tags = left.tags();
    match tags.owner {
        _ if !tags.underway => Held::Gone,
        None | Some([]) if left.is_done() => Held::Gone,
        None | Some([]) => Held::Yours,
        Some(now) if now == owner => Held::Still,
        Some(_) => Held::Gone,
    }
}

/// How a note that said `gone` says the claim of `owner` of the `line` a
/// task is left with: `is` when the line holds it.
fn phrased(line: Option<&Line>, owner: &[u8], gone: Phrase) -> (Phrase, bool) {
    match line.map(|l| held(l, owner)) {
        Some(Held::Yours) => (Phrase::Was, true),
        Some(Held::Still) => (Phrase::Is, false),
        Some(Held::Gone) | None => (gone, false),
    }
}

/// What a note of a claim says again after a write that took its task's
/// line from `before` to `after` (none for no line): nothing when the write
/// left what the line says of that claim as it was; else the same holder,
/// `is` while the line after holds the claim, `was` once it does not. A
/// reopen says whose claim it is back to only while the line after is open
/// and underway. Another message is as it was.
#[must_use]
pub fn claim_after(
    said: &Msg,
    [before, after]: [Option<&Line>; 2],
) -> Option<Msg> {
    if let Some(Clause::Of(_, Of::Claim(_, holder, ..))) = said.clause() {
        let hold =
            |line: Option<&Line>| line.map_or(Held::Gone, |l| held(l, holder));
        if hold(before) == hold(after) {
            return None;
        }
    }
    Some(said_after(said, after).unwrap_or_else(|| said.clone()))
}

/// [`claim_after`] by `line`, the line the task has after the write, none
/// when it has none; none when `said` already says it, so the caller
/// copies nothing.
fn said_after(said: &Msg, line: Option<&Line>) -> Option<Msg> {
    match said.clause() {
        Some(Clause::Of(name, Of::Claim(how, holder, was_yours, since))) => {
            let (phrase, yours) = phrased(line, holder, *how);
            if (phrase, yours) == (*how, *was_yours) {
                return None;
            }
            let claim =
                Of::Claim(phrase, holder.clone(), yours, since.clone());
            Some(name.clone().of(claim))
        }
        Some(Clause::Of(name, Of::Reopened(at, Some(_))))
            if !line.is_some_and(|l| !l.is_done() && l.tags().underway) =>
        {
            Some(name.clone().of(Of::Reopened(at.clone(), None)))
        }
        _ => None,
    }
}

/// What a note says about the holder of a claim `actor` took: an agent
/// took it over, the human ended it.
pub(super) const fn claim_phrase(actor: &Actor) -> Phrase {
    if actor.is_human() {
        Phrase::Was
    } else {
        Phrase::TakenOver
    }
}

/// The `claimed` error for a task another actor holds.
fn claimed_error(snap: &Snapshot, task: &Task, handle: &str) -> Error {
    let (holder, owner) = match owner_of(snap, task) {
        [] => (HUMAN_NAME, Field::Null),
        name => (name, Field::Str(lossy(name))),
    };
    let since = task.started();
    let started = since.map_or(Field::Null, |at| Field::Str(at.to_string()));
    let since = since.map(|at| at.strftime("%Y-%m-%dT%H:%MZ").to_string());
    let claim = Of::Claim(Phrase::Is, lossy(holder).into(), false, since);
    Error::new(Code::Claimed, snap.name(task, handle.to_owned()).of(claim))
        .with_hint(Words::Claimed)
        .with_field("owner", owner)
        .with_field("started", started)
        .with_task(snap.ref_of(task))
}

//! The claim guard: who may act on a task that is underway, and what a
//! note says when the action takes the claim of another.

use std::{cell::OnceCell, collections::HashMap};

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
        let notes = OnceCell::new();
        for at in 0..self.messages.len() {
            let said = &self.messages[at];
            let Some((name, _)) = said.claimed() else {
                continue;
            };
            if let Some(now) = said_after(said, self.written(name).as_ref()) {
                self.restate_note(&notes, at, now);
            }
        }
        let said = OnceCell::<ByRow>::new();
        for stop in stops {
            let said = said.get_or_init(|| ByRow::of(&self.messages));
            self.say_stop((said, &notes), stop);
        }
    }

    /// Says the stop of the task at row `at`, `msg`, in the place of the
    /// note of its claim, when the write said one: `said` finds it among
    /// the messages, `notes` among the notes.
    fn say_stop(
        &mut self,
        (said, notes): (&ByRow, &OnceCell<ByRow>),
        (at, msg): (LineRef, Msg),
    ) {
        let is_claim =
            |m: &Msg| matches!(m.clause(), Some(Clause::Of(_, Of::Claim(..))));
        match said.first(&self.messages, Some(at), is_claim) {
            Some(at) => self.restate_note(notes, at, msg),
            None => self.note(msg),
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

    /// Says `now` in the place of message `at`, a note too when it was
    /// one, as `notes` finds it, indexed the first time it is sought.
    fn restate_note(&mut self, notes: &OnceCell<ByRow>, at: usize, now: Msg) {
        let notes = notes.get_or_init(|| ByRow::of(&self.notes));
        let Some(was) = self.messages.get_mut(at) else {
            return;
        };
        let was = std::mem::replace(was, now.clone());
        let row = about(&was).and_then(|name| name.row);
        if let Some(i) = notes.first(&self.notes, row, |n| *n == was) {
            self.notes[i] = now;
        }
    }
}

/// Where the one-clause messages of a list are, by the row of the task
/// each is about, so that a message is found again by its row. A message
/// is only ever replaced by one about the same task, and one pushed after
/// is never sought, so the index holds while the write says more.
pub(super) struct ByRow(HashMap<Option<LineRef>, Vec<usize>>);

impl ByRow {
    /// The index of `said`.
    pub(super) fn of(said: &[Msg]) -> Self {
        sought(said.len());
        let mut rows = HashMap::<_, Vec<usize>>::new();
        for (at, msg) in said.iter().enumerate() {
            if let Some(name) = about(msg) {
                rows.entry(name.row).or_default().push(at);
            }
        }
        Self(rows)
    }

    /// The first message of `said` about the task at `row` that `is`, as
    /// it stands now.
    pub(super) fn first(
        &self,
        said: &[Msg],
        row: Option<LineRef>,
        is: impl Fn(&Msg) -> bool,
    ) -> Option<usize> {
        let mut at = self.each(row).iter().copied();
        at.find(|&at| said.get(at).is_some_and(&is))
    }

    /// Every message about the task at `row`, in the order said.
    pub(super) fn each(&self, row: Option<LineRef>) -> &[usize] {
        let at = self.0.get(&row).map_or(&[][..], Vec::as_slice);
        sought(at.len());
        at
    }
}

/// The task a message of one clause is about; none for any other
/// message, which is never sought by its row.
fn about(msg: &Msg) -> Option<&Name> {
    let Some(Clause::Of(name, _)) = msg.clause() else {
        return None;
    };
    Some(name)
}

#[cfg(test)]
thread_local! {
    /// How many messages were indexed or looked at to find one again by
    /// its row, so that a test can hold a write to a cost that does not
    /// grow with each message.
    pub(super) static SOUGHT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Counts `messages` indexed or looked at (`SOUGHT`).
fn sought(
    #[cfg_attr(
        not(test),
        expect(unused_variables, reason = "counted in tests")
    )]
    messages: usize,
) {
    #[cfg(test)]
    SOUGHT.with(|n| n.set(n.get() + messages));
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

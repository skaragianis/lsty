//! The claim guard: who may act on a task that is underway, and what a
//! warning says when the actor is not its holder.

use super::{
    env::Actor,
    lifecycle::ClaimOpts,
    refs::Target,
    staged::LineRef,
    tx::{Tx, gone},
};
use crate::{
    errs::{
        Code, Error, Field, Msg, Name, Note, Phrase, Place, Result, lossy,
    },
    list::{Snapshot, Task, TaskId},
    todotxt::Line,
};

/// What the holder of a task that is not the actor's own is called when
/// it is the human.
pub(super) const HUMAN_NAME: &[u8] = b"the human";

const CLAIMED_HINT: &str = "pick another task with lsty next; \
                            pass --takeover only when told to";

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
    /// A metadata edit: allowed for everyone, with a warning.
    Edit,
    /// Refuses an agent without `takeover`; the human is warned as for an
    /// edit.
    Guarded,
    /// Ends or takes the claim: refuses an agent without `takeover`; the
    /// human is told the claim was theirs to end.
    Ends,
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
            self.note_claim(actor, id, mode);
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

    /// Says that the task was held by someone else, as `mode` touched its
    /// claim; [`Tx::say_claims`] words it by the line the write leaves.
    pub(super) fn note_claim(
        &mut self,
        actor: &Actor,
        id: TaskId,
        mode: ClaimMode,
    ) {
        let task = self.task(id);
        let Some(holder) =
            task.and_then(|t| held_by_other(&self.snap, actor, t))
        else {
            return;
        };
        let holder = holder.to_vec();
        let phrase = claim_phrase(actor.is_human(), mode);
        self.note(Msg::claim(self.name(id), phrase, holder, false));
    }

    /// Says every claim the write touched once, by the lines it read and
    /// the lines it leaves: a note the person's key left a claim in says
    /// whether the line still holds it, a reopen whose task is left without
    /// a claim says no whose it is back to, and a task stopped says the
    /// claim its line held in its stop, in the place of the note of it.
    pub(super) fn say_claims(
        &mut self,
        actor: &Actor,
        stops: Vec<(LineRef, Msg)>,
    ) {
        for at in 0..self.messages.len() {
            let said = &self.messages[at];
            let Some(name) = said.claimed() else {
                continue;
            };
            let keep = matches!(said.note(), Some(Note::Claim { how, .. })
                if !actor.is_human() || *how != Phrase::Is);
            if !keep {
                let now = said_after(said, self.written(name).as_ref());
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
            matches!(m.note(),
                Some(Note::Claim { name, .. }) if name.row == Some(at))
        });
        let said = Msg::stopped(said);
        match theirs {
            Some(at) => self.restate_note(at, said),
            None => self.note(said),
        }
    }

    /// The line the task `name` has as the write leaves it; none when it
    /// left it.
    fn written(&self, name: &Name) -> Option<Line> {
        let LineRef { source, index } = name.row?;
        let row = self.file(source).rows().get(index)?;
        (!row.removed).then(|| Line::parse_shared(&row.raw))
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

/// Every holder but `actor` of the claim `line` carries, done or not: its
/// owners, the human for a claim without one.
pub(super) fn other_holders<'l>(
    line: &'l Line,
    actor: &Actor,
) -> Vec<&'l [u8]> {
    let owners = line.tokens().filter(|t| t.is_tag(b"owner"));
    let mut held: Vec<_> = owners.map(|t| t.value).collect();
    if held.is_empty() {
        held.push(b"");
    }
    held.retain(|&o| line.tags().underway && o != actor.name().as_bytes());
    let name = |o: &'l [u8]| if o.is_empty() { HUMAN_NAME } else { o };
    held.into_iter().map(name).collect()
}

/// What a line says of the claim of `owner`.
enum Held {
    /// It still holds it.
    Still,
    /// It does not: the task is not underway, or another owner is first.
    Gone,
    /// The owner is gone and `started:` stays: the human's now.
    Yours,
}

fn held(left: &Line, owner: &[u8]) -> Held {
    let tags = left.tags();
    match tags.owner {
        _ if !tags.underway => Held::Gone,
        None | Some([]) => Held::Yours,
        Some(now) if now == owner => Held::Still,
        Some(_) => Held::Gone,
    }
}

/// How a note says the claim of `owner` of the `line` a task is left with:
/// as `still` when the line holds it, as `none` when there is no line.
fn phrased(
    line: Option<&Line>,
    owner: &[u8],
    still: Phrase,
    none: Phrase,
) -> (Phrase, bool) {
    match line.map(|l| held(l, owner)) {
        Some(Held::Gone) => (Phrase::Was, false),
        Some(Held::Yours) => (Phrase::Was, true),
        Some(Held::Still) => (still, false),
        None => (none, false),
    }
}

/// What a note of a claim says of the lines `after` a write, by the line
/// its task has there: the same holder, `is` while the line holds the
/// claim, `was` once it does not; a reopen says whose claim it is back to
/// only while the line is open and underway. Another message is as it was.
pub fn claim_after(said: &Msg, after: &Snapshot) -> Msg {
    let line = said.claimed().and_then(|name| match name.place {
        Some(Place::Written(nr)) => {
            after.file(name.source).lines.get(nr.index())
        }
        _ => None,
    });
    said_after(said, line)
}

/// [`claim_after`] by `line`, the line the task has after the write, none
/// when it has none.
fn said_after(said: &Msg, line: Option<&Line>) -> Msg {
    match said.note() {
        Some(Note::Claim { name, holder, .. }) => {
            let (phrase, yours) =
                phrased(line, holder, Phrase::Is, Phrase::Was);
            Msg::claim(name.clone(), phrase, holder, yours)
        }
        Some(Note::BackTo { reopened, .. })
            if !line.is_some_and(|l| !l.is_done() && l.tags().underway) =>
        {
            reopened.clone()
        }
        _ => said.clone(),
    }
}

/// What a note says about the holder of a claim that `mode` touched.
pub(super) fn claim_phrase(human: bool, mode: ClaimMode) -> Phrase {
    match (human, mode) {
        (false, ClaimMode::Edit)
        | (true, ClaimMode::Edit | ClaimMode::Guarded) => Phrase::Is,
        (false, ClaimMode::Guarded | ClaimMode::Ends) => Phrase::TakenOver,
        (true, ClaimMode::Ends) => Phrase::Was,
    }
}

/// The `claimed` error for a task another actor holds.
fn claimed_error(snap: &Snapshot, task: &Task, handle: &str) -> Error {
    let (holder, owner) = match owner_of(snap, task) {
        [] => (HUMAN_NAME, Field::Null),
        name => (name, Field::Str(lossy(name))),
    };
    let mut said = Msg::claim(
        snap.name(task, handle.to_owned()),
        Phrase::Is,
        lossy(holder).as_bytes(),
        false,
    );
    let mut started = Field::Null;
    if let Some(at) = task.started() {
        said = said.then(format!(" since {}", at.strftime("%Y-%m-%dT%H:%MZ")));
        started = Field::Str(at.to_string());
    }
    Error::named(Code::Claimed, said)
        .with_hint(CLAIMED_HINT)
        .with_field("owner", owner)
        .with_field("started", started)
        .with_task(snap.ref_of(task))
}

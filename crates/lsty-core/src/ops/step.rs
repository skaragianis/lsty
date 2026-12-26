//! The call a hint gives: chosen by the checks that call will meet, asked
//! of the task it names, never copied from the call that was refused.

use std::{cell::OnceCell, iter::once};

use super::{
    Actor,
    claim::held_by_other,
    lifecycle::undep_hint,
    moves::{Keeps, Reopened, held_back, may_leave_twin, reopens},
    refs::Target,
    reopen::reopens_empty,
    tx::hinted,
};
use crate::{
    errs::{After, Call, Given, Hint, Name, Source, Verb, Words},
    list::{Claim, Snapshot, State, Task, TaskSet, expect_arg},
};

/// Why no call passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A task to start or finish waits for another.
    Blocked,
    /// Another actor holds the task.
    Claimed,
}

/// The verb of the call that passes the checks of `task` in `snap` when
/// `want` then `after` is wanted, asked in the order the operation asks
/// them by `actor` with the options `given`: a line of the done file is
/// reopened first, or deleted where reopening would empty it, but by `id` when
/// it has an id, which `id` checks in place. A line of the done file whose id
/// is on another staying there is given a new one by `id` before it can
/// move back, but for the half a stopped move left, which moves as it is.
/// `--ignore-blocked` meets no blocked check. `keeps` is one for every hint
/// of a command.
///
/// # Errors
///
/// Why no call passes: a task to start or finish is blocked, or another
/// holds it.
pub fn passing(
    (snap, keeps): (&Snapshot, &Keeps),
    task: &Task,
    (want, after): (Verb, After),
    by: (&Actor, Given),
) -> Result<Verb, Stop> {
    let verb = own_step(snap, task, (want, after), by)?;
    // a line with an id is never emptied, so no `del` is meant instead
    Ok(if keeps.held(snap, task) {
        Verb::Id
    } else {
        verb
    })
}

/// [`passing`] but for the other lines with the id of `task`.
fn own_step(
    snap: &Snapshot,
    task: &Task,
    (want, after): (Verb, After),
    by: (&Actor, Given),
) -> Result<Verb, Stop> {
    // an id, which others share, stays on the line
    let empties = !task.shares_id() && reopens_empty(snap.line(task));
    match (is_closed(snap, task, want, empties), empties) {
        (true, true) => Ok(Verb::Del),
        (true, false) => Ok(Verb::Reopen),
        (false, _) => open_step(snap, task, (want, after), by),
    }
}

/// Whether `want` waits for `task` to be reopened first, or for a line that
/// `empties` when it is, to be deleted.
fn is_closed(snap: &Snapshot, task: &Task, want: Verb, empties: bool) -> bool {
    let archived = task.source() == Source::Done;
    match want {
        Verb::Reopen => true,
        // A line of the todo file is reopened, not restored.
        Verb::Restore => !archived || empties,
        // Of the done file, a line reopening would empty is deleted, any
        // other reopened; one with an id has it checked in place.
        Verb::Id => archived && snap.id_text(task).is_none(),
        Verb::Del | Verb::Do | Verb::Pri => archived,
        // A claim of a done line is changed only once it is open.
        Verb::Start | Verb::Stop => archived || task.state() == State::Done,
    }
}

/// [`passing`] of an open `task`: another's claim refuses an agent without
/// `--takeover` that finishes, deletes, starts or stops it, an agent
/// finishes only what it started, and a blocked task is neither started nor
/// finished but by `--ignore-blocked`.
fn open_step(
    snap: &Snapshot,
    task: &Task,
    (want, after): (Verb, After),
    (actor, given): (&Actor, Given),
) -> Result<Verb, Stop> {
    if refused_for_claim(snap, task, want, (actor, given)) {
        return Err(Stop::Claimed);
    }
    let agent = !actor.is_human();
    let unstarted = agent && task.claim() == Claim::None;
    let step = if want == Verb::Do && unstarted {
        (Verb::Start, After::None)
    } else {
        (want, after)
    };
    if waits(task, step) {
        return Err(Stop::Blocked);
    }
    Ok(step.0)
}

/// Whether `want` of `task` is refused to an agent for another's claim: a
/// finish, delete, start or stop without `--takeover`.
fn refused_for_claim(
    snap: &Snapshot,
    task: &Task,
    want: Verb,
    (actor, given): (&Actor, Given),
) -> bool {
    let checked = match want {
        Verb::Do | Verb::Del | Verb::Start | Verb::Stop => true,
        Verb::Reopen | Verb::Pri | Verb::Id | Verb::Restore => false,
    };
    // only a claimed task is read for who holds it
    let asked = checked && !actor.is_human() && !given.takeover;
    asked
        && task.claim() != Claim::None
        && held_by_other(snap, actor, task).is_some()
}

/// Whether `want` then `after` meets the blocked check of `task`: a start,
/// or a do without `--ignore-blocked`. A stop or a priority of a task on a
/// cycle meets it too: nothing writes such a task but what takes it off.
fn waits(task: &Task, (want, after): (Verb, After)) -> bool {
    match want {
        Verb::Stop | Verb::Pri => task.cycle(),
        Verb::Do | Verb::Start => {
            task.blocked() && after != After::IgnoreBlocked
        }
        Verb::Del | Verb::Reopen | Verb::Id | Verb::Restore => false,
    }
}

/// [`own_step`] of a task of the call of `ids`, which a do of them all takes
/// past the prerequisites in it.
fn own_step_in(
    ids: &TaskSet,
    (snap, task): (&Snapshot, &Task),
    (want, after): (Verb, After),
    by: (&Actor, Given),
) -> Result<Verb, Stop> {
    let past =
        want == Verb::Do && !snap.waits_outside(task, |t| ids.contains(t));
    let after = if past { After::IgnoreBlocked } else { after };
    own_step(snap, task, (want, after), by)
}

/// A task of a call and the target that names it, `None` for the one refused.
pub(super) type Called<'t> = (Option<&'t Target>, &'t Task);

/// `call` when each task of it passes as `want` with all of them in it, in an
/// order that runs: as typed, or else with the lines of the todo file first
/// (see [`reopens`]).
fn each_passes<'t>(
    (snap, keeps, by): (&'t Snapshot, &Keeps, (&Actor, Given)),
    (want, after): (Verb, After),
    call: Vec<Called<'t>>,
    alone: &Alone<'t>,
) -> Option<Vec<Called<'t>>> {
    let mut ids = TaskSet::default();
    for (_, task) in &call {
        ids.insert(task.task_id(), snap.tasks().len());
    }
    let named = |t: &Task| ids.contains(t.task_id());
    let reopening = want == Verb::Reopen;
    let mut asks = false;
    // the last line of an id tells whether one stays, so it is asked first
    let passes = call.iter().rev().all(|&(_, task)| {
        own_step_in(&ids, (snap, task), (want, after), by) == Ok(want)
            && match task.source() {
                Source::Todo => {
                    asks = asks || (reopening && may_leave_twin(snap, task));
                    true
                }
                Source::Done => {
                    let asked = (snap, keeps);
                    held_back(asked, task, Source::Todo, named) == Some(false)
                }
            }
    });
    if !passes {
        return None;
    }
    if asks {
        in_order((snap, keeps), call, alone)
    } else {
        Some(call)
    }
}

/// The `call` of a reopening that may leave twins, in the order known to
/// leave none, if any (see [`each_passes`]).
fn in_order<'t>(
    asked: (&'t Snapshot, &Keeps),
    mut call: Vec<Called<'t>>,
    alone: &Alone<'t>,
) -> Option<Vec<Called<'t>>> {
    let leaves = |call: &[Called<'t>]| {
        if call.len() == 1 {
            return alone.leaves(asked);
        }
        let tasks = call.iter().map(|&(_, task)| task);
        reopens(asked, tasks, alone.held(asked))
    };
    match leaves(&call) {
        Reopened::Runs => return Some(call),
        // past the room no order is known to run
        Reopened::NotKnown => return None,
        Reopened::Twin(_) => {}
    }
    let archived = |(_, task): &Called<'t>| task.source() == Source::Done;
    if call.is_sorted_by_key(archived) {
        return None;
    }
    call.sort_by_key(archived);
    matches!(leaves(&call), Reopened::Runs).then_some(call)
}

/// What reopening the refused line alone leaves, asked once for a hint.
struct Alone<'t> {
    refused: &'t Task,
    left: OnceCell<Reopened<'t>>,
    twinned: OnceCell<bool>,
}

impl<'t> Alone<'t> {
    /// Whether it is a line of the todo file that may leave a twin, while the
    /// room is open to tell.
    fn twinned(&self, (snap, keeps): (&Snapshot, &Keeps)) -> bool {
        *self.twinned.get_or_init(|| {
            !keeps.is_spent()
                && self.refused.source() == Source::Todo
                && may_leave_twin(snap, self.refused)
        })
    }

    /// What to hold back for it of the room while its call is judged.
    fn held(&self, (snap, keeps): (&Snapshot, &Keeps)) -> usize {
        if self.twinned((snap, keeps)) {
            keeps.held_for(snap, self.refused)
        } else {
            0
        }
    }

    fn leaves(&self, (snap, keeps): (&'t Snapshot, &Keeps)) -> Reopened<'t> {
        let ask = || reopens((snap, keeps), once(self.refused), 0);
        *self.left.get_or_init(ask)
    }

    /// The hint its reopening prints when it leaves a twin (see
    /// [`twin_hint`]).
    fn hint(&self, asked: (&'t Snapshot, &Keeps)) -> Option<Hint> {
        self.twinned(asked)
            .then(|| twin_hint(asked, self))
            .flatten()
    }
}

/// What each target of `call` is named, `refused` the one that has no target.
fn names_of(
    snap: &Snapshot,
    call: &[Called<'_>],
    refused: &Name,
) -> Vec<Name> {
    let called = |&(target, task): &Called<'_>| match target {
        Some(t) => t.naming(snap.name(task, String::new())).called(),
        None => refused.clone().called(),
    };
    call.iter().map(called).collect()
}

/// The hint of the call [`passing`] chooses for `refused`, the task a
/// refusal names, as `name` calls it, when `want` then `after` is wanted
/// by `actor`: over `call`, the targets of the call it is one of, when
/// each of them passes as `want` in an order, a do past the prerequisites
/// in it; else of it alone, named even over a selection when the call is
/// another than `want`. On a cycle, where nothing it waits for can be
/// finished first, a do is past its blockers and a start takes off the
/// `dep:` that leads back. None passing, the words of why. A reopening of
/// it alone that leaves a twin has the hint of its own refusal.
pub(super) fn step_of<'t>(
    (snap, keeps, by): (&'t Snapshot, &Keeps, (&Actor, Given)),
    (want, after): (Verb, After),
    (name, refused): (Name, &'t Task),
    call: Option<Vec<Called<'t>>>,
) -> Hint {
    hinted();
    let cycle = want == Verb::Do && refused.cycle();
    let after = if cycle { After::IgnoreBlocked } else { after };
    let (left, twinned) = (OnceCell::new(), OnceCell::new());
    let alone = Alone {
        refused,
        left,
        twinned,
    };
    let each =
        |call| each_passes((snap, keeps, by), (want, after), call, &alone);
    if let Some(call) = call.and_then(each) {
        let names = names_of(snap, &call, &name);
        return chosen((snap, by), (want, want), (names, &call), after);
    }
    let verb = match passing((snap, keeps), refused, (want, after), by) {
        Ok(verb) => verb,
        Err(Stop::Claimed) => return Hint::Words(Words::Claimed),
        Err(Stop::Blocked) => {
            let (id, human) = (refused.task_id(), by.0.is_human());
            let undep = undep_hint(snap, id, name, human);
            return undep.unwrap_or(Hint::Blocked(None));
        }
    };
    if verb == Verb::Reopen
        && let Some(hint) = alone.hint((snap, keeps))
    {
        return hint;
    }
    let name = if verb == want {
        name.alone()
    } else {
        name.own()
    };
    let named = (vec![name], &[(None, refused)][..]);
    chosen((snap, by), (verb, want), named, after)
}

/// The hint the reopening of `refused` alone, a line of the todo file, prints
/// when it is known to leave a twin in the done file: that takes a new id.
#[cold]
#[inline(never)]
fn twin_hint<'t>(
    (snap, keeps): (&'t Snapshot, &Keeps),
    alone: &Alone<'t>,
) -> Option<Hint> {
    let Reopened::Twin(stays) = alone.leaves((snap, keeps)) else {
        return None;
    };
    let at = format!("done:{}", stays.nr());
    Some(Hint::NewId(snap.name(stays, at), expect_arg(snap, stays)))
}

/// What the hint of `verb` says after its call when `want` then `after` was
/// wanted: nothing for another verb, which takes its own words, `del …`,
/// `start it first: …`, but `id` in place of the verb keeps it: that call
/// too comes `first`.
fn said_after((verb, want): (Verb, Verb), after: After) -> After {
    if verb == want || verb == Verb::Id {
        after
    } else {
        After::None
    }
}

/// The hint to run `verb` on `named`, then what [`said_after`] keeps of
/// `after`. The call repeats the options given that `verb`
/// takes. An agent's number carries its guard.
fn chosen(
    (snap, (actor, given)): (&Snapshot, (&Actor, Given)),
    (verb, want): (Verb, Verb),
    (names, call): (Vec<Name>, &[Called<'_>]),
    after: After,
) -> Hint {
    let after = said_after((verb, want), after);
    let guards = names
        .iter()
        .zip(call)
        .filter(|(name, _)| !actor.is_human() && !name.by_id)
        .map(|(_, (_, task))| expect_arg(snap, task))
        .collect();
    let step = Call::chosen(verb, names, guards, after).repeating(given);
    if verb == Verb::Start && want != Verb::Start {
        Hint::StartFirst(step)
    } else {
        Hint::Run(step)
    }
}

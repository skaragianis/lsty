//! The call a hint gives: chosen by the checks that call will meet, asked
//! of the task it names, never copied from the call that was refused.

use super::{
    Actor,
    claim::held_by_other,
    lifecycle::undep_hint,
    moves::{Keeps, held_back},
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

/// Whether a twin of `task`, a line of the done file, stays there and holds
/// it back when those that `leaves` is true of go back (see [`held_back`]).
fn stays(
    asked: (&Snapshot, &Keeps),
    task: &Task,
    leaves: impl Fn(&Task) -> bool,
) -> Option<bool> {
    if task.source() == Source::Todo {
        // `id` gives a line of the todo file no other id for one of the done
        // file: the refused reopening names the line that takes one
        return Some(false);
    }
    held_back(asked, task, Source::Todo, leaves)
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

/// Whether each task of `call` passes as `want` with all of them in it.
fn each_passes(
    (snap, keeps, by): (&Snapshot, &Keeps, (&Actor, Given)),
    (want, after): (Verb, After),
    call: &[(Name, &Task)],
) -> bool {
    let mut ids = TaskSet::default();
    for (_, task) in call {
        ids.insert(task.task_id(), snap.tasks().len());
    }
    // the last line of an id tells whether one stays, so it is asked first
    call.iter().rev().all(|(_, task)| {
        let past =
            want == Verb::Do && !snap.waits_outside(task, |t| ids.contains(t));
        let after = if past { After::IgnoreBlocked } else { after };
        let named = |t: &Task| ids.contains(t.task_id());
        own_step(snap, task, (want, after), by) == Ok(want)
            && stays((snap, keeps), task, named) == Some(false)
    })
}

/// The hint of the call [`passing`] chooses for `refused`, the task a
/// refusal names, as `name` calls it, when `want` then `after` is wanted
/// by `actor`: over `call`, the targets of the call it is one of, when
/// each of them passes as `want`, a do past the prerequisites in it; else
/// of it alone, named even over a selection when the call is another than
/// `want`. On a cycle, where nothing it waits for can be finished first,
/// a do is past its blockers and a start takes off the `dep:` that leads
/// back. None passing, the words of why.
pub(super) fn step_of(
    (snap, keeps, by): (&Snapshot, &Keeps, (&Actor, Given)),
    (want, after): (Verb, After),
    (name, refused): (Name, &Task),
    call: Option<Vec<(Name, &Task)>>,
) -> Hint {
    hinted();
    let cycle = want == Verb::Do && refused.cycle();
    let after = if cycle { After::IgnoreBlocked } else { after };
    let each =
        |call: &Vec<_>| each_passes((snap, keeps, by), (want, after), call);
    if let Some(call) = call.filter(each) {
        return chosen((snap, by), (want, want), call, after);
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
    let name = if verb == want {
        name.alone()
    } else {
        name.own()
    };
    chosen((snap, by), (verb, want), vec![(name, refused)], after)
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
    named: Vec<(Name, &Task)>,
    after: After,
) -> Hint {
    let after = said_after((verb, want), after);
    let guards = named
        .iter()
        .filter(|(name, _)| !actor.is_human() && !name.by_id)
        .map(|(_, task)| expect_arg(snap, task))
        .collect();
    let targets = named.into_iter().map(|(name, _)| name).collect();
    let step = Call::chosen(verb, targets, guards, after).repeating(given);
    if verb == Verb::Start && want != Verb::Start {
        Hint::StartFirst(step)
    } else {
        Hint::Run(step)
    }
}

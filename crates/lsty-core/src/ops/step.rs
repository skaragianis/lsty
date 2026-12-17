//! The call a hint gives: chosen by the checks that call will meet, asked
//! of the task it names, never copied from the call that was refused.

use super::{
    Actor, claim::held_by_other, lifecycle::undep_hint, reopen::reopens_empty,
    tx::hinted,
};
use crate::{
    errs::{After, Call, Hint, Name, Source, Verb, Words},
    list::{Claim, Snapshot, Task, expect_arg},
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
/// them by `actor`: a line of the done file is reopened first, or deleted
/// where reopening would empty it, but by `id` when it has an id, which
/// `id` checks in place. `--ignore-blocked` meets no blocked check.
///
/// # Errors
///
/// Why no call passes: a task to start or finish is blocked, or another
/// holds it.
pub fn passing(
    snap: &Snapshot,
    task: &Task,
    (want, after): (Verb, After),
    actor: &Actor,
) -> Result<Verb, Stop> {
    let archived = task.source() == Source::Done;
    let empties = reopens_empty(snap.line(task));
    let closed = match want {
        Verb::Reopen => true,
        // A line of the todo file is reopened, not restored.
        Verb::Restore => !archived || empties,
        // Of the done file, a line reopening would empty is deleted, any
        // other reopened; one with an id has it checked in place.
        Verb::Id => archived && snap.id_text(task).is_none(),
        Verb::Del | Verb::Do | Verb::Pri | Verb::Start => archived,
    };
    match (closed, empties) {
        (true, true) => Ok(Verb::Del),
        (true, false) => Ok(Verb::Reopen),
        (false, _) => open_step(snap, task, (want, after), actor),
    }
}

/// [`passing`] of an open `task`: another's claim refuses an agent that
/// finishes it, an agent finishes only what it started, and a blocked task
/// is neither started nor finished but by `--ignore-blocked`.
fn open_step(
    snap: &Snapshot,
    task: &Task,
    (want, after): (Verb, After),
    actor: &Actor,
) -> Result<Verb, Stop> {
    let agent = !actor.is_human();
    let finishes = agent && want == Verb::Do;
    if finishes && held_by_other(snap, actor, task).is_some() {
        return Err(Stop::Claimed);
    }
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

/// Whether `want` then `after` meets the blocked check of `task`: a start,
/// or a do without `--ignore-blocked`.
fn waits(task: &Task, (want, after): (Verb, After)) -> bool {
    let checked = [Verb::Do, Verb::Start].contains(&want);
    checked && task.blocked() && after != After::IgnoreBlocked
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
    (snap, actor): (&Snapshot, &Actor),
    (want, after): (Verb, After),
    (name, refused): (Name, &Task),
    call: Option<Vec<(Name, &Task)>>,
) -> Hint {
    hinted();
    let cycle = want == Verb::Do && refused.cycle();
    let after = if cycle { After::IgnoreBlocked } else { after };
    let passes =
        |task: &Task, after| passing(snap, task, (want, after), actor);
    // The blocked check a call meets is a do's, which finishes a
    // prerequisite of the call before the task waiting for it: only one
    // outside the call blocks.
    let each = |call: &[(Name, &Task)]| {
        let ids = call.iter().map(|(_, task)| task.task_id()).collect();
        call.iter().all(|(_, task)| {
            let past = !snap.waits_outside(task, &ids);
            let after = if past { After::IgnoreBlocked } else { after };
            passes(task, after) == Ok(want)
        })
    };
    if let Some(call) = call.filter(|call| each(call)) {
        return chosen((snap, actor), (want, want), call, after);
    }
    let verb = match passes(refused, after) {
        Ok(verb) => verb,
        Err(Stop::Claimed) => return Hint::Words(Words::Claimed),
        Err(Stop::Blocked) => {
            let (id, human) = (refused.task_id(), actor.is_human());
            let undep = undep_hint(snap, id, name, human);
            return undep.unwrap_or(Hint::Blocked(None));
        }
    };
    let name = if verb == want {
        name.alone()
    } else {
        name.own()
    };
    chosen((snap, actor), (verb, want), vec![(name, refused)], after)
}

/// The hint to run `verb` on `named`, then `after` unless `verb` is
/// another than `want`: a changed verb takes its own words, `del …`,
/// `start it first: …`. An agent's number carries its guard.
fn chosen(
    (snap, actor): (&Snapshot, &Actor),
    (verb, want): (Verb, Verb),
    named: Vec<(Name, &Task)>,
    after: After,
) -> Hint {
    let after = if verb == want { after } else { After::None };
    let guards = named
        .iter()
        .filter(|(name, _)| !actor.is_human() && !name.by_id)
        .map(|(_, task)| expect_arg(snap, task))
        .collect();
    let targets = named.into_iter().map(|(name, _)| name).collect();
    let step = Call::chosen(verb, targets, guards, after);
    if verb == Verb::Start {
        Hint::StartFirst(step)
    } else {
        Hint::Run(step)
    }
}

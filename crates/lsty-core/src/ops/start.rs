//! `start`: mark tasks as underway.

use super::{
    Pass,
    claim::{check_task_claim, claim_phrase, held_by_other},
    env::Env,
    lifecycle::{ClaimOpts, refuse_blocked, with_claim},
    refs::Target,
    result::Outcome,
    run::run,
    staged::Path,
    tx::{Tx, gone},
};
use crate::{
    errs::{After, Of, Result, Verb},
    list::{State, TaskId},
    todotxt::{Holder, Line},
};

/// Marks each target as underway, with the time of the clock.
///
/// # Errors
///
/// `wrong_state` for a done task, `blocked` for a task that waits for
/// another, and whatever the rules refuse.
pub fn start(
    env: &Env<'_>,
    targets: &[Target],
    opts: ClaimOpts,
) -> Result<Outcome> {
    run(env, "start", false, |tx| {
        tx.each_task(targets, opts.into(), |tx, id| {
            start_task(tx, env, id, opts)
        })
    })
}

fn start_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<()> {
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task).clone();
    match task.state() {
        State::Done => {
            return Err(tx.closed(task));
        }
        State::Doing => {
            return restart_task(tx, env, (id, &line), opts);
        }
        State::Todo => {}
    }
    let human = env.actor.is_human();
    let start = || tx.step(task, Verb::Start, After::None);
    refuse_blocked(tx, (id, task), start, human)?;
    let claimed = with_claim(&line, env);
    tx.set_line(id, claimed, Path::Action);
    let by = Some(env.actor.name()).filter(|n| !n.is_empty());
    tx.did(name.of(Of::Started(by.map(str::to_owned))));
    Ok(())
}

/// Starts a task that is underway: a no-op on the actor's own claim,
/// otherwise a takeover.
fn restart_task(
    tx: &mut Tx,
    env: &Env<'_>,
    (id, line): (TaskId, &Line),
    opts: ClaimOpts,
) -> Result<()> {
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    let snap = tx.snapshot();
    let Some(holder) = held_by_other(snap, &env.actor, task) else {
        tx.pass(id, (Pass::Underway, None), false);
        return Ok(());
    };
    let holder = Holder::from(holder);
    check_task_claim(snap, &env.actor, task, &name.typed, opts)?;
    let human = env.actor.is_human();
    let start = || tx.step(task, Verb::Start, After::None);
    refuse_blocked(tx, (id, task), start, human)?;
    let claimed = with_claim(line, env);
    tx.set_line(id, claimed, Path::Action);
    let phrase = claim_phrase(&env.actor);
    let yours = env.actor.is_human();
    tx.note(name.of(Of::Claim(phrase, holder, yours, None)));
    tx.did_last();
    Ok(())
}

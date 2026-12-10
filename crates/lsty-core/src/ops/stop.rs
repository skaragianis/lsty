//! `stop`: take underway tasks back to todo.

use super::{
    claim::{ClaimMode, Guard},
    env::Env,
    lifecycle::{ClaimOpts, emptied, hollowed},
    refs::Target,
    result::{Outcome, Pass},
    run::run,
    staged::Path,
    tokens::is_claim_tag,
    tx::{Tx, gone},
};
use crate::{
    errs::Result,
    list::{State, TaskId},
    todotxt::anchored,
};

/// Removes `started:`, `owner:` and `ended:` from each underway target.
/// There is no blocked check.
///
/// # Errors
///
/// `claimed` for an agent on another actor's claim without `takeover`,
/// and `wrong_state` when the task would be left without a description.
pub fn stop(
    env: &Env<'_>,
    targets: &[Target],
    opts: ClaimOpts,
) -> Result<Outcome> {
    run(env, "stop", false, |tx| {
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Ends,
            opts,
        };
        tx.each_guarded(targets, guard, |tx, id| stop_task(tx, env, id))
    })
}

fn stop_task(tx: &mut Tx, env: &Env<'_>, id: TaskId) -> Result<()> {
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    let (state, line) = (task.state(), tx.snapshot().line(task).clone());
    if state != State::Doing {
        tx.pass(id, Pass::NotUnderway, "");
        return Ok(());
    }
    let stopped = anchored(&line.parts(), env.clock.today_stamp(), |l| {
        l.cut(is_claim_tag)
    });
    if hollowed(&line, &stopped) {
        return Err(emptied(tx, id));
    }
    tx.set(id, stopped.raw(), Path::Action);
    tx.did(name.then(" stopped"));
    Ok(())
}

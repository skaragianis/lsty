//! `stop`: take underway tasks back to todo.

use super::{
    Pass,
    claim::{ClaimMode, Guard},
    env::Env,
    lifecycle::ClaimOpts,
    refs::Target,
    result::Outcome,
    run::run,
    staged::Path,
    tokens::is_claim_tag,
    tx::{Tx, gone},
};
use crate::{
    errs::{Fixed, Of, Result},
    list::{State, TaskId},
    todotxt::anchored_cut,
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
            mode: ClaimMode::Guarded,
            given: opts.into(),
        };
        tx.each_guarded(targets, guard, |tx, id| stop_task(tx, env, id))
    })
}

fn stop_task(tx: &mut Tx, env: &Env<'_>, id: TaskId) -> Result<()> {
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task);
    let today = env.clock.today_stamp();
    let doing = (task.state() == State::Doing).then_some(line);
    let Some(stopped) =
        doing.and_then(|l| anchored_cut(l, today, is_claim_tag))
    else {
        tx.pass(id, (Pass::NotUnderway, None), false);
        return Ok(());
    };
    tx.set_line(id, stopped, Path::Action);
    tx.did(name.of(Of::Fixed(Fixed::Stopped)));
    Ok(())
}

//! `del`: blank tasks, keeping every line number.

use std::borrow::Cow;

use super::{
    claim::{ClaimMode, Guard},
    env::Env,
    lifecycle::ClaimOpts,
    refs::Target,
    result::Outcome,
    run::run,
};
use crate::errs::{Fixed, Of, Result};

/// Blanks each target; a line of only spaces and tabs is emptied. An
/// agent that does not hold a task needs `takeover` to delete it.
/// Dependents of a deleted id stop waiting for it in the same write.
///
/// # Errors
///
/// `no_task` for a line that is not there, `wrong_state` for a task of
/// the done file (it is reopened first; one that reopening would empty
/// is deleted here), `claimed` for a task another agent holds.
pub fn del(
    env: &Env<'_>,
    targets: &[Target],
    opts: ClaimOpts,
) -> Result<Outcome> {
    run(env, "del", true, |tx| {
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Guarded,
            given: opts.into(),
        };
        for target in targets {
            tx.clear_spaces(target);
        }
        let mut targets = Cow::Borrowed(targets);
        for at in 0..targets.len() {
            if tx.names_emptied(&targets[at]) {
                targets.to_mut()[at].archived = true;
            }
        }
        tx.each_guarded(&targets, guard, |tx, id| {
            let held = tx.id_text(id).unwrap_or_default();
            let name = tx.name(id);
            tx.blank(id);
            tx.say_lost(&held, name.of(Of::Fixed(Fixed::Deleted)));
            Ok(())
        })
    })
}

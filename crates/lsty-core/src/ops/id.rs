//! `id`: give a task an id, chosen or random.

use super::{
    env::Env,
    idrules::refuse_agent_id,
    ids::Taken,
    refs::{Target, invalid_id},
    result::Outcome,
    run::run,
    staged::{LineRef, Path},
    tokens::first_of_key,
    tx::{Tx, gone},
};
use crate::{
    errs::{Code, Error, Msg, Result, lossy},
    list::TaskId,
    todotxt::{Id, Line},
};

/// Gives each target an id: the one chosen, or else a random one. A
/// task that has an id keeps it.
///
/// # Errors
///
/// `invalid_value` for a chosen id that is not one or that an agent
/// chose for a task without one, `wrong_state` for one that differs
/// from the task's id, a usage error for one chosen for several tasks,
/// and what the rules refuse.
pub fn id(
    env: &Env<'_>,
    targets: &[Target],
    chosen: Option<&str>,
) -> Result<Outcome> {
    check_chosen(chosen, targets.len())?;
    run(env, "id", false, |tx| give_ids(tx, env, targets, chosen))
}

pub(super) fn check_chosen(chosen: Option<&str>, count: usize) -> Result<()> {
    let Some(chosen) = chosen else {
        return Ok(());
    };
    if !Id::is_valid(chosen) {
        return Err(invalid_id(chosen));
    }
    if count != 1 {
        return Err(Error::new(Code::Usage, "a chosen id takes one task"));
    }
    Ok(())
}

fn give_ids(
    tx: &mut Tx,
    env: &Env<'_>,
    targets: &[Target],
    chosen: Option<&str>,
) -> Result<()> {
    let mut taken = Taken::new(tx.edited_ids());
    tx.each_edit(targets, &env.actor, |tx, task| {
        give_id(tx, env, task, chosen, &mut taken)
    })
}

fn give_id(
    tx: &mut Tx,
    env: &Env<'_>,
    task: TaskId,
    chosen: Option<&str>,
    taken: &mut Taken,
) -> Result<()> {
    if let Some(have) = tx.usable_id(task) {
        keep_id(tx, task, &have, chosen)?;
        let have = lossy(&have);
        tx.say(tx.name(task).then(format!(" is id:{have} (unchanged)")));
        return Ok(());
    }
    let id = chosen_or_drawn(tx, env, chosen, taken)?;
    put_id(tx, task, &id)
}

/// The id for a task that has none: `chosen`, which an agent may not
/// give, or else a random one.
pub(super) fn chosen_or_drawn(
    tx: &Tx,
    env: &Env<'_>,
    chosen: Option<&str>,
    taken: &mut Taken,
) -> Result<String> {
    refuse_agent_id(&env.actor, chosen.is_some())?;
    Ok(match chosen {
        Some(chosen) => chosen.to_owned(),
        None => taken.draw(tx.snapshot(), env.ids)?.to_string(),
    })
}

/// Puts `id:ID` on the task and says so.
pub(super) fn put_id(tx: &mut Tx, task: TaskId, id: &str) -> Result<()> {
    let line = tx.current(task).ok_or_else(gone)?;
    let was = line.tags().id.map(<[u8]>::to_vec);
    let line = with_id(tx, task, &line, id)?;
    tx.set(task, line.raw(), Path::Action);
    tx.say(Msg::id_given(tx.name(task), id, was.as_deref()));
    Ok(())
}

/// `line` of the task with `id:ID`, in place of the id it has.
pub(super) fn with_id(
    tx: &Tx,
    task: TaskId,
    line: &Line,
    id: &str,
) -> Result<Line> {
    let token = format!("id:{id}");
    match first_of_key(line, b"id") {
        Some(at) => line.replace_token(at, token.as_bytes()).ok_or_else(gone),
        None => tx.append_tok(task, line, token.as_bytes()),
    }
}

/// Refuses `chosen` for a task that has the id `have`, unless it is
/// the same.
pub(super) fn keep_id(
    tx: &Tx,
    task: TaskId,
    have: &[u8],
    chosen: Option<&str>,
) -> Result<()> {
    match (tx.task(task), chosen) {
        (Some(found), Some(c)) if c.as_bytes() != have => {
            let at = LineRef {
                source: found.source(),
                index: found.nr().index(),
            };
            Err(tx.id_kept_error(at, have))
        }
        _ => Ok(()),
    }
}

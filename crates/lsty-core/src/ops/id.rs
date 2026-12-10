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
    tx::{Tx, closed, gone},
};
use crate::{
    errs::{Code, Error, Msg, Result, Source, lossy},
    list::TaskId,
    todotxt::Id,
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
    let archived = targets
        .iter()
        .any(|t| t.line().is_some_and(|(source, _)| source == Source::Done));
    run(env, "id", archived, |tx| give_ids(tx, env, targets, chosen))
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
    let targets: Vec<_> =
        targets.iter().map(|t| t.clone().archived()).collect();
    tx.each_edit(&targets, &env.actor, |tx, task| {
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
    // An archived task is closed: its id is checked, or a twin's changed,
    // but one it lacks would be written into it.
    let Some(have) = tx.id_bytes(task) else {
        let found = tx.task(task).ok_or_else(gone)?;
        if found.source() == Source::Done {
            let said = (tx.name(task), tx.given(task));
            return Err(closed(tx.snapshot(), found, (said.0, &said.1)));
        }
        let id = chosen_or_drawn(tx, env, chosen, taken)?;
        return put_id(tx, task, &id);
    };
    if keep_id(tx, task, &have, chosen)?
        && chosen.is_none_or(|c| c.as_bytes() != have)
    {
        let id = chosen_or_drawn(tx, env, chosen, taken)?;
        return put_id(tx, task, &id);
    }
    let have = lossy(&have);
    tx.say(tx.name(task).then(format!(" is id:{have} (unchanged)")));
    Ok(())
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

/// Gives the task `id:ID`, in place of the one it has, and says so.
pub(super) fn put_id(tx: &mut Tx, task: TaskId, id: &str) -> Result<()> {
    let line = tx.current(task).ok_or_else(gone)?;
    let token = format!("id:{id}");
    let line = match first_of_key(&line, b"id") {
        Some(at) => {
            line.replace_token(at, token.as_bytes()).ok_or_else(gone)?
        }
        None => tx.append_tok(task, &line, token.as_bytes())?,
    };
    tx.set(task, line.raw(), Path::Action);
    tx.say(Msg::id_given(tx.name(task), id));
    Ok(())
}

/// Refuses `chosen` for a task that has the id `have`, unless it is
/// the same or the id is a twin's, which a text edit may change too. Says
/// whether it is a twin's.
pub(super) fn keep_id(
    tx: &Tx,
    task: TaskId,
    have: &[u8],
    chosen: Option<&str>,
) -> Result<bool> {
    match (tx.task(task), chosen) {
        (Some(found), _) if tx.twinned(found) => Ok(true),
        (Some(found), Some(c)) if c.as_bytes() != have => {
            let at = LineRef {
                source: found.source(),
                index: found.nr().index(),
            };
            Err(tx.id_kept_error(at, have))
        }
        _ => Ok(false),
    }
}

//! `id`: give a task an id, chosen or random.

use super::{
    env::Env,
    idrules::refuse_agent_id,
    ids::Taken,
    refs::{Target, invalid_id},
    result::Outcome,
    run::run,
    staged::Path,
    tokens::first_of_key,
    tx::{Tx, gone},
};
use crate::{
    errs::{Code, Error, Msg, Result, Source, lossy},
    list::TaskId,
    todotxt::{Id, Line, Stamp, anchored},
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
    let chosen = check_chosen(chosen, targets.len())?;
    let archived = targets
        .iter()
        .any(|t| t.line().is_some_and(|(source, _)| source == Source::Done));
    run(env, "id", archived, |tx| {
        give_ids(tx, env, targets, chosen.as_ref())
    })
}

/// The id `chosen` names, for `count` tasks.
pub(super) fn check_chosen(
    chosen: Option<&str>,
    count: usize,
) -> Result<Option<Id>> {
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    let id = Id::new(chosen).ok_or_else(|| invalid_id(chosen))?;
    if count != 1 {
        return Err(Error::new(Code::Usage, "a chosen id takes one task"));
    }
    Ok(Some(id))
}

fn give_ids(
    tx: &mut Tx,
    env: &Env<'_>,
    targets: &[Target],
    chosen: Option<&Id>,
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
    chosen: Option<&Id>,
    taken: &mut Taken,
) -> Result<()> {
    // An archived task is closed: its id is checked, or a twin's changed,
    // but one it lacks would be written into it.
    let Some(have) = tx.id_bytes(task) else {
        let found = tx.task(task).ok_or_else(gone)?;
        if found.source() == Source::Done {
            return Err(tx.closed(found));
        }
        let id = chosen_or_drawn(tx, env, chosen, taken)?;
        return put_id(tx, env, task, &id);
    };
    if keep_id(tx, task, &have, chosen)?
        && chosen.is_none_or(|c| c.as_str().as_bytes() != have)
    {
        let id = chosen_or_drawn(tx, env, chosen, taken)?;
        return put_id(tx, env, task, &id);
    }
    let have = lossy(&have);
    tx.say(tx.name(task).then(format!(" is id:{have} (unchanged)")));
    Ok(())
}

/// An id for a task that has none, and who worded it.
pub(super) enum NewId {
    /// Typed by the person, as a tag is.
    Chosen(Id),
    /// Drawn by lsty.
    Drawn(Id),
}

impl NewId {
    pub(super) const fn id(&self) -> &Id {
        let (Self::Chosen(id) | Self::Drawn(id)) = self;
        id
    }
}

/// The id for a task that has none: `chosen`, which an agent may not
/// give, or else a random one.
pub(super) fn chosen_or_drawn(
    tx: &Tx,
    env: &Env<'_>,
    chosen: Option<&Id>,
    taken: &mut Taken,
) -> Result<NewId> {
    refuse_agent_id(&env.actor, chosen.is_some())?;
    Ok(match chosen {
        Some(chosen) => NewId::Chosen(chosen.clone()),
        None => NewId::Drawn(taken.draw(tx.snapshot(), env.ids)?),
    })
}

/// Gives the task `id:ID`, in place of the one it has, and says so. A
/// drawn id that leaves the text starting like a stamp puts today's
/// creation date in front; a chosen one is refused there, as a tag is.
pub(super) fn put_id(
    tx: &mut Tx,
    env: &Env<'_>,
    task: TaskId,
    id: &NewId,
) -> Result<()> {
    let line = tx.current(task).ok_or_else(gone)?;
    let token = || format!("id:{}", id.id());
    let line = match (first_of_key(&line, b"id"), id) {
        (Some(at), _) => line
            .replace_token(at, token().as_bytes())
            .ok_or_else(gone)?,
        (None, NewId::Chosen(_)) => {
            tx.append_tok(task, &line, token().as_bytes())?
        }
        (None, NewId::Drawn(id)) => {
            with_drawn_id(&line, id, env.clock.today_stamp())
        }
    };
    tx.set(task, line.raw(), Path::Action);
    tx.say(Msg::id_given(tx.name(task), id.id()));
    Ok(())
}

/// `line` with the drawn `id` appended. A text that then starts like a
/// stamp gets `today` as its creation date in front.
pub(super) fn with_drawn_id(line: &Line, id: &Id, today: Stamp) -> Line {
    let token = format!("id:{id}");
    anchored(&line.parts(), today, |l| l.with_token(token.as_bytes()))
}

/// Refuses `chosen` for a task that has the id `have`, unless it is
/// the same.
pub(super) fn keep_chosen(
    tx: &Tx,
    task: TaskId,
    have: &[u8],
    chosen: Option<&Id>,
) -> Result<()> {
    match (tx.task(task), chosen) {
        (Some(found), Some(c)) if c.as_str().as_bytes() != have => {
            Err(tx.id_kept_error(found.line_ref(), have))
        }
        _ => Ok(()),
    }
}

/// Refuses `chosen` for a task that has the id `have`, unless it is
/// the same or the id is a twin's, which a text edit may change too. Says
/// whether it is a twin's.
pub(super) fn keep_id(
    tx: &Tx,
    task: TaskId,
    have: &[u8],
    chosen: Option<&Id>,
) -> Result<bool> {
    if tx.task(task).is_some_and(|found| tx.twinned(found)) {
        return Ok(true);
    }
    keep_chosen(tx, task, have, chosen).map(|()| false)
}

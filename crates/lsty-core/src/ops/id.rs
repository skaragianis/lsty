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
    errs::{
        Code, Error, Msg, Name, Of, Refusal, Result, Source, Staged, lossy,
    },
    list::{FoundId, Task, TaskId},
    todotxt::{Id, Line, Stamp, anchored_line},
};

/// Gives each target an id: the one chosen, or else a random one. A
/// task keeps an id that finds it; one that does not (an id lsty may not
/// write, or one another line carries) is replaced, by one drawn from it
/// when none is chosen; each `dep:` that found it follows it to the new
/// one.
///
/// # Errors
///
/// `invalid_value` for a chosen id that is not one or that an agent
/// chose, `wrong_state` for one that differs from an id that finds its
/// task, `id_taken` for one another line carries, a usage error for one
/// chosen for several tasks, and what the rules refuse.
pub fn id(
    env: &Env<'_>,
    targets: &[Target],
    chosen: Option<&str>,
) -> Result<Outcome> {
    let chosen = check_chosen(chosen, targets.len())?;
    // A done target, or a repair a done task waits on, writes done.txt.
    run(env, "id", true, |tx| {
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
        return Err(Error::new(Code::Usage, Refusal::OneTaskId));
    }
    Ok(Some(id))
}

fn give_ids(
    tx: &mut Tx,
    env: &Env<'_>,
    targets: &[Target],
    chosen: Option<&Id>,
) -> Result<()> {
    let mut taken = Taken::new([]);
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
    let Some(have) = tx.id_text(task) else {
        let found = tx.task(task).ok_or_else(gone)?;
        if found.source() == Source::Done {
            return Err(tx.closed(found));
        }
        let id = chosen_or_drawn(tx, env, chosen, taken)?;
        return put_id(tx, env, task, &id);
    };
    // Only `lsty id` replaces an id lsty may not write.
    if Id::is_valid(&have) && !keep_id(tx, task, &have, chosen)? {
        tx.say(tx.name(task).of(Of::IsId(lossy(&have), true)));
        return Ok(());
    }
    let id = renewal(tx, env, task, Pick { chosen, taken })?;
    replace_id(tx, task, &have, &id)
}

/// The id for a task that has none or whose id does not find it. A `dep:`
/// finds the first line of an id, the todo file first. That line draws its
/// new id from the old one, which a retry of a write stopped between the
/// files draws again wherever the line has moved; any other line draws as
/// one without an id does.
fn renewal(
    tx: &Tx,
    env: &Env<'_>,
    task: TaskId,
    pick: Pick<'_>,
) -> Result<NewId> {
    let Pick { chosen, taken } = pick;
    let have = tx.id_text(task);
    if let (Some(have), Some(chosen)) = (&have, chosen)
        && chosen.as_str().as_bytes() == have
    {
        // The same id as the line has stages nothing for the rules to see.
        tx.refuse_taken(task, have)?;
    }
    match have {
        Some(have) if leads(tx, task, &have) => {
            chosen_or(env, chosen, || taken.draw_seeded(tx.snapshot(), &have))
        }
        _ => chosen_or_drawn(tx, env, chosen, taken),
    }
}

/// How a new id is picked: the one chosen, if any, else drawn among the
/// ids not yet `taken`.
pub(super) struct Pick<'a> {
    pub(super) chosen: Option<&'a Id>,
    pub(super) taken: &'a mut Taken,
}

/// Gives `task` an id unless one finds it: a line whose id does not find
/// it is renewed as `lsty id` renews it, and one without gets a new one.
/// `pick.taken` holds the ids other lines of the call carry or were given.
/// The id given, if any.
pub(super) fn own_id(
    tx: &mut Tx,
    env: &Env<'_>,
    task: TaskId,
    pick: Pick<'_>,
) -> Result<Option<Id>> {
    let found = tx.task(task).ok_or_else(gone)?;
    if tx.snapshot().found_text(found).is_some() {
        return Ok(None);
    }
    let id = renewal(tx, env, task, pick)?;
    put_id(tx, env, task, &id)?;
    Ok(Some(id.id().clone()))
}

/// Whether a `dep:` on `have` waits for `task`.
fn leads(tx: &Tx, task: TaskId, have: &[u8]) -> bool {
    let first = tx.snapshot().first_with(have);
    first.is_some_and(|t| t.task_id() == task)
}

/// Puts `id` in place of `have`, the id of `task`, one that does not find
/// it, and says so; each `dep:` that found the task follows it.
fn replace_id(
    tx: &mut Tx,
    task: TaskId,
    have: &[u8],
    id: &NewId,
) -> Result<()> {
    if !leads(tx, task, have) {
        let said = renew_id(tx, task, have, id)?;
        tx.say(said);
        return Ok(());
    }
    followers_first(tx, task)?;
    let said = renew_id(tx, task, have, id)?;
    tx.say_renamed(have, id.found(), said);
    Ok(())
}

/// Writes first the other file, when a task there waits for `task`:
/// written last, the line still has its old id when the write stops
/// between the files, and a retry finishes it. Refuses a call whose lines
/// would need each file first.
fn followers_first(tx: &mut Tx, task: TaskId) -> Result<()> {
    let snap = tx.snapshot();
    let found = snap.task(task).ok_or_else(gone)?;
    let other = found.source().pick(Source::Done, Source::Todo);
    let waits = |t: &Task| snap.waits(t).contains(&task);
    if !snap.in_source(other).iter().any(waits) {
        return Ok(());
    }
    if tx.dest.is_some_and(|d| d != other) {
        return Err(Error::new(Code::Usage, Refusal::IdsOneFileAtATime));
    }
    tx.dest = Some(other);
    Ok(())
}

/// Puts `id` in place of `was`, the id of the task, one that does not
/// find it, and gives what to say: of the line, named without its id, as a
/// message about the id names it.
fn renew_id(tx: &mut Tx, task: TaskId, was: &[u8], id: &NewId) -> Result<Msg> {
    let line = tx.current(task).ok_or_else(gone)?;
    let at = first_of_key(&line, b"id").ok_or_else(gone)?;
    let token = format!("id:{}", id.id());
    let new = line.replace_token(at, token.as_bytes()).ok_or_else(gone)?;
    tx.set_line_filed(task, new, Path::Action);
    let line = Name {
        id: None,
        staged: Staged::No,
        ..tx.name(task)
    };
    Ok(line.of(Of::IsNowId(id.id().to_string(), lossy(was))))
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

    /// The id as one that finds its line: it is chosen or drawn where no
    /// line has it.
    pub(super) fn found(&self) -> FoundId {
        FoundId::new(self.id().clone())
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
    chosen_or(env, chosen, || taken.draw(tx.snapshot(), env.ids))
}

/// `chosen`, which an agent may not give, or else the id `draw` gives.
fn chosen_or(
    env: &Env<'_>,
    chosen: Option<&Id>,
    draw: impl FnOnce() -> Result<Id>,
) -> Result<NewId> {
    refuse_agent_id(&env.actor, chosen.is_some())?;
    Ok(match chosen {
        Some(chosen) => NewId::Chosen(chosen.clone()),
        None => NewId::Drawn(draw()?),
    })
}

/// Appends `id:ID` to the task and says so; puts it in place of an id
/// that does not find the task, as `lsty id` does. One that has an id
/// that finds it is refused by the rules: a task has one id. A
/// drawn id that leaves the text starting like a stamp is put as
/// `anchored_line` puts it; a chosen one is refused there, as a tag is.
pub(super) fn put_id(
    tx: &mut Tx,
    env: &Env<'_>,
    task: TaskId,
    id: &NewId,
) -> Result<()> {
    let found = tx.task(task).ok_or_else(gone)?;
    if tx.snapshot().found_text(found).is_none()
        && let Some(have) = tx.id_text(task)
    {
        return replace_id(tx, task, &have, id);
    }
    let line = tx.current(task).ok_or_else(gone)?;
    let line = match id {
        NewId::Chosen(id) => {
            tx.append_tok(task, &line, format!("id:{id}").as_bytes())?
        }
        NewId::Drawn(id) => with_drawn_id(&line, id, env.clock.today_stamp()),
    };
    tx.set_line_filed(task, line, Path::Action);
    tx.say(tx.name(task).of(Of::IsId(id.id().to_string(), false)));
    Ok(())
}

/// `line` with the drawn `id` appended, as `anchored_line` settles it.
pub(super) fn with_drawn_id(line: &Line, id: &Id, today: Stamp) -> Line {
    anchored_line(line, today, |l| l.with_token(format!("id:{id}").as_bytes()))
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
    match (tx.task(task), chosen) {
        (Some(found), _) if tx.twinned(found) => Ok(true),
        (Some(found), Some(c)) if c.as_str().as_bytes() != have => {
            Err(tx.id_kept_error(found.line_ref(), have))
        }
        _ => Ok(false),
    }
}

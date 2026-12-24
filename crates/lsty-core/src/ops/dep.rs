//! `dep` and `undep`: make tasks wait for others, or stop.

use std::collections::HashSet;

use super::{
    claim::Guard,
    env::Env,
    id::{NewId, check_chosen, chosen_or_drawn, keep_id, put_id},
    ids::Taken,
    refs::{Target, no_task},
    result::Outcome,
    run::run,
    staged::Path,
    tx::{Picked, Tx, gone},
};
use crate::{
    errs::{Of, Result, Source, Waits},
    list::{FoundId, Snapshot, Task, TaskId, Walk},
    todotxt::{FEW, Id, anchored_line, first_of_each, scan},
};

/// Makes each waiting task wait for each prerequisite. A prerequisite
/// without an id gets one: `chosen`, or a random one.
///
/// # Errors
///
/// A usage error when `chosen` is given for several prerequisites,
/// `invalid_value` when an agent chooses one for a prerequisite without
/// an id, `wrong_state` for a prerequisite that has another id or is archived
/// without one, `cycle` for a dependency that closes a loop, and
/// whatever the rules refuse.
pub fn dep(
    env: &Env<'_>,
    waiting: &[Target],
    prereqs: &[Target],
    chosen: Option<&str>,
) -> Result<Outcome> {
    let chosen = check_chosen(chosen, prereqs.len())?;
    run(env, "dep", false, |tx| {
        let pres = prerequisites(tx, prereqs)?;
        no_loop(tx, waiting, &pres, env.actor.is_human())?;
        let mut ids = None;
        tx.each_edit(waiting, &env.actor, |tx, task| {
            if ids.is_none() {
                ids = Some(prerequisite_ids(tx, env, &pres, chosen.as_ref())?);
            }
            let ids = ids.as_deref().unwrap_or_default();
            add_deps(tx, task, &pres, ids)
        })
    })
}

/// Refuses to make a waiting task wait for a prerequisite that is it or
/// waits for it, before any link reads an id: no new id lifts it, and a
/// link it holds already is no less a loop. Its tasks are named for the
/// `human` or the agent who acts.
fn no_loop(
    tx: &mut Tx,
    waiting: &[Target],
    pres: &[TaskId],
    human: bool,
) -> Result<()> {
    // The links are not in the list yet: a loop closes through a task only
    // when a prerequisite is it or leads to it. Of loops as short, the one
    // through open prerequisites is named: they start the walk.
    let open = |&p: &TaskId| tx.snap.task(p).is_some_and(Task::is_open);
    let starts = pres.iter().copied().filter(open);
    let starts = starts.chain(pres.iter().copied().filter(|p| !open(p)));
    let mut leads = Walk::new(starts, Snapshot::waits);
    for target in waiting {
        let Ok(Picked::Task(task)) = tx.target(target) else {
            continue;
        };
        if let Some(path) = leads.loop_to(&tx.snap, task, |_| true) {
            drop(leads); // not held while the message is built
            return Err(tx.cycle_error(&tx.snap, &path, human));
        }
    }
    Ok(())
}

/// The tasks the prerequisite targets name, once each. A prerequisite
/// may be in the done file.
fn prerequisites(tx: &mut Tx, targets: &[Target]) -> Result<Vec<TaskId>> {
    let mut out = Vec::new();
    for target in targets {
        let target = target.clone().archived();
        match tx.target(&target)? {
            Picked::Gone(_) => return Err(no_task(&target)),
            Picked::Task(id) => out.push(id),
        }
    }
    first_of_each(&mut out);
    Ok(out)
}

fn prerequisite_ids(
    tx: &mut Tx,
    env: &Env<'_>,
    pres: &[TaskId],
    chosen: Option<&Id>,
) -> Result<Vec<FoundId>> {
    let mut taken = Taken::new([]);
    pres.iter()
        .map(|&pre| prerequisite_id(tx, env, pre, chosen, &mut taken))
        .collect()
}

/// The id a prerequisite has, or gets.
fn prerequisite_id(
    tx: &mut Tx,
    env: &Env<'_>,
    pre: TaskId,
    chosen: Option<&Id>,
    taken: &mut Taken,
) -> Result<FoundId> {
    let task = tx.task(pre).ok_or_else(gone)?;
    if let Some(have) = tx.id_text(pre) {
        keep_id(tx, pre, &have, chosen)?;
    }
    if let Some(found) = tx.link_id(pre)? {
        return Ok(found);
    }
    if task.source() == Source::Done {
        return Err(tx.closed(task));
    }
    let id = chosen_or_drawn(tx, env, chosen, taken)?;
    give_id(tx, env, pre, &id)?;
    Ok(id.found())
}

/// Appends `id:` to a prerequisite, as a metadata edit on it.
pub(super) fn give_id(
    tx: &mut Tx,
    env: &Env<'_>,
    pre: TaskId,
    id: &NewId,
) -> Result<()> {
    tx.guarded(Guard::edit(&env.actor), pre, |tx| {
        put_id(tx, env, pre, id)?;
        tx.did_last();
        let line_ref = tx.line_ref(pre)?;
        tx.side.push(line_ref);
        Ok(())
    })
}

fn add_deps(
    tx: &mut Tx,
    task: TaskId,
    pres: &[TaskId],
    ids: &[FoundId],
) -> Result<()> {
    let line = tx.current(task).ok_or_else(gone)?;
    let mut words = Vec::new();
    {
        // many links: the line's deps in a set, dropped with this block
        let many: Option<HashSet<&[u8]>> =
            (ids.len() > FEW).then(|| line.deps().collect());
        let has = |id: &[u8]| {
            many.as_ref()
                .map_or_else(|| scan(line.deps(), id), |m| m.contains(id))
        };
        for (&pre, id) in pres.iter().zip(ids) {
            let (name, prereq) = (tx.name(task), tx.name(pre));
            if has(id.bytes()) {
                tx.say(name.of(Of::Waits(Waits::Already, vec![prereq], None)));
            } else {
                push_word(&mut words, &id.dep_word());
                tx.did(name.of(Of::Waits(Waits::Now, vec![prereq], None)));
            }
        }
    }
    let line = tx.append_tok(task, &line, &words)?;
    tx.set_line(task, line, Path::Action);
    Ok(())
}

/// Appends `word` to `words`, a space between.
fn push_word(words: &mut Vec<u8>, word: &str) {
    if !words.is_empty() {
        words.push(b' ');
    }
    words.extend_from_slice(word.as_bytes());
}

/// Makes `task` wait for the task whose id is `id`, as a side effect of
/// the operation. A task that waits already is left alone.
pub(super) fn wait_for(
    tx: &mut Tx,
    env: &Env<'_>,
    task: TaskId,
    id: &FoundId,
) -> Result<()> {
    tx.guarded(Guard::edit(&env.actor), task, |tx| {
        let line = tx.current(task).ok_or_else(gone)?;
        if !line.tags().deps.contains(&id.bytes()) {
            // The person named no word of it: see `anchored_line`.
            let dep = id.dep_word().into_bytes();
            let line = anchored_line(&line, env.clock.today_stamp(), |l| {
                l.with_token(&dep)
            });
            tx.set_line(task, line, Path::Action);
            let line_ref = tx.line_ref(task)?;
            tx.side.push(line_ref);
        }
        Ok(())
    })
}

/// Stops each waiting task waiting for each prerequisite.
///
/// # Errors
///
/// `no_task` for a prerequisite that is not there, and whatever the
/// rules refuse.
pub fn undep(
    env: &Env<'_>,
    waiting: &[Target],
    prereqs: &[Target],
) -> Result<Outcome> {
    run(env, "undep", false, |tx| {
        let pres = prerequisites(tx, prereqs)?;
        let mut ids = None;
        tx.each_edit(waiting, &env.actor, |tx, task| {
            if pres.len() <= FEW {
                return drop_few(tx, task, &pres);
            }
            if ids.is_none() {
                ids = Some(joined_ids(tx, &pres)?);
            }
            let ids = ids.as_deref().unwrap_or_default();
            drop_many(tx, task, &pres, ids)
        })
    })
}

fn drop_few(tx: &mut Tx, task: TaskId, pres: &[TaskId]) -> Result<()> {
    let mut line = tx.current(task).ok_or_else(gone)?;
    for &pre in pres {
        let (name, prereq) = (tx.name(task), tx.name(pre));
        let id = tx.named_id(pre)?.unwrap_or_default().to_vec();
        let (next, removed) = tx.remove_where(task, &line, |t| {
            t.is_tag(b"dep") && t.value == id
        })?;
        line = next;
        if removed == 0 {
            tx.say(name.of(Of::Waits(Waits::DoesNot, vec![prereq], None)));
        } else {
            let by = unwritable(id);
            tx.did(name.of(Of::Waits(Waits::NoLonger, vec![prereq], by)));
        }
    }
    tx.set_line_filed(task, line, Path::Action);
    Ok(())
}

/// `id`, when lsty may not write it: a name never has it, so the clause
/// of the `dep:` taken off says it.
fn unwritable(id: impl AsRef<[u8]> + Into<Vec<u8>>) -> Option<Vec<u8>> {
    (!Id::is_valid(&id)).then(|| id.into())
}

/// The ids the `dep:` tags on `pres` name, joined by a space, which an id
/// does not hold.
fn joined_ids(tx: &Tx, pres: &[TaskId]) -> Result<Vec<u8>> {
    let mut joined = Vec::new();
    for (at, &pre) in pres.iter().enumerate() {
        if at > 0 {
            joined.push(b' ');
        }
        joined.extend_from_slice(tx.named_id(pre)?.unwrap_or_default());
    }
    Ok(joined)
}

/// An `undep` of many: the line is read once and cut once.
fn drop_many(
    tx: &mut Tx,
    task: TaskId,
    pres: &[TaskId],
    ids: &[u8],
) -> Result<()> {
    let line = tx.current(task).ok_or_else(gone)?;
    let set: HashSet<&[u8]> = ids.split(|&b| b == b' ').collect();
    let (cut, _) = tx.remove_where(task, &line, |t| {
        t.is_tag(b"dep") && set.contains(t.value)
    })?;
    let waited: HashSet<&[u8]> = line.deps().collect();
    for (&pre, id) in pres.iter().zip(ids.split(|&b| b == b' ')) {
        let (name, prereq) = (tx.name(task), tx.name(pre));
        if waited.contains(id) {
            let by = unwritable(id);
            tx.did(name.of(Of::Waits(Waits::NoLonger, vec![prereq], by)));
        } else {
            tx.say(name.of(Of::Waits(Waits::DoesNot, vec![prereq], None)));
        }
    }
    tx.set_line_filed(task, cut, Path::Action);
    Ok(())
}

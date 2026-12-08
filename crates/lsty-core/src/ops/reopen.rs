//! `reopen`: un-complete done tasks.

use super::{
    claim::HUMAN_NAME,
    env::{Actor, Env},
    lifecycle::{ClaimOpts, emptied, hollowed, is_pri_tag, with_claim},
    refs::Target,
    restore::{finish_restore, restore_task},
    result::Outcome,
    run::run,
    staged::Path,
    tx::{Tx, gone},
};
use crate::{
    errs::{NOW_YOURS, Result, Source},
    list::{State, TaskId},
    todotxt::{Line, Parts, Priority, build, is_wontdo},
};

/// Un-completes each done target; an archived one moves back to the todo
/// file, as `restore` moves it. There is no blocked check.
///
/// # Errors
///
/// `wrong_state` for a task that would be left without a description.
pub fn reopen(
    env: &Env<'_>,
    targets: &[Target],
    opts: ClaimOpts,
) -> Result<Outcome> {
    let targets: Vec<Target> =
        targets.iter().cloned().map(Target::archived).collect();
    let stamp = env.clock.stamp();
    // The done file is locked for writing: an archived task leaves it.
    run(env, "reopen", true, |tx| {
        tx.dest = Some(Source::Todo);
        tx.each_task(&targets, |tx, id| reopen_task(tx, env, id, &stamp, opts))
    })
}

fn reopen_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    stamp: &str,
    opts: ClaimOpts,
) -> Result<()> {
    let source = tx.task(id).ok_or_else(gone)?.source();
    // A reopen that stopped half way left a copy in each file: the todo
    // copy is the task, and the done-file one goes.
    let copy = tx.copy_in(source.pick(Source::Done, Source::Todo), id);
    let id = match (source, copy) {
        (_, Some(copy)) => {
            let (todo, done) = source.pick((id, copy), (copy, id));
            finish_restore(tx, done, todo)?;
            todo
        }
        (Source::Done, None) => {
            return restore_task(tx, env, id, stamp, opts);
        }
        (Source::Todo, None) => id,
    };
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task).clone();
    if task.state() != State::Done {
        if copy.is_none() {
            tx.say(name.then(" is already open"));
        }
        return Ok(());
    }
    let (open, back) = unfinished(tx, &env.actor, (id, &line), stamp, opts)?;
    tx.set(id, open.raw(), Path::Action);
    tx.did(name.clone().then(" reopened").then(back));
    if line.tags().rec.is_some() && !line.has_wontdo() {
        tx.note(name.then(" has rec:; its next occurrence stays in the list"));
    }
    Ok(())
}

/// The line of the task `id` without its mark, taken over when the
/// options say so, and what it says about whose claim it is back to.
///
/// # Errors
///
/// `wrong_state` when nothing would be left of the line, and when removing
/// `wontdo:true` would turn a word into a stamp.
pub(super) fn unfinished(
    tx: &Tx,
    actor: &Actor,
    (id, line): (TaskId, &Line),
    stamp: &str,
    opts: ClaimOpts,
) -> Result<(Line, Vec<u8>)> {
    let open = reopened(tx, id, line)?;
    if hollowed(line, &open) {
        return Err(emptied(tx, id));
    }
    let back = back_to(actor, line, opts);
    if !opts.takeover {
        return Ok((open, back));
    }
    Ok((with_claim(tx, id, &open, actor, stamp)?, back))
}

/// What a reopened task says about whose claim it is back to.
fn back_to(actor: &Actor, line: &Line, opts: ClaimOpts) -> Vec<u8> {
    let tags = line.tags();
    match tags.owner {
        _ if opts.takeover => NOW_YOURS.as_bytes().to_vec(),
        _ if !tags.underway => Vec::new(),
        Some(owner) => [b"; back to ", owner].concat(),
        None if actor.is_human() => b"; yours again".to_vec(),
        None => [b"; back to ", HUMAN_NAME].concat(),
    }
}

/// `line` without its mark, completion date and `wontdo:true`, with its
/// priority back and its `pri:` and `ended:` tags gone, and the `owner:` of a
/// decision on a task never started, which only says who decided (those kept
/// when removing them would change a stamp).
fn reopened(tx: &Tx, id: TaskId, line: &Line) -> Result<Line> {
    let open = Line::parse(build(&Parts {
        priority: restored_priority(line),
        created: line.created(),
        description: line.description(),
        ..Parts::default()
    }));
    let (open, _) = tx.remove_where(id, &open, is_wontdo)?;
    let decided = line.has_wontdo() && !line.tags().underway;
    let cut = tx.remove_where(id, &open, |t| {
        is_pri_tag(t) || t.is_tag(b"ended") || (decided && t.is_tag(b"owner"))
    });
    Ok(cut.map_or(open, |(bare, _)| bare))
}

/// The `(X)` field, or else the first valid `pri:`.
pub(super) fn restored_priority(line: &Line) -> Option<Priority> {
    line.priority().or_else(|| {
        line.tokens()
            .filter(is_pri_tag)
            .find_map(|t| match t.value {
                [letter] => Priority::new(*letter),
                _ => None,
            })
    })
}

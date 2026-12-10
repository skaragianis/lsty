//! `reopen`: un-complete done tasks.

use super::{
    claim::HUMAN_NAME,
    env::{Actor, Env},
    lifecycle::{ClaimOpts, emptied, hollowed, read_as_done, with_claim},
    refs::Target,
    restore::{finish_restore, restore_task},
    result::Outcome,
    run::run,
    staged::Path,
    tokens::cut_where,
    tx::{Tx, gone},
};
use crate::{
    errs::{Msg, NOW_YOURS, Result, Source},
    list::{State, TaskId},
    todotxt::{Line, is_wontdo},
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
    // The done file is locked for writing: an archived task leaves it.
    run(env, "reopen", true, |tx| {
        tx.dest = Some(Source::Todo);
        tx.each_task(&targets, |tx, id| reopen_task(tx, env, id, opts))
    })
}

fn reopen_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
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
            return restore_task(tx, env, id, opts);
        }
        (Source::Todo, None) => id,
    };
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    let rec = {
        let line = tx.snapshot().line(task);
        line.tags().rec.is_some() && !line.has_wontdo()
    };
    if task.state() != State::Done {
        if copy.is_none() {
            tx.say(name.then(" is already open"));
        }
        return Ok(());
    }
    let (open, back) = unfinished(tx, env, id, opts)?;
    tx.set(id, open.raw(), Path::Action);
    tx.did(Msg::back_to(name.clone().then(" reopened"), back));
    if rec {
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
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<(Line, Vec<u8>)> {
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task);
    let open = reopened(tx, env, id, line)?;
    if hollowed(line, &open) {
        return Err(emptied(tx, id));
    }
    claimed(tx, env, (id, line, open), opts)
}

/// `open`, the new line of the task whose line was `line`, taken over when
/// the options say so, and what it says about whose claim it is back to.
pub(super) fn claimed(
    tx: &Tx,
    env: &Env<'_>,
    (id, line, open): (TaskId, &Line, Line),
    opts: ClaimOpts,
) -> Result<(Line, Vec<u8>)> {
    let back = back_to(&env.actor, line, opts);
    if !opts.takeover {
        return Ok((open, back));
    }
    let open = with_claim(tx, id, &open, &env.actor, &env.clock.stamp())?;
    Ok((open, back))
}

/// Whether reopening `line` would leave nothing of it: the line a person
/// can only delete.
pub fn reopens_empty(line: &Line) -> bool {
    // The date a reopen may put in front of the text leaves it text,
    // whichever day it is.
    let open = line
        .reopened("2000-01-01")
        .and_then(|open| bare(line, &open));
    open.is_some_and(|open| hollowed(line, &open))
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
fn reopened(tx: &Tx, env: &Env<'_>, id: TaskId, line: &Line) -> Result<Line> {
    let today = env.clock.today().to_string();
    let open = line
        .reopened(&today)
        .ok_or_else(|| read_as_done(tx, &env.actor, (id, line)))?;
    bare(line, &open).ok_or_else(|| tx.stamp_word_refusal(id))
}

/// `open`, the line `line` reopens as, without the tags [`reopened`] takes
/// off; none when removing `wontdo:true` would turn a word into a stamp.
fn bare(line: &Line, open: &Line) -> Option<Line> {
    let (open, _) = cut_where(open, is_wontdo)?;
    let decided = line.has_wontdo() && !line.tags().underway;
    let cut = cut_where(&open, |t| {
        t.is_tag(b"pri")
            || t.is_tag(b"ended")
            || (decided && t.is_tag(b"owner"))
    });
    Some(cut.map_or(open, |(bare, _)| bare))
}

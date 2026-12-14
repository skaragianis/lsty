//! `reopen`: un-complete done tasks.

use super::{
    claim::HUMAN_NAME,
    env::{Actor, Env},
    lifecycle::{ClaimOpts, claimed, emptied},
    refs::Target,
    restore::{finish_restore, restore_task},
    result::Outcome,
    run::run,
    staged::Path,
    tokens::is_claim_tag,
    tx::{Tx, gone},
};
use crate::{
    errs::{Back, Fixed, Of, Result, Source},
    list::{State, TaskId},
    todotxt::{Line, Parts, TokenView, anchored, is_wontdo},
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
    .map(|out| out.with_new_id_hints(env))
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
    let id = match (source, &copy) {
        (_, Some((copy, key))) => {
            let (todo, done) = source.pick((id, *copy), (*copy, id));
            finish_restore(tx, done, todo, key)?;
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
            tx.say(name.of(Of::Fixed(Fixed::AlreadyOpen)));
        }
        return Ok(());
    }
    let (open, back) = unfinished(tx, env, id, opts)?;
    tx.set(id, open.raw(), Path::Action);
    tx.did(name.clone().of(Of::Reopened(None, back)));
    if rec {
        tx.note(name.of(Of::Fixed(Fixed::RecStays)));
    }
    Ok(())
}

/// The line of the task `id` without its mark, taken over when the
/// options say so, and what it says about whose claim it is back to.
///
/// # Errors
///
/// `wrong_state` when nothing would be left of the line.
pub(super) fn unfinished(
    tx: &Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<(Line, Option<Back>)> {
    let actor = &env.actor;
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task);
    if reopens_empty(line) {
        return Err(emptied(tx, id));
    }
    Ok((
        reopened_line(line, env, opts.takeover),
        back_to(actor, line, opts),
    ))
}

/// Whether reopening `line` would leave nothing of it: the line a person
/// can only delete.
pub fn reopens_empty(line: &Line) -> bool {
    let leaves = leaves(line);
    line.has_text() && line.tokens().all(|t| leaves(&t))
}

/// Whether reopening takes the token `t` of `line` off: `wontdo:true`, the
/// `pri:` and `ended:` tags, and the `owner:` of a decision on a task never
/// started, which only says who decided.
fn leaves(line: &Line) -> impl Fn(&TokenView<'_>) -> bool {
    let wontdo = line.has_wontdo();
    let decided = wontdo && !line.tags().underway;
    move |t| {
        (wontdo && is_wontdo(t))
            || t.is_tag(b"pri")
            || t.is_tag(b"ended")
            || (decided && t.is_tag(b"owner"))
    }
}

/// What a reopened task says about whose claim it is back to.
fn back_to(actor: &Actor, line: &Line, opts: ClaimOpts) -> Option<Back> {
    let tags = line.tags();
    Some(match tags.owner {
        _ if opts.takeover => Back::NowYours,
        _ if !tags.underway => return None,
        Some(owner) => Back::To(owner.to_vec()),
        None if actor.is_human() => Back::YoursAgain,
        None => Back::To(HUMAN_NAME.to_vec()),
    })
}

/// `line` without its mark, completion date and `wontdo:true`, with its
/// priority back and its `pri:` and `ended:` tags gone, and the `owner:` of a
/// decision on a task never started, and a new claim for a `takeover`. A
/// text that starts like a stamp gets today's creation date in front.
fn reopened_line(line: &Line, env: &Env<'_>, takeover: bool) -> Line {
    let parts = Parts {
        done: false,
        priority: line.restored_priority(),
        completed: None,
        ..line.parts()
    };
    let leaves = leaves(line);
    anchored(&parts, env.clock.today_stamp(), |open| {
        let open = open.cut(|t| leaves(t) || (takeover && is_claim_tag(t)));
        if takeover { claimed(&open, env) } else { open }
    })
}

//! `restore`: move tasks of the done file back to the todo file.

use super::{
    env::Env,
    lifecycle::{ClaimOpts, id_first},
    refs::Target,
    reopen::{claimed, unfinished},
    result::Outcome,
    run::run,
    tx::{Picked, Tx, gone, wrong_state},
};
use crate::{
    errs::{Msg, Name, Result, Source},
    list::{State, Task, TaskId},
    todotxt::Line,
};

/// Moves each target back to the todo file: a task of the done file is
/// reopened, as `reopen` does, and appended; its done-file line is
/// blanked. A task that is only in the todo file is left alone, and one
/// that is in both files keeps its todo copy while the done-file line is
/// blanked.
///
/// # Errors
///
/// `wrong_state` for a target that is a todo number, and for a task that
/// would be left without a description, and whatever the rules refuse.
pub fn restore(
    env: &Env<'_>,
    targets: &[Target],
    opts: ClaimOpts,
) -> Result<Outcome> {
    let targets: Vec<Target> =
        targets.iter().cloned().map(Target::archived).collect();
    run(env, "restore", true, |tx| {
        tx.dest = Some(Source::Todo);
        for target in &targets {
            need_archived(tx, target)?;
        }
        tx.each_task(&targets, |tx, id| restore_task(tx, env, id, opts))
    })
}

/// Refuses a target that names a task of the todo file by number, whose
/// way back is `reopen`.
fn need_archived(tx: &mut Tx, target: &Target) -> Result<()> {
    if !matches!(target.line(), Some((Source::Todo, _))) {
        return Ok(());
    }
    let Picked::Task(id) = tx.target(target)? else {
        return Ok(());
    };
    let task = tx.task(id).ok_or_else(gone)?;
    let said = tx.name(id).then(" is not archived");
    let hint = if task.state() == State::Done {
        format!("use lsty reopen {}", tx.given(id))
    } else {
        String::new()
    };
    Err(wrong_state(tx.snapshot(), task, task.state(), said, hint))
}

pub(super) fn restore_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<()> {
    if tx.task(id).map(Task::source) == Some(Source::Todo) {
        if let Some(left) = tx.copy_in(Source::Done, id) {
            finish_restore(tx, left, id)?;
            return Ok(());
        }
        let file = tx.file_name(Source::Todo);
        tx.say(tx.name(id).then(format!(" is already in {file}")));
        return Ok(());
    }
    if let Some(copy) = tx.copy_in(Source::Todo, id) {
        finish_restore(tx, id, copy)?;
        return Ok(());
    }
    move_back(tx, env, id, opts)
}

/// Blanks the done-file line `left`, which a crash left behind, and makes
/// the line `kept` that the operation is about, as the line `left` was
/// moved to, when `left` was.
pub(super) fn finish_restore(
    tx: &mut Tx,
    left: TaskId,
    kept: TaskId,
) -> Result<()> {
    let (old, now) = (tx.line_ref(left)?, tx.line_ref(kept)?);
    if tx.primary.iter().any(|p| p.line == old) {
        tx.retarget(old, now);
        tx.file_mut(now.source).rows_mut()[now.index].origin = Some(left);
    }
    tx.blank(left);
    if let Some(id) = tx.id_bytes(left) {
        tx.say_interrupted(&id);
    }
    Ok(())
}

fn move_back(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<()> {
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task).clone();
    // Reopened it would read as done: it comes back as it stands, where
    // `replace` can reword it.
    let still = line.reopened().is_none();
    let (open, back) = if still {
        claimed(tx, env, (id, &line, line.clone()), opts)?
    } else {
        unfinished(tx, env, (id, &line), opts)?
    };
    let (line_ref, _) = tx.send_to(Source::Todo, id, open.shared())?;
    let at = tx.written_name(line_ref)?;
    let (how, tail) = if still {
        (" is back as ", ", still done")
    } else {
        (" reopened as ", "")
    };
    tx.did(tx.name(id).then(how).and(at.clone()).then(tail).then(back));
    if still {
        tx.note(next_steps(env, &line, at));
    }
    Ok(())
}

/// The steps that reopen a task restored still done, named as its reader
/// can take them: an agent names a task by id, and one without gets it
/// first.
fn next_steps(env: &Env<'_>, line: &Line, at: Name) -> Msg {
    match at.id.clone() {
        Some(id) => {
            format!("use lsty replace id:{id}, then lsty reopen id:{id}")
                .into()
        }
        None if env.actor.is_human() => Msg::from("use lsty replace ")
            .and(at.clone())
            .then(", then lsty reopen ")
            .and(at),
        None => {
            let step = id_first(&at.cli(), line, "replace and reopen");
            format!("use lsty {step}").into()
        }
    }
}

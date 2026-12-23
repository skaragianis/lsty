//! `restore`: move tasks of the done file back to the todo file.

use super::{
    env::Env,
    lifecycle::ClaimOpts,
    moves::{Ask, Fit, Halves, Sharers},
    refs::Target,
    reopen::{reopens_to, unfinished},
    result::Outcome,
    run::run,
    tx::{Picked, Tx, gone, wrong_state},
};
use crate::{
    errs::{After, Fixed, Msg, Of, Result, Source, Verb},
    list::{State, Task, TaskId},
    todotxt::Line,
};

/// Moves each target back to the todo file: a task of the done file is
/// reopened, as `reopen` does, and appended; its done-file line is
/// blanked, over its copy there when a stopped move left one. A task of the
/// todo file is left alone, but a done one whose done-file copy is blanked.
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
        // the refusal below repeats the options too
        tx.call_on(&targets, opts.into());
        for target in &targets {
            need_archived(tx, target)?;
        }
        tx.each_task(&targets, opts.into(), |tx, id| {
            restore_task(tx, env, id, opts)
        })
    })
    .map(|out| out.with_new_id_hints(env))
}

/// Refuses a target that names a task of the todo file by number, whose
/// way back is `reopen`.
fn need_archived(tx: &mut Tx, target: &Target) -> Result<()> {
    if target.source() != Some(Source::Todo) {
        return Ok(());
    }
    let Picked::Task(id) = tx.target(target)? else {
        return Ok(());
    };
    let task = tx.task(id).ok_or_else(gone)?;
    let said = tx.name(id).of(Of::Fixed(Fixed::NotArchived));
    let hint = if task.state() == State::Done {
        tx.step(task, Verb::Reopen, After::None).into()
    } else {
        Msg::default()
    };
    Err(wrong_state(tx.snapshot(), task, task.state(), said, hint))
}

pub(super) fn restore_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<()> {
    if finish_move_back(tx, id)?.is_some() {
        return Ok(());
    }
    if tx.task(id).map(Task::source) == Some(Source::Todo) {
        let file = tx.file_of(Source::Todo);
        tx.say(tx.name(id).of(Of::AlreadyIn(file)));
        return Ok(());
    }
    move_back(tx, env, id, opts)
}

/// Finishes the move that left a half of the task `id` in each file: the
/// todo line is the task, given back, and the done-file one goes. `None`
/// when `id` has no other half (see `Tx::copy_in`).
pub(super) fn finish_move_back(
    tx: &mut Tx,
    id: TaskId,
) -> Result<Option<TaskId>> {
    let Some((half, key)) = tx.copy_in(id, None, half_of) else {
        return Ok(None);
    };
    let source = tx.task(id).ok_or_else(gone)?.source();
    let (todo, done) = source.pick((id, half), (half, id));
    finish_restore(tx, done, todo, key)?;
    Ok(Some(todo))
}

/// The first free line of the other file that is the other half of the done
/// task: the bytes it has, or for an archived one what reopening it gives,
/// whole, or else but for its claim.
pub(super) fn half_of(halves: &mut Halves, all: Sharers<'_>) -> Option<usize> {
    let (task, line) = (all.task, all.line);
    let same = |other: &Line| other.raw() == line.raw();
    if task.source() == Source::Todo {
        let ask = Ask::Bytes(line.raw());
        return halves.free_of(all.of(Source::Done, ask), same);
    }
    // Without a mark, an open line has the bytes it has.
    let bytes = all.of(Source::Todo, Ask::Bytes(line.raw()));
    let bare = (!line.is_done()).then(|| halves.free_of(bytes, same));
    let mut fits = |fit| {
        let is = |open: &Line| same(open) || reopens_to(line, open, fit);
        halves.free_of(all.of(Source::Todo, Ask::Fit(fit, task, line)), is)
    };
    let whole = bare.flatten().into_iter().chain(fits(Fit::Whole)).min();
    whole.or_else(|| fits(Fit::ButClaims))
}

/// Blanks the done-file line `left`, which a crash left behind, and makes
/// the line `kept` that the operation is about, as the line `left` was
/// moved to, when `left` was; `key` is the id that paired them.
fn finish_restore(
    tx: &mut Tx,
    left: TaskId,
    kept: TaskId,
    key: Vec<u8>,
) -> Result<()> {
    let (old, now) = (tx.line_ref(left)?, tx.line_ref(kept)?);
    if tx.is_primary(old) {
        tx.retarget(old, now);
        if let Some(row) = tx.file_mut(now.source).row_mut(now.index) {
            row.origin = Some(left);
        }
    }
    // the kept line is the step's, whatever bytes it holds
    tx.write_over([now]);
    tx.blank(left);
    tx.say_interrupted(now, key)
}

pub(super) fn move_back(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<()> {
    let (line, suffix) = unfinished(tx, env, id, opts)?;
    let line_ref = tx.send_new(Source::Todo, id, line.shared())?;
    let at = tx.written_name(line_ref)?;
    tx.did(tx.name(id).of(Of::Reopened(Some(at), suffix)));
    Ok(())
}

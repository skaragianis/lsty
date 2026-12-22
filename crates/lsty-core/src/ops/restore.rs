//! `restore`: move tasks of the done file back to the todo file.

use super::{
    env::Env,
    lifecycle::ClaimOpts,
    moves::{Ask, Fit, Sharers},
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
/// when `id` has no other half.
pub(super) fn finish_move_back(
    tx: &mut Tx,
    id: TaskId,
) -> Result<Option<TaskId>> {
    let task = tx.task(id).ok_or_else(gone)?;
    if !task.shares_id() {
        return Ok(None);
    }
    let source = task.source();
    let half =
        tx.copy_in(source.pick(Source::Done, Source::Todo), id, half_of);
    let Some((half, key)) = half else {
        return Ok(None);
    };
    let (todo, done) = source.pick((id, half), (half, id));
    finish_restore(tx, done, todo, key)?;
    Ok(Some(todo))
}

/// The first free line of the other file that is the other half of the task:
/// whole, or else but for its claim.
fn half_of(tx: &mut Tx, all: Sharers<'_>) -> Option<usize> {
    let (task, line) = (all.task, all.line);
    let source = task.source();
    let there = source.pick(Source::Done, Source::Todo);
    let same = |other: &Line| other.raw() == line.raw();
    if source == Source::Todo {
        // A done line is the half of no other one.
        let open = task.state() != State::Done;
        let Some(done) = open.then(|| done_of(tx, all)).flatten() else {
            // Only the bytes it has tell then.
            let ask = Ask::Bytes(line.raw());
            return tx.free_of(all.of(there, ask), same);
        };
        let id = all.snap.sharer(done)?.0.task_id();
        if !tx.paired.contains(&id) {
            return Some(done);
        }
    }
    [Fit::Whole, Fit::ButClaims].into_iter().find_map(|fit| {
        let is = |other: &Line| {
            let (done, open) = source.pick((other, line), (line, other));
            same(other) || reopens_to(done, open, fit)
        };
        tx.free_of(all.of(there, Ask::Fit(fit, task, line)), is)
    })
}

/// The line of the done file that has the open line of the task as its
/// half, and has it better than the others: where the same task was done
/// more than once, nothing tells which of its lines the move left. Nor does
/// a done line that fits but for its claim, when another open line fits it
/// whole.
fn done_of(tx: &mut Tx, all: Sharers<'_>) -> Option<usize> {
    let mut dones = |fit| {
        let is = |done: &Line| reopens_to(done, all.line, fit);
        let ask = Ask::Fit(fit, all.task, all.line);
        tx.two_of(all.of(Source::Done, ask), is)
    };
    let [whole, more] = dones(Fit::Whole);
    if whole.is_some() {
        return whole.filter(|_| more.is_none());
    }
    let [Some(found), None] = dones(Fit::ButClaims) else {
        return None;
    };
    let (task, done) = all.snap.sharer(found)?;
    let is = |open: &Line| reopens_to(done, open, Fit::Whole);
    let ask = Ask::Fit(Fit::Whole, task, done);
    let [other, _] = tx.two_of(all.of(Source::Todo, ask), is);
    other.is_none().then_some(found)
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
    if tx.primary.iter().any(|p| p.line == old) {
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

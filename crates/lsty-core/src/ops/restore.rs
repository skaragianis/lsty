//! `restore`: move tasks of the done file back to the todo file.

use super::{
    env::Env,
    lifecycle::ClaimOpts,
    moves::Fit,
    refs::Target,
    reopen::{kept, reopens_to, unfinished},
    result::Outcome,
    run::run,
    tx::{Picked, Tx, gone, wrong_state},
};
use crate::{
    errs::{After, Fixed, Msg, Of, Result, Source, Verb},
    list::{Snapshot, State, Task, TaskId},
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
    if !matches!(target.line(), Some((Source::Todo, _))) {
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
    let half = match source {
        Source::Done => tx.copy_in(Source::Todo, id, |done, open| {
            reopens_to(done, open, Fit::ButClaims)
        }),
        Source::Todo => {
            let told = is_half(tx.snapshot(), task);
            tx.copy_in(Source::Done, id, |open, done| {
                told.then(|| reopens_to(done, open, Fit::ButClaims))
                    .flatten()
            })
        }
    };
    let Some((half, key)) = half else {
        return Ok(None);
    };
    let (todo, done) = source.pick((id, half), (half, id));
    finish_restore(tx, done, todo, key)?;
    Ok(Some(todo))
}

/// Whether one line of the done file has the open line `open` as its half,
/// and has it better than the others: where the same task was done more
/// than once, nothing tells which of its lines the move left. Nor does a
/// done line that fits but for its claim, when another open line fits it
/// whole.
fn is_half(snap: &Snapshot, open: &Task) -> bool {
    let same = snap.tasks_with_id(snap.id_text(open).unwrap_or_default());
    let open = snap.line(open);
    // The done lines are the last of the id: the open ones are not walked.
    let of_done = |t: &&Task| t.source() == Source::Done;
    let (mut whole, mut but_claims, mut near) = (0, 0, None);
    for done in same.clone().rev().take_while(of_done) {
        let done = snap.line(done);
        // Beside two that fit but for their claims only a whole one tells.
        let least = if but_claims < 2 {
            Fit::ButClaims
        } else {
            Fit::Whole
        };
        match reopens_to(done, open, least) {
            Some(Fit::Whole) => whole += 1,
            Some(Fit::ButClaims) => {
                but_claims += 1;
                near = Some(done);
            }
            None => {}
        }
    }
    let Some(done) = near.filter(|_| (whole, but_claims) == (0, 1)) else {
        return whole == 1;
    };
    // From the end, the first token of `done` that `open` has not: a line
    // with another there is no whole fit, and is compared no further.
    let kept: Vec<_> = kept(done).map(|t| t.1).collect();
    let mut from_end = kept.into_iter().rev().enumerate();
    let own = from_end.find(|&(i, text)| open.text_before(i) != Some(text));
    let may_fit = |o: &&Line| {
        own.is_none_or(|(i, text)| {
            o.text_before(i).is_none_or(|is| is == text)
        })
    };
    let others = same.take_while(|t| !of_done(t)).map(|t| snap.line(t));
    !others
        .filter(may_fit)
        .any(|o| reopens_to(done, o, Fit::Whole).is_some())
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

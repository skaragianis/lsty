//! `edit`: a task changed in an editor while no lock is held. The task
//! is picked first, followed through the editor session by its line, and
//! given the new text under the lock.

use super::{
    claim::{ClaimMode, Guard, check_task_claim},
    env::{Actor, Env},
    lifecycle::ClaimOpts,
    refs::{Target, resolve},
    result::Outcome,
    rules::edit_line,
    run::run,
    staged::Path,
    step::step_of,
    tx::{Picked, Tx, closed},
};
use crate::{
    errs::{After, Code, Error, Fixed, Msg, Name, Of, Result, Source, Verb},
    lineid::follow,
    list::{Snapshot, TaskId},
    todotxt::{BREAKS, Line, trim},
};

/// A task picked for an edit, with the lines of the todo file as they
/// were when it was picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditPlan {
    given: String,
    /// The task as read when it was picked.
    name: Name,
    index: usize,
    raw: Vec<u8>,
    before: Vec<Vec<u8>>,
}

impl EditPlan {
    /// The line of the task as it was picked: what the editor starts
    /// with.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// What is said when the editor leaves the task as it was.
    pub fn unchanged(&self) -> Msg {
        self.name.clone().of(Of::Fixed(Fixed::Unchanged))
    }

    /// Whether `data`, what the editor left, is the line as it was picked:
    /// only the line ends and the white space around them may differ. A
    /// break inside the line is part of it.
    pub fn untouched(&self, data: &[u8]) -> bool {
        joined(data) == joined(&self.raw)
    }
}

/// Resolves `target` in `snap` and applies the claim guard, so that a
/// refused edit fails before anyone types.
///
/// # Errors
///
/// `no_task`, a refused `--expect`, `wrong_state` for an archived task
/// and `claimed` for an agent on another actor's claim without
/// `takeover`.
pub fn prepare_edit(
    snap: &Snapshot,
    actor: &Actor,
    target: &Target,
    opts: ClaimOpts,
) -> Result<EditPlan> {
    let task = resolve(snap, target)?;
    let handle = target.handle();
    if task.source() == Source::Done {
        let name = snap.name(task, handle);
        let typed = target.naming(name.clone());
        let want = (Verb::Reopen, After::First);
        let hint = step_of((snap, actor), want, (typed, task), None);
        return Err(closed(snap, task, name, hint));
    }
    check_task_claim(snap, actor, task, &handle, opts)?;
    let before = snap
        .file(Source::Todo)
        .lines
        .iter()
        .map(|line| line.raw().to_vec())
        .collect();
    Ok(EditPlan {
        given: target.reference(),
        name: Name {
            place: None,
            ..snap.name(task, handle)
        },
        index: task.nr().index(),
        raw: snap.line(task).raw().to_vec(),
        before,
    })
}

/// The text of an edited file: its lines without the whitespace around
/// them, the empty ones left out, joined with single spaces. Every line
/// break ends a line, as in a paste.
pub fn joined_lines(data: &[u8]) -> Vec<u8> {
    let mut flat = Vec::with_capacity(data.len());
    for chunk in data.utf8_chunks() {
        flat.extend(chunk.valid().replace(BREAKS, "\n").bytes());
        flat.extend(chunk.invalid());
    }
    joined(&flat)
}

/// The lines of `data`, trimmed, the empty ones left out, joined with
/// single spaces.
fn joined(data: &[u8]) -> Vec<u8> {
    let lines: Vec<&[u8]> = data
        .split(|b| *b == b'\n')
        .map(trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join(&b' ')
}

/// Gives the planned task its new text, when the todo file still holds
/// the task. The text goes through the rule layer.
///
/// # Errors
///
/// `edit_conflict` when the task changed or is gone, and what the rules
/// refuse: `invalid_value`, `wrong_state` and `claimed`.
pub fn edit(
    env: &Env<'_>,
    plan: &EditPlan,
    text: &[u8],
    opts: ClaimOpts,
) -> Result<Outcome> {
    let text = edit_line(text, "edit", env.clock.today())?;
    run(env, "edit", false, |tx| {
        let id = followed(tx, plan)?;
        tx.mark_primary(id)?;
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Guarded,
            opts,
        };
        tx.guarded(guard, id, |tx| edit_task(tx, env, id, text.clone()))
    })
}

/// The task of the plan in the lines now on disk.
fn followed(tx: &mut Tx, plan: &EditPlan) -> Result<TaskId> {
    let now: Vec<&[u8]> = tx
        .snapshot()
        .file(Source::Todo)
        .lines
        .iter()
        .map(Line::raw)
        .collect();
    let at = follow(&plan.before, &now, plan.index)
        .ok_or_else(|| conflict(plan))?;
    let target = Target::todo(i64::try_from(at + 1).unwrap_or(i64::MAX))
        .written(&plan.given);
    match tx.target(&target)? {
        Picked::Task(id) => Ok(id),
        Picked::Gone(_) => Err(conflict(plan)),
    }
}

fn conflict(plan: &EditPlan) -> Error {
    let said = plan.name.clone().of(Of::Fixed(Fixed::EditedMeanwhile));
    Error::new(Code::EditConflict, said)
}

fn edit_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    raw: Vec<u8>,
) -> Result<()> {
    let old = tx.line_of(id)?.clone();
    let name = tx.name(id);
    if raw == old.raw() {
        tx.say(name.of(Of::Fixed(Fixed::Unchanged)));
        return Ok(());
    }
    let new = tx.set_edited_on(env, id, Line::parse(raw), Path::Typed)?;
    tx.did(name.clone().of(Of::Line(new.raw().to_vec())));
    tx.say_repeats(&name, &old, &new);
    Ok(())
}

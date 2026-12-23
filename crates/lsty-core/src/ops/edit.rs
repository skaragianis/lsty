//! `edit`: a task changed in an editor while no lock is held. The task
//! is picked first, followed through the editor session by its line, and
//! given the new text under the lock.

use super::{
    claim::{ClaimMode, Guard, check_task_claim},
    env::{Actor, Env},
    lifecycle::ClaimOpts,
    moves::Keeps,
    newline::{holds_break, refuse_new_break},
    refs::{Landed, Target, resolve},
    result::Outcome,
    rules::resolve_line,
    run::run,
    staged::Path,
    step::step_of,
    text::write_typed,
    tx::{Picked, Tx, closed},
};
use crate::{
    errs::{
        After, Code, Error, Fixed, Msg, Name, Nr, Of, Result, Source, Verb,
    },
    lineid::follow,
    list::{Snapshot, TaskId},
    todotxt::{BREAKS, Line, trim, trim_gaps},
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

    /// The new text in `data`, what the editor left: its lines without the
    /// spaces and tabs around them, the empty ones left out, joined with
    /// single spaces. `None` when that is the line as it was picked, or
    /// only white space and breaks. A break the line holds is part of it; in
    /// a line with none, one that came with the edit is a space.
    pub fn typed(&self, data: &[u8]) -> Option<Vec<u8>> {
        let own = holds_break(&self.raw);
        let text = if own {
            joined(data)
        } else {
            joined(&ends(data))
        };
        (!trim(&text).is_empty() && text != joined(&self.raw)).then_some(text)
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
        let by = (actor, opts.into());
        let hint =
            step_of((snap, &Keeps::default(), by), want, (typed, task), None);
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

/// `data` with every line break a line end, as in a paste.
fn ends(data: &[u8]) -> Vec<u8> {
    let mut flat = Vec::with_capacity(data.len());
    for chunk in data.utf8_chunks() {
        flat.extend(chunk.valid().replace(BREAKS, "\n").bytes());
        flat.extend(chunk.invalid());
    }
    flat
}

/// The lines of `data`, trimmed, the empty ones left out, joined with
/// single spaces.
fn joined(data: &[u8]) -> Vec<u8> {
    let lines: Vec<&[u8]> = data
        .split(|b| *b == b'\n')
        .map(trim_gaps)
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
    refuse_new_break(text, &plan.raw)?;
    let text = resolve_line(text, env.clock.today())?;
    run(env, "edit", false, |tx| {
        tx.call_on(&[], opts.into());
        let id = followed(tx, plan)?;
        tx.mark_primary(id)?;
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Guarded,
            given: opts.into(),
        };
        tx.guarded(guard, id, |tx| {
            write_typed(tx, env, id, (text.clone(), Path::Line))
        })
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
    let task = follow(&plan.before, &now, plan.index)
        .and_then(Nr::from_index)
        .and_then(|nr| tx.snapshot().at(Source::Todo, nr))
        .ok_or_else(|| conflict(plan))?;
    // The line was followed into the reading now.
    let target = Landed::of_task(task, &plan.given);
    match tx.picked(&target)? {
        Picked::Task(id) => Ok(id),
        Picked::Gone(_) => Err(conflict(plan)),
    }
}

fn conflict(plan: &EditPlan) -> Error {
    let said = plan.name.clone().of(Of::Fixed(Fixed::EditedMeanwhile));
    Error::new(Code::EditConflict, said)
}

//! `pri` and `depri`: give an open task a priority or take it away.

use std::collections::HashMap;

use super::{
    claim::Guard,
    env::Env,
    refs::Target,
    result::Outcome,
    run::run,
    staged::Path,
    tx::{Tx, gone, wrong_state},
};
use crate::{
    errs::{Code, Error, Field, Name, Result},
    list::{State, Task, TaskId},
    todotxt::{Line, Priority},
};

/// A target and the priority to give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriPair {
    /// The task.
    pub target: Target,
    /// The priority to give; `None` removes it, so one call can set some
    /// tasks and clear others.
    pub priority: Option<Priority>,
}

/// Sets the priority of each target, or removes it where the pair has
/// none.
pub fn pri(env: &Env<'_>, pairs: &[PriPair]) -> Result<Outcome> {
    run(env, "pri", false, |tx| {
        let mut given: HashMap<TaskId, Option<Priority>> = HashMap::new();
        for pair in pairs {
            let Some(id) = tx.pick(&pair.target)? else {
                continue;
            };
            match given.insert(id, pair.priority) {
                Some(prev) if prev != pair.priority => {
                    return Err(conflicting(tx.name(id)));
                }
                Some(_) => {}
                None => edit_priority(tx, env, id, pair.priority)?,
            }
        }
        Ok(())
    })
}

/// Removes the priority of each target.
pub fn depri(env: &Env<'_>, targets: &[Target]) -> Result<Outcome> {
    run(env, "depri", false, |tx| {
        tx.each_edit(targets, &env.actor, |tx, id| put_priority(tx, id, None))
    })
}

fn edit_priority(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    priority: Option<Priority>,
) -> Result<()> {
    tx.mark_primary(id)?;
    tx.guarded(Guard::edit(&env.actor), id, |tx| {
        put_priority(tx, id, priority)
    })
}

/// The priority a letter given on the command line names, in either case.
///
/// # Errors
///
/// `invalid_value` naming the field `priority` for anything but one
/// letter from `A` to `Z`.
pub fn parse_letter(text: &str) -> Result<Priority> {
    Priority::parse(text).ok_or_else(|| {
        let message = format!("priority {text} is not a letter from A to Z");
        Error::invalid_named(message, text, &["A-Z"])
            .with_field("field", Field::Str("priority".to_owned()))
    })
}

fn conflicting(name: Name) -> Error {
    Error::named(Code::Usage, name.then(" is given two different priorities"))
}

/// The task's line as read; a done task is refused.
fn open_line(tx: &Tx, id: TaskId) -> Result<&Line> {
    let task = tx.task(id).ok_or_else(gone)?;
    if task.state() == State::Done {
        return Err(reopen_first(tx, id, task));
    }
    tx.line_of(id)
}

/// The refusal of a change to the priority of a done task.
pub(super) fn reopen_first(tx: &Tx, id: TaskId, task: &Task) -> Error {
    wrong_state(
        tx.snapshot(),
        task,
        task.state(),
        tx.name(id).then(" is done; reopen it first"),
        format!("use lsty reopen {}", tx.given(id)),
    )
}

/// Gives the open task the priority `want`, or none.
fn put_priority(
    tx: &mut Tx,
    id: TaskId,
    want: Option<Priority>,
) -> Result<()> {
    let line = open_line(tx, id)?;
    let (cur, raw) = (line.priority(), line.shared());
    let name = tx.name(id);
    let (text, said) = match (cur, want) {
        (None, None) => (None, " has no priority".to_owned()),
        (Some(cur), Some(want)) if cur == want => {
            (None, format!(" already has priority ({want})"))
        }
        (None, Some(want)) => (
            Some([format!("({want}) ").as_bytes(), &raw].concat()),
            format!(" prioritized ({want})"),
        ),
        (Some(cur), Some(want)) => (
            Some(
                [
                    format!("({want})").as_bytes(),
                    raw.get(3..).unwrap_or_default(),
                ]
                .concat(),
            ),
            format!(" re-prioritized from ({cur}) to ({want})"),
        ),
        (Some(_), None) => (
            Some(raw.get(4..).unwrap_or_default().to_vec()),
            " deprioritized".to_owned(),
        ),
    };
    let changed = text.is_some();
    if let Some(text) = text {
        tx.set(id, text, Path::Action);
    }
    if changed {
        tx.did(name.then(said));
    } else {
        tx.say(name.then(said));
    }
    Ok(())
}

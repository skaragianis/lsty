//! `pri` and `depri`: give an open task a priority or take it away.

use std::collections::HashMap;

use super::{
    claim::Guard,
    env::Env,
    refs::Target,
    result::Outcome,
    run::run,
    staged::Path,
    tx::{Tx, gone},
};
use crate::{
    errs::{Code, Error, Field, Fixed, Given, Invalid, Name, Of, Result},
    list::{State, TaskId},
    todotxt::{Line, Parts, Priority, anchored},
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
        let called: Vec<Target> =
            pairs.iter().map(|p| p.target.clone()).collect();
        tx.call_on(&called, Given::default());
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
        tx.each_edit(targets, &env.actor, |tx, id| {
            put_priority(tx, env, id, None)
        })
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
        put_priority(tx, env, id, priority)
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
        Error::invalid_named(Invalid::NotALetter(text.into()), text, &["A-Z"])
            .with_field("field", Field::Str("priority".to_owned()))
    })
}

fn conflicting(name: Name) -> Error {
    Error::new(Code::Usage, name.of(Of::Fixed(Fixed::TwoPriorities)))
}

/// The task's line as read; a done task is refused.
fn open_line(tx: &Tx, id: TaskId) -> Result<&Line> {
    let task = tx.task(id).ok_or_else(gone)?;
    if task.state() == State::Done {
        return Err(tx.closed(task));
    }
    tx.line_of(id)
}

/// Gives the open task the priority `want`, or none. A text that would
/// read as a stamp without its priority gets today's creation date in
/// front.
fn put_priority(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    want: Option<Priority>,
) -> Result<()> {
    let line = open_line(tx, id)?;
    let (cur, raw) = (line.priority(), line.raw());
    let name = tx.name(id);
    let (text, said) = match (cur, want) {
        (None, None) => (None, Of::Fixed(Fixed::NoPriority)),
        (Some(cur), Some(want)) if cur == want => {
            (None, Of::HasPriority(want))
        }
        (None, Some(want)) => (
            Some([format!("({want}) ").as_bytes(), raw].concat()),
            Of::Prioritized(want),
        ),
        (Some(cur), Some(want)) => (
            Some(
                [
                    format!("({want})").as_bytes(),
                    raw.get(3..).unwrap_or_default(),
                ]
                .concat(),
            ),
            Of::Reprioritized(cur, want),
        ),
        (Some(_), None) => {
            let cut = raw.get(4..).unwrap_or_default();
            // Without its priority the line can read as a stamp only where
            // the text is shaped like the done mark or a priority: a date
            // there was read as the creation date with the priority on.
            let shaped = matches!(
                cut,
                [b'x', b' ', ..] | [b'(', b'A'..=b'Z', b')', b' ', ..]
            );
            let bare = if shaped {
                let parts = Parts {
                    priority: None,
                    ..line.parts()
                };
                let today = env.clock.today_stamp();
                anchored(&parts, today, Line::clone).raw().to_vec()
            } else {
                cut.to_vec()
            };
            (Some(bare), Of::Fixed(Fixed::Deprioritized))
        }
    };
    let changed = text.is_some();
    if let Some(text) = text {
        tx.set(id, text, Path::Action);
    }
    tx.report(changed, name.of(said));
    Ok(())
}

//! `archive`: move the done lines of the todo file to the done file and
//! remove the blank lines of the todo file.

use std::{collections::HashSet, sync::Arc};

use super::{
    counted, env::Env, refs::Target, result::Outcome, run::run,
    staged::LineRef, tally, tx::Tx,
};
use crate::{
    errs::{Result, Source},
    list::{State, TaskId},
    todotxt::Line,
};

/// Moves every done line of the todo file to the done file, in file
/// order, and removes the blank lines of the todo file; the done file only
/// gains lines, so its `done:N` numbers hold. A line whose `id:`
/// is already on a line of the done file goes over that line.
///
/// # Errors
///
/// Whatever reading, locking or writing the files fails with.
pub fn archive(env: &Env<'_>) -> Result<Outcome> {
    run(env, "archive", true, plan)
}

/// Moves the done ones of the tasks `targets` name to the done file, as
/// `archive` does, and says how many were not done and how many were
/// archived already. The blank lines of the todo file stay, as after
/// `do --archive`.
///
/// # Errors
///
/// Whatever reading, locking or writing the files fails with, and the
/// refusal of a target.
pub fn archive_named(env: &Env<'_>, targets: &[Target]) -> Result<Outcome> {
    run(env, "archive", true, |tx| {
        let mut named = HashSet::new();
        for target in targets {
            named.extend(tx.pick(&target.clone().archived())?);
        }
        stage(tx, Some(&named))
    })
}

/// What `archive` stages; `report` does the same first.
pub(super) fn plan(tx: &mut Tx) -> Result<()> {
    stage(tx, None)
}

/// Moves the done lines of the todo file, those of `named` only when given;
/// all of them also remove the blank lines.
fn stage(tx: &mut Tx, named: Option<&HashSet<TaskId>>) -> Result<()> {
    tx.dest = Some(Source::Done);
    let Moved { moved, finished } = tx.move_done_lines(named)?;
    let blanks = if named.is_none() { tx.blank_lines() } else { 0 };
    if named.is_none() {
        tx.todo.compact();
    }
    if moved > 0 {
        let name = tx.file_name(Source::Done);
        tx.did(format!("archived {} to {name}", counted(moved, "task")));
    } else if blanks == 0 {
        tx.say("nothing to archive");
    }
    if let Some(named) = named {
        say_ignored(tx, named, moved);
    }
    if blanks > 0 {
        tx.did(format!("removed {}", counted(blanks, "blank line")));
    }
    for at in finished {
        tx.say_interrupted(at)?;
    }
    Ok(())
}

/// Says how many of the `named` tasks were left alone, and why, after
/// `moved` of them went to the done file.
fn say_ignored(tx: &mut Tx, named: &HashSet<TaskId>, moved: usize) {
    let in_done = |id: &&TaskId| {
        let task = tx.snap.task(**id);
        task.is_some_and(|t| t.source() == Source::Done)
    };
    let past = named.iter().filter(in_done).count();
    let ignored = tally(&[
        (named.len() - past - moved, "not done"),
        (past, "already archived"),
    ]);
    for said in ignored {
        tx.say(said);
    }
}

/// How many lines moved, and the lines of those that went over a copy.
pub(super) struct Moved {
    /// How many lines moved.
    pub(super) moved: usize,
    /// The lines of those that went over a copy.
    finished: Vec<LineRef>,
}

impl Tx {
    /// Sends each done line of the todo file, or of `named`, to the done
    /// file. Gives how many it moved and the lines of the ones that went
    /// over a copy.
    pub(super) fn move_done_lines(
        &mut self,
        named: Option<&HashSet<TaskId>>,
    ) -> Result<Moved> {
        let done: Vec<_> = self
            .snap
            .in_source(Source::Todo)
            .iter()
            .filter(|task| task.state() == State::Done)
            .filter(|task| named.is_none_or(|n| n.contains(&task.task_id())))
            .map(|task| (task.task_id(), self.snap.line(task).shared()))
            .collect();
        let mut finished = Vec::new();
        for &(id, ref raw) in &done {
            let (line, over) =
                self.stage_in(Source::Done, id, Arc::clone(raw))?;
            self.push_primary(line);
            if over {
                finished.push(line);
            }
        }
        Ok(Moved {
            moved: done.len(),
            finished,
        })
    }

    /// How many lines of the todo file were blank when read.
    fn blank_lines(&self) -> usize {
        self.todo
            .rows()
            .iter()
            .filter(|row| Line::is_blank_text(&row.orig))
            .count()
    }
}

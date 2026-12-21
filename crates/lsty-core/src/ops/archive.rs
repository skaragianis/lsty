//! `archive`: move the done lines of the todo file to the done file and
//! remove the blank lines of the todo file.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{
    env::Env, moves::FEW, refs::Target, result::Outcome, run::run,
    staged::LineRef, tx::Tx,
};
use crate::{
    errs::{Clause, Count, Fixed, Result, Source, Tasks, lossy},
    list::{State, Task, TaskId},
    todotxt::Line,
};

/// Moves every done line of the todo file to the done file, in file
/// order, and removes the blank lines of the todo file; the done file only
/// gains lines, so its `done:N` numbers hold. A line may go
/// over a copy of it there (see `Tx::copy_in`).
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
    let Moved {
        count: moved,
        finished,
        left,
    } = tx.move_done_lines(named)?;
    let blanks = if named.is_none() { tx.blank_lines() } else { 0 };
    if named.is_none() {
        tx.todo.compact();
    }
    if moved > 0 {
        let name = tx.file_of(Source::Done);
        tx.did(Count::Archived(moved, name));
    } else if blanks == 0 {
        tx.say(Fixed::NothingToArchive);
    }
    say_left(tx, &left);
    if let Some(named) = named {
        say_ignored(tx, named, moved + left.len());
    }
    if blanks > 0 {
        tx.did(Count::Blanks(blanks));
    }
    for (at, key) in finished {
        tx.say_interrupted(at, key)?;
    }
    Ok(())
}

/// Says which ids were left in the todo file, with how many lines have
/// them.
fn say_left(tx: &mut Tx, left: &[TaskId]) {
    let name = tx.file_of(Source::Todo);
    let ids: BTreeSet<_> =
        left.iter().filter_map(|&id| tx.id_text(id)).collect();
    for id in ids {
        let twins = tx.snap.tasks_with_id(&id);
        let lines = twins.filter(|t| t.source() == Source::Todo).count();
        tx.say(Clause::IdLeftIn(lossy(&id), lines, name.clone()));
    }
}

/// Says how many of the `named` tasks were left alone, and why, after
/// `moved` of them went to the done file or were left in the todo one.
fn say_ignored(tx: &mut Tx, named: &HashSet<TaskId>, moved: usize) {
    let in_done = |id: &&TaskId| {
        let task = tx.snap.task(**id);
        task.is_some_and(|t| t.source() == Source::Done)
    };
    let past = named.iter().filter(in_done).count();
    let ignored = [
        (named.len() - past - moved, Tasks::NotDone),
        (past, Tasks::AlreadyArchived),
    ];
    for (n, what) in ignored.into_iter().filter(|&(n, _)| n > 0) {
        tx.say(Count::Tasks(n, what));
    }
}

/// How many lines moved, and the lines of those that went over a copy.
pub(super) struct Moved {
    /// How many lines moved.
    pub(super) count: usize,
    /// The lines of those that went over a copy, with the id that paired
    /// them.
    finished: Vec<(LineRef, Vec<u8>)>,
    /// The done lines left in the todo file because another line that
    /// stays has their id: moving one would be refused.
    left: Vec<TaskId>,
}

impl Tx {
    /// Sends each done line of the todo file, or of `named`, to the done
    /// file. Gives how many it moved and the lines of the ones that went
    /// over a copy. Those whose id a line that stays carries are left
    /// behind, unless they are all there is to move, and `named`.
    pub(super) fn move_done_lines(
        &mut self,
        named: Option<&HashSet<TaskId>>,
    ) -> Result<Moved> {
        let mut known = HashMap::new();
        let (mut done, mut left): (Vec<_>, Vec<_>) = self
            .snap
            .in_source(Source::Todo)
            .iter()
            .filter(|task| task.state() == State::Done)
            .filter(|task| named.is_none_or(|n| n.contains(&task.task_id())))
            .map(|task| (task.task_id(), self.snap.line(task).shared()))
            .partition(|&(id, _)| {
                self.moves_with_twins(id, named, &mut known)
            });
        // Named twins and nothing else: the move is refused, not passed over.
        if named.is_some() && done.is_empty() {
            done = std::mem::take(&mut left);
        }
        let mut finished = Vec::new();
        let count = done.len();
        for (id, raw) in done {
            let (line, over) = self.stage_in(Source::Done, id, raw)?;
            self.push_primary(line);
            if let Some(key) = over {
                finished.push((line, key));
            }
        }
        self.write_over(finished.iter().map(|&(line, _)| line));
        Ok(Moved {
            count,
            finished,
            left: left.into_iter().map(|(id, _)| id).collect(),
        })
    }

    /// Whether every line of the todo file with the id of `id` is done, and
    /// among `named` when it names any. Past the first few, the lines of one
    /// id are looked at once: `known` holds the answer, by the first of
    /// those.
    fn moves_with_twins(
        &self,
        id: TaskId,
        named: Option<&HashSet<TaskId>>,
        known: &mut HashMap<TaskId, bool>,
    ) -> bool {
        let task = self.snap.task(id).filter(|task| task.shares_id());
        let Some(key) = task.and_then(|task| self.snap.id_text(task)) else {
            return true;
        };
        let moves = |task: &Task| {
            task.state() == State::Done
                && named.is_none_or(|n| n.contains(&task.task_id()))
        };
        let twins = self.snap.tasks_with_id(key);
        let mut twins = twins.take_while(|t| t.source() == Source::Todo);
        twins.by_ref().take(FEW).all(moves)
            && twins.next().is_none_or(|next| {
                let all = || moves(next) && twins.all(moves);
                *known.entry(next.task_id()).or_insert_with(all)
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

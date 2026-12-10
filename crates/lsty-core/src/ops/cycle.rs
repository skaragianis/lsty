//! The cycle check of the rule layer: a `dep:` that puts its task on a
//! dependency cycle is refused, or under `Rules::WarnCycles` said as a
//! warning.

use super::{
    env::Env,
    run::Rules,
    staged::{LineRef, Row},
    tx::Tx,
};
use crate::{
    errs::{Code, Error, Field, Id, Msg, Name, Ref, Result, Source},
    list::{Snapshot, Task, TaskId},
    todotxt::Line,
};

/// A staged line that gained `dep:` tokens, and the ids they name.
struct DepRow {
    at: LineRef,
    added: Vec<Vec<u8>>,
}

impl Tx {
    /// Refuses every new `dep:` that closes a loop, or warns about it
    /// when the caller asked for that.
    pub(super) fn check_cycles(
        &mut self,
        env: &Env<'_>,
        rules: Rules,
    ) -> Result<()> {
        let rows = self.dep_rows();
        if rows.is_empty() {
            return Ok(());
        }
        let after = self.snapshot_after(env);
        for row in &rows {
            let Some(path) = self.loop_of(&after, row) else {
                continue;
            };
            if rules != Rules::WarnCycles {
                return Err(self.cycle_error(&after, &path));
            }
            let name = self.row_name(row.at);
            self.say(name.then(" is now part of a dependency cycle"));
        }
        Ok(())
    }

    fn dep_rows(&self) -> Vec<DepRow> {
        [Source::Todo, Source::Done]
            .into_iter()
            .flat_map(|source| {
                let rows = self.file(source).rows().iter().enumerate();
                rows.map(move |(index, row)| DepRow {
                    at: LineRef { source, index },
                    added: new_deps(row),
                })
            })
            .filter(|row| !row.added.is_empty())
            .collect()
    }

    /// The refusal, with the numbers the lines will have; each task is
    /// named by its row, which is in the list read unless the write added
    /// it, and by the id it was read with.
    pub(super) fn cycle_error(
        &self,
        after: &Snapshot,
        path: &[TaskId],
    ) -> Error {
        let tasks = path.iter().filter_map(|id| after.task(*id));
        let (mut said, mut refs) = (Msg::default(), Vec::new());
        for (i, task) in tasks.enumerate() {
            let (name, r) = self.name_read(after, task);
            refs.push(r);
            said = if i == 0 { said } else { said.then(" → ") };
            said = said.and(name);
        }
        let mut err = Error::named(
            Code::Cycle,
            said.then(" would be a dependency cycle"),
        );
        if let Some(first) = refs.first() {
            err = err.with_task(first.clone());
        }
        err.with_field("path", Field::Refs(refs))
    }

    /// The task as a message names it: by its number and `id:` in the list
    /// the write leaves.
    pub(super) fn name_after(&self, after: &Snapshot, task: &Task) -> Name {
        self.name_written(after, task).typed(task.nr().to_string())
    }

    /// The task as a refusal names it and refers to it: by its number in
    /// the list the write leaves, and by the id it was read with.
    pub(super) fn name_read(
        &self,
        after: &Snapshot,
        task: &Task,
    ) -> (Name, Ref) {
        let mut name = self.name_after(after, task);
        self.as_read(&mut name);
        let r = Ref {
            id: name.id.as_ref().map(Id::to_string),
            ..after.ref_of(task)
        };
        (name, r)
    }

    /// The task as a message names it: by its row when the write read it,
    /// else by its number and `id:`.
    pub(super) fn name_written(&self, after: &Snapshot, task: &Task) -> Name {
        let (source, typed) = (task.source(), task.nr().to_string());
        let row = self.file(source).order().get(task.nr().index());
        if let Some(&index) = row {
            return self.row_name(LineRef { source, index });
        }
        Name::new(typed, after.id_of(task), source, None)
    }

    /// The loop through the row's task that one of its new `dep:`
    /// tokens closes: the task, then the tasks around back to it. A task
    /// that waits for itself closes one, done or not.
    fn loop_of(&self, after: &Snapshot, row: &DepRow) -> Option<Vec<TaskId>> {
        let line = self.file(row.at.source).line_ref(row.at.index);
        let found = self.tasks_after(after, [line]);
        let id = *found.first()?;
        let task = after.task(id)?;
        if row.added.iter().any(|a| after.id_of(task) == Some(a)) {
            return Some(vec![id, id]);
        }
        for &pre in task.blockers() {
            let named = after.task(pre).and_then(|p| after.id_of(p));
            if !named.is_some_and(|n| row.added.iter().any(|a| a == n)) {
                continue;
            }
            if let Some(mut back) = after.path_to(pre, id) {
                back.insert(0, id);
                return Some(back);
            }
        }
        None
    }
}

/// The ids of the `dep:` tokens the row gained.
pub(super) fn new_deps(row: &Row) -> Vec<Vec<u8>> {
    if !row.edited() {
        return Vec::new();
    }
    let was = Line::parse_shared(&row.orig);
    let have = was.tags().deps;
    let now = Line::parse_shared(&row.raw);
    now.tags()
        .deps
        .into_iter()
        .filter(|id| !have.contains(id))
        .map(<[u8]>::to_vec)
        .collect()
}

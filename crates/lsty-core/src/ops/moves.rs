//! What the moves between the todo file and the done file share: pairing
//! a moved line with the copy an interrupted move left behind, and
//! putting a line into the done file.

use std::sync::Arc;

use super::{
    staged::{LineRef, Path},
    tx::{Tx, gone},
};
use crate::{
    errs::{Clause, File, Name, Nr, Result, Source},
    fsio,
    list::{Task, TaskId},
    todotxt::Id,
};

/// The id that paired a staged line with the copy it went over, if it
/// went over one.
pub(super) type Over = Option<Vec<u8>>;

impl Tx {
    /// The file of `source`, named without its folder.
    pub(super) fn file_of(&self, source: Source) -> File {
        fsio::file(source, self.snap.found().path(source))
    }

    /// The text of the `id:` on the line of a task (see `Snapshot::id_text`).
    pub(super) fn id_text(&self, id: TaskId) -> Option<Vec<u8>> {
        let task = self.snap.task(id)?;
        self.snap.id_text(task).map(<[u8]>::to_vec)
    }

    /// The first line of `source` that is a copy of the task `id` and that
    /// no other line has taken, now taken, and the id that paired them. A
    /// line without an id has no copy, and nor has a line that only shares
    /// the id. When yet another line has the id, `check_ids` looks for it in
    /// the file the move leaves.
    pub(super) fn copy_in(
        &mut self,
        source: Source,
        id: TaskId,
    ) -> Option<(TaskId, Vec<u8>)> {
        let task = self.snap.task(id)?;
        let key = self.snap.id_text(task)?;
        let mine = self.snap.line(task);
        let sharing = self.snap.tasks_with_id(key);
        let lines = sharing.len();
        let found = sharing
            .filter(|task| task.source() == source)
            .filter(|task| !self.paired.contains(&task.task_id()))
            .find(|task| self.snap.line(task).copy_of(mine))
            .map(Task::task_id);
        if let Some(copy) = found {
            self.paired.extend([id, copy]);
        }
        if lines > 1 + usize::from(found.is_some()) {
            self.crowded.push(id);
            self.crowded.extend(found);
        }
        Some((found?, key.to_vec()))
    }

    /// Makes `now` the line the operation is about in place of `old`.
    pub(super) fn retarget(&mut self, old: LineRef, now: LineRef) {
        match self.primary.iter().rposition(|p| p.line == old) {
            Some(at) => self.primary[at].line = now,
            None => self.push_primary(now),
        }
    }

    /// Says that a retry has finished what a crash left half done to the
    /// task now at `line`, with the `id:` that paired its copies: by that
    /// id when lsty may write it, else by the line the move wrote, which is
    /// what it says when the id does not find that task once the batch is
    /// written (see `place_names`).
    pub(super) fn say_interrupted(
        &mut self,
        line: LineRef,
        id: &[u8],
    ) -> Result<()> {
        let mut at = self.written_name(line)?;
        if let Some(id) = Id::new(id) {
            at.typed = format!("id:{id}");
        }
        self.note(Clause::FinishedMove(at, id.to_vec()));
        self.did_last();
        Ok(())
    }

    /// Stages `raw` as the line of the task `id` in `dest`: over the copy
    /// an interrupted move left, or else at the end of the file. The
    /// source line is blanked. Gives the new line and, when it went over a
    /// copy, the id that paired them: the caller notes that line with
    /// [`Tx::write_over`], once for all its moves.
    pub(super) fn send_to(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: impl Into<Arc<[u8]>>,
    ) -> Result<(LineRef, Over)> {
        let old = self.line_ref(id)?;
        let (line, over) = self.stage_in(dest, id, raw)?;
        self.retarget(old, line);
        Ok((line, over))
    }

    /// [`Tx::send_to`] without the retargeting.
    pub(super) fn stage_in(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: impl Into<Arc<[u8]>>,
    ) -> Result<(LineRef, Over)> {
        let raw = raw.into();
        let (line, over) = match self.copy_in(dest, id) {
            Some((copy, key)) => {
                self.set(copy, &raw, Path::Action);
                (self.line_ref(copy)?, Some(key))
            }
            None => (self.append(dest, raw, Path::Action), None),
        };
        if let Some(row) = self.file_mut(line.source).row_mut(line.index) {
            row.origin = Some(id);
        }
        self.blank(id);
        self.moved_to(id, line);
        Ok((line, over))
    }

    /// A staged line as a message names it: by the line it has in the
    /// file as it will be written.
    pub(super) fn written_name(&self, line: LineRef) -> Result<Name> {
        let at = self.file(line.source).position(line.index);
        Self::named_at(line, at)
    }

    /// The line `line` named as [`Tx::written_name`] does, from its
    /// position `at` in the file as it will be written.
    pub(super) fn named_at(line: LineRef, at: Option<usize>) -> Result<Name> {
        let nr = at.and_then(Nr::from_index).ok_or_else(gone)?;
        let typed = line.source.numbered(nr);
        let name = Name::staged(typed, line.source, None);
        Ok(name.written(nr, line))
    }
}

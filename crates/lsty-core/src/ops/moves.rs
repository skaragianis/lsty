//! What the moves between the todo file and the done file share: pairing
//! a moved line with the copy an interrupted move left behind, and
//! putting a line into the done file.

use std::sync::Arc;

use super::{
    staged::{LineRef, Path},
    tx::{Tx, gone},
};
use crate::{
    errs::{Msg, Name, Nr, Result, Source, lossy_path},
    fsio,
    list::{Task, TaskId},
};

impl Tx {
    /// The name of the file of `source`, without its folder.
    pub(super) fn file_name(&self, source: Source) -> String {
        lossy_path(fsio::base_name(self.snap.found().path(source)))
    }

    /// The id of a task, if it has one.
    pub(super) fn id_bytes(&self, id: TaskId) -> Option<Vec<u8>> {
        let task = self.snap.task(id)?;
        self.snap.id_of(task).map(<[u8]>::to_vec)
    }

    /// The first line of `source` that is a copy of the task `id` and that
    /// no other line has taken, now taken. A line without an id has no
    /// copy, and nor has a line that only shares the id. When yet
    /// another line has the id, `check_ids` looks for it in the file the
    /// move leaves.
    pub(super) fn copy_in(
        &mut self,
        source: Source,
        id: TaskId,
    ) -> Option<TaskId> {
        let task = self.snap.task(id)?;
        let mine = self.snap.line(task);
        let sharing = self.snap.tasks_with_id(self.snap.id_of(task)?);
        let lines = sharing.len();
        let found = sharing
            .filter(|task| task.source() == source)
            .filter(|task| self.snap.line(task).copy_of(mine))
            .map(Task::task_id)
            .find(|id| !self.paired.contains(id));
        if let Some(copy) = found {
            self.paired.extend([id, copy]);
        }
        if lines > 1 + usize::from(found.is_some()) {
            self.crowded.push(id);
            self.crowded.extend(found);
        }
        found
    }

    /// Makes `now` the line the operation is about in place of `old`.
    pub(super) fn retarget(&mut self, old: LineRef, now: LineRef) {
        match self.primary.iter().rposition(|p| p.line == old) {
            Some(at) => self.primary[at].line = now,
            None => self.push_primary(now),
        }
    }

    /// Says that a retry has finished what a crash left half done to the
    /// task now at `line`: by its `id:` when lsty may write it, else by the
    /// line the move wrote, which is what it says when the id does not find
    /// that task once the batch is written (see `place_names`).
    pub(super) fn say_interrupted(&mut self, line: LineRef) -> Result<()> {
        let mut at = self.written_name(line)?;
        if let Some(id) = &at.id {
            at.typed = format!("id:{id}");
        }
        self.note(Msg::finished_move(at));
        self.did_last();
        Ok(())
    }

    /// Stages `raw` as the line of the task `id` in `dest`: over the copy
    /// an interrupted move left, or else at the end of the file. The
    /// source line is blanked. Gives the new line and whether it went
    /// over a copy.
    pub(super) fn send_to(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: impl Into<Arc<[u8]>>,
    ) -> Result<(LineRef, bool)> {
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
    ) -> Result<(LineRef, bool)> {
        let raw = raw.into();
        let over = self.copy_in(dest, id);
        let line = match over {
            Some(copy) => {
                self.set(copy, &raw, Path::Action);
                self.line_ref(copy)?
            }
            None => self.append(dest, raw, Path::Action),
        };
        self.file_mut(line.source).rows_mut()[line.index].origin = Some(id);
        self.blank(id);
        Ok((line, over.is_some()))
    }

    /// A staged line as a message names it: by the line it has in the
    /// file as it will be written.
    pub(super) fn written_name(&self, line: LineRef) -> Result<Name> {
        let at = self.file(line.source).position(line.index);
        let nr = at.and_then(Nr::from_index).ok_or_else(gone)?;
        let row = self.file(line.source).rows().get(line.index);
        let id = row.and_then(|r| self.row_id(r));
        let typed = line.source.numbered(nr);
        let name = Name::new(typed, id.as_deref(), line.source, None);
        Ok(name.written(nr, (line.source, line.index)))
    }
}

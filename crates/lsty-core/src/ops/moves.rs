//! What the moves between the todo file and the done file share: pairing
//! a moved line with the copy an interrupted move left behind, and
//! putting a line into the done file.

use std::{borrow::Cow, sync::Arc};

use super::{
    staged::{LineRef, Path},
    tx::{Tx, gone},
};
use crate::{
    errs::{Id, Msg, Name, Nr, Result, Source, lossy_path},
    fsio,
    list::{Task, TaskId},
    todotxt::Line,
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

    /// The first line of `source` that is a copy of the task `id` as the
    /// move writes it, and that no other line has taken, now taken. A line
    /// without an id has no copy, and nor has a line that only shares the
    /// id. A move to the todo file writes a done line as a reopen does,
    /// so both lines are compared as they read open.
    pub(super) fn copy_in(
        &mut self,
        source: Source,
        id: TaskId,
    ) -> Option<TaskId> {
        let key = self.id_bytes(id)?;
        let mine = self.snap.line(self.snap.task(id)?);
        let mine = self.as_written(mine);
        let found = self
            .snap
            .tasks_with_id(&key)
            .filter(|task| task.source() == source)
            .filter(|task| {
                self.as_written(self.snap.line(task)).copy_of(&mine)
            })
            .map(Task::task_id)
            .find(|id| !self.paired.contains(id))?;
        self.paired.insert(found);
        Some(found)
    }

    /// `line` as the move leaves it in its destination: a done line that
    /// goes to the todo file reads as a reopen writes it.
    fn as_written<'a>(&self, line: &'a Line) -> Cow<'a, Line> {
        let reopened = Some(line)
            .filter(|l| self.dest == Some(Source::Todo) && l.is_done())
            .and_then(Line::reopened);
        reopened.map_or(Cow::Borrowed(line), Cow::Owned)
    }

    /// Makes `now` the line the operation is about in place of `old`.
    pub(super) fn retarget(&mut self, old: LineRef, now: LineRef) {
        match self.primary.iter().rposition(|p| p.line == old) {
            Some(at) => self.primary[at].line = now,
            None => self.push_primary(now),
        }
    }

    /// Says that a retry has finished what a crash left half done to the
    /// task now at `line`: by its `id:` when lsty may write it and it finds
    /// that task, else by the line the move wrote.
    pub(super) fn say_interrupted(&mut self, line: LineRef) -> Result<()> {
        let mut at = self.written_name(line)?;
        at.id = at.id.filter(|id| self.id_finds(id, line));
        if let Some(id) = &at.id {
            at.typed = format!("id:{id}");
        }
        self.note(Msg::finished_move(at));
        self.did_last();
        Ok(())
    }

    /// Whether `id:<id>` finds the line `at` in the files as written: the
    /// one line of the todo file that carries the id, else the one of the
    /// done file.
    fn id_finds(&self, id: &Id, at: LineRef) -> bool {
        let with = |source| -> Vec<LineRef> {
            self.live_ids()
                .filter(|(r, i)| {
                    r.source == source && i == id.as_str().as_bytes()
                })
                .map(|(r, _)| r)
                .collect()
        };
        match (with(Source::Todo).as_slice(), with(Source::Done).as_slice()) {
            ([one], [] | [_]) | ([], [one]) => *one == at,
            _ => false,
        }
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

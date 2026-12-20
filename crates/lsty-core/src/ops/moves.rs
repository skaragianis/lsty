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
    todotxt::{Id, Kind, Line, is_claim_key},
};

/// The id that paired a staged line with the copy it went over, if it
/// went over one.
pub(super) type Over = Option<Vec<u8>>;

/// How a line is the one a move writes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fit {
    Whole,
    /// Whose claim each has set aside: a takeover gives a new one.
    ButClaims,
}

#[cfg(test)]
thread_local! {
    /// How many lines were compared token by token, so that a test can hold
    /// a line that only shares an id to less.
    pub(super) static COMPARED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

impl Fit {
    /// How the tokens `a`, the kind and text of each, are those of `b`,
    /// when that is no worse than `least`.
    pub(super) fn of<'a>(
        a: impl Iterator<Item = (Kind, &'a [u8])>,
        b: impl Iterator<Item = (Kind, &'a [u8])>,
        least: Self,
    ) -> Option<Self> {
        #[cfg(test)]
        COMPARED.set(COMPARED.get() + 1);
        let (mut a, mut b) = (a.peekable(), b.peekable());
        let mut fit = Self::Whole;
        loop {
            match (a.peek(), b.peek()) {
                (None, None) => return Some(fit),
                (Some(x), Some(y)) if x.1 == y.1 => {
                    a.next();
                    b.next();
                    continue;
                }
                (Some(x), _) if is_claim(x) => a.next(),
                (_, Some(y)) if is_claim(y) => b.next(),
                _ => return None,
            };
            if least == Self::Whole {
                return None;
            }
            fit = Self::ButClaims;
        }
    }
}

/// Whether a token, its kind and text, is a claim tag.
fn is_claim(&(kind, text): &(Kind, &[u8])) -> bool {
    let key = text.split(|&b| b == b':').next();
    kind == Kind::Tag && key.is_some_and(is_claim_key)
}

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

    /// The other half of the task `id` in `source`, what a move that
    /// stopped between the files leaves, now taken, and the id that paired
    /// them: the first free line that holds the bytes the task has or that
    /// is `written`, the line as the move writes it, whole before but for
    /// its claim, or else the only other copy of the task in the two files.
    /// A line without an id has no copy, and nor has a line that only
    /// shares the id. When yet another line has the id, `check_ids` looks
    /// for it in the file the move leaves.
    pub(super) fn copy_in(
        &mut self,
        source: Source,
        id: TaskId,
        written: impl Fn(&Line, &Line) -> Option<Fit>,
    ) -> Option<(TaskId, Vec<u8>)> {
        let task = self.snap.task(id).filter(|task| task.shares_id())?;
        let key = self.snap.id_text(task)?;
        let mine = self.snap.line(task);
        let sharing = self.snap.tasks_with_id(key);
        let lines = sharing.len();
        let there = |other: &&Task| other.source() == source;
        let free = |other: &&Task| !self.paired.contains(&other.task_id());
        let fit_of = |other: &&Task| {
            let line = self.snap.line(other);
            let whole = (line.raw() == mine.raw()).then_some(Fit::Whole);
            whole.or_else(|| written(mine, line))
        };
        let mut but_claims = None;
        let mut others = sharing.clone().filter(there);
        let proven = others.find(|other| {
            let fit = Some(other).filter(|o| lines > 2 && free(o));
            let fit = fit.and_then(fit_of);
            if fit == Some(Fit::ButClaims) {
                but_claims.get_or_insert(*other);
            }
            fit == Some(Fit::Whole)
        });
        let found = proven.or(but_claims).or_else(|| {
            // With no line in `source`, no copy elsewhere is asked for. The
            // lines of each file stand together, so an end is one of them.
            let mut ends = sharing.clone();
            ends.next()
                .into_iter()
                .chain(ends.next_back())
                .find(there)?;
            let mut copies = sharing
                .filter(|other| other.task_id() != id)
                .filter(|other| self.snap.line(other).copy_of(mine));
            let only = copies.next().filter(there).filter(free)?;
            copies.next().is_none().then_some(only)
        });
        let found = found.map(Task::task_id);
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
        id: Vec<u8>,
    ) -> Result<()> {
        let mut at = self.written_name(line)?;
        if let Some(id) = Id::new(&id) {
            at.typed = ["id:", id.as_str()].concat();
        }
        self.note(Clause::FinishedMove(at, id));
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
        let (line, over) = self.stage_in(dest, id, raw.into())?;
        self.retarget(old, line);
        Ok((line, over))
    }

    /// [`Tx::send_to`] without the retargeting.
    pub(super) fn stage_in(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: Arc<[u8]>,
    ) -> Result<(LineRef, Over)> {
        let half = self.copy_in(dest, id, |_, line| {
            (*line.raw() == *raw).then_some(Fit::Whole)
        });
        let (line, over) = match half {
            Some((copy, key)) => {
                self.set(copy, &raw, Path::Action);
                (self.line_ref(copy)?, Some(key))
            }
            None => (self.append(dest, raw, Path::Action), None),
        };
        self.staged_as(id, line);
        Ok((line, over))
    }

    /// Adds `raw`, the line of the task `id`, at the end of `dest`, as the
    /// line the operation is about: for a task without another half there.
    pub(super) fn send_new(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: Arc<[u8]>,
    ) -> Result<LineRef> {
        let old = self.line_ref(id)?;
        let line = self.append(dest, raw, Path::Action);
        self.staged_as(id, line);
        self.retarget(old, line);
        Ok(line)
    }

    /// Makes `line` where the task `id` is now, its own line blanked.
    #[inline]
    fn staged_as(&mut self, id: TaskId, line: LineRef) {
        if let Some(row) = self.file_mut(line.source).row_mut(line.index) {
            row.origin = Some(id);
        }
        self.blank(id);
        self.moved_to(id, line);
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

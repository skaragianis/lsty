//! The id rules of the rule layer, checked for every staged line
//! whichever operation staged it.

use std::{cell::OnceCell, collections::HashSet, mem, sync::Arc};

use super::{
    env::Actor,
    holders::{Carried, slot},
    moves::Keeps,
    refs::invalid_id,
    result::renew,
    staged::{LineRef, Row},
    tx::{Tx, gone},
};
use crate::{
    errs::{
        Accepted, Clause, Code, Error, Fail, Field, Hint, Invalid, Msg, Name,
        Nr, Of, Place, Ref, Refusal, Result, Source, Staged, StagedRow, Words,
        lossy,
    },
    list::{
        FoundId, Reach, Snapshot, State, Task, TaskId, ambiguous, finds_among,
        no_task, twin_error, twin_of,
    },
    todotxt::{Id, Line, Tags},
};

/// An id, a line that left its file with it, and those it leaves there.
pub(super) type Leaving<'s> = (&'s [u8], &'s Task, Vec<&'s Task>);

/// The first of the `moved` lines, each with whether its very half went with
/// it, that `left` its file and leaves others with its id there: they could
/// not be told apart from a move a crash left half done, and a retry would
/// write over the moved one. Each id is asked once.
pub(super) fn leaves_twin<'s>(
    (snap, keeps): (&'s Snapshot, &Keeps),
    moved: impl IntoIterator<Item = (&'s Task, bool)>,
    left: impl Fn(&Task) -> bool,
) -> Option<Leaving<'s>> {
    let mut seen = HashSet::new();
    moved.into_iter().find_map(|(task, half)| {
        let id = snap.id_text(task).filter(|id| !seen.contains(id))?;
        let whole = || half && keeps.is_whole(snap, task, false);
        if !left(task) || whole() {
            return None;
        }
        seen.insert(id);
        let others: Vec<&Task> = snap.staying(task, id, &left).collect();
        (!others.is_empty()).then_some((id, task, others))
    })
}

impl Tx {
    /// Checks the ids of every line that moved or changed. Nothing is staged
    /// between its questions, so one walk answers them all.
    pub(super) fn check_ids(&mut self) -> Result<()> {
        self.check_moved()?;
        let carried = OnceCell::new();
        for (at, row) in self.edited_rows() {
            self.check_row_id(at, row, &carried)?;
        }
        Ok(())
    }

    /// Refuses a move that leaves a twin (see [`leaves_twin`]).
    fn check_moved(&mut self) -> Result<()> {
        let crowded = mem::take(&mut self.crowded).into_iter();
        let task = |(id, half)| Some((self.snap.task(id)?, half));
        let moved = crowded.filter_map(task);
        let asked = (&*self.snap, &self.keeps);
        let twins = leaves_twin(asked, moved, |task| self.has_left(task));
        twins.map_or(Ok(()), |(id, task, others)| {
            let others: Vec<LineRef> =
                others.into_iter().map(Task::line_ref).collect();
            Err(self.twin_refusal(id, task, &others))
        })
    }

    /// Whether the line of `task` is gone from its file.
    fn has_left(&self, task: &Task) -> bool {
        let rows = self.file(task.source()).rows();
        rows.get(task.nr().index()).is_some_and(Row::is_gone)
    }

    fn check_row_id<'a>(
        &'a self,
        at: LineRef,
        row: &Row,
        carried: &OnceCell<Carried<'a>>,
    ) -> Result<()> {
        if Line::is_blank_text(&row.raw) {
            return Ok(());
        }
        let cur = row.line();
        let tags = cur.tags();
        let (old_id, old_extra) = self.old_ids(row);
        if tags.extra_ids.len() > old_extra {
            return Err(self.second_id(at, row, &tags));
        }
        let Some(id) = tags.id else {
            return Ok(());
        };
        let carried = || carried.get_or_init(|| self.carried());
        if old_id.as_deref() == Some(id) {
            return Ok(());
        }
        if !Id::is_valid(id) {
            return Err(invalid_id(&lossy(id)));
        }
        self.check_taken(at, id, Some(carried()))
    }

    /// The refusal of `id`, which `task` (the one the key or command acted
    /// on) and `others` hold: it counts them, names `others`, and its hint
    /// gives `task` a new id, which clears the refusal of that line. A
    /// task a move paired with the copy an interrupted move left is one
    /// task with that copy: the hint gives the first of `others` a new
    /// id instead, so that the retry finishes the move.
    fn twin_refusal(
        &self,
        id: &[u8],
        task: &Task,
        others: &[LineRef],
    ) -> Error {
        let mut refs = vec![self.snap.ref_of(task)];
        refs.extend(others.iter().filter_map(|&at| self.row_ref(at)));
        if self.halves.paired.contains(task.task_id()) {
            refs.rotate_left(1);
        }
        let text = lossy(id);
        let also = others.iter().map(|&at| self.line_name(at)).collect();
        let said = Clause::Twins(text.clone(), others.len() + 1, also);
        twin_error(&self.snap, Error::new(Code::Ambiguous, said), text, refs)
    }

    /// The id the line had when read and how many extra `id:` tokens.
    fn old_ids(&self, row: &Row) -> (Option<Vec<u8>>, usize) {
        let Some(task) = row.was().and_then(|id| self.snap.task(id)) else {
            return (None, 0);
        };
        let tags = self.snap.tags(task);
        (tags.id.map(<[u8]>::to_vec), tags.extra_ids.len())
    }

    /// Whether typing `id` finds the line `own` (see `finds`).
    fn finds_now(&self, own: LineRef, id: &[u8]) -> bool {
        finds_among(own.source, self.others(own, id, self.held_count(id)))
    }

    /// The other lines that will be written with the id of `task` that
    /// keep it from finding the task (see `finds`); none for a task without
    /// an id. A line that changed its id earlier in the write counts with
    /// its new one.
    fn twins(&self, task: &Task) -> Vec<LineRef> {
        let Some(id) = self.snap.id_text(task) else {
            return Vec::new();
        };
        if self.finds_now(task.line_ref(), id) {
            return Vec::new();
        }
        let mut twins = self.holders(id);
        twins.retain(twin_of(task.line_ref(), source));
        twins
    }

    /// As `Snapshot::twinned`, over the lines that will be written: an id
    /// lsty may write that does not find `task`, so `lsty id` may give the
    /// line a new one.
    pub(super) fn twinned(&self, task: &Task) -> bool {
        let id = self.snap.id_text(task).filter(|id| Id::is_valid(id));
        id.is_some_and(|id| !self.finds_now(task.line_ref(), id))
    }

    /// Refuses `id` for the task `task` when another line carries it, as
    /// a write that gives it is refused: also when it is the id the task
    /// has, which the write would leave as it is.
    pub(super) fn refuse_taken(&self, task: TaskId, id: &[u8]) -> Result<()> {
        let at = self.line_ref(task)?;
        self.check_taken(at, id, None)
    }

    /// Refuses `id` for the line `at` when another line will be written
    /// with it: the edited ones from `carried` when given.
    fn check_taken(
        &self,
        at: LineRef,
        id: &[u8],
        carried: Option<&Carried<'_>>,
    ) -> Result<()> {
        let held = carried.map_or_else(
            || self.held_count(id),
            |carried| self.count_in(carried, id),
        );
        if self.others(at, id, held) == [0, 0] {
            return Ok(());
        }
        let holders = self.holders_by(carried, id);
        let Some(&holder) = holders.iter().find(|&&h| h != at) else {
            return Ok(());
        };
        let text = lossy(id);
        let said = Clause::IdTaken(text.clone(), self.line_name(holder));
        let err = Error::new(Code::IdTaken, said)
            .with_field("taken", Field::Str(text));
        let err = self
            .row_ref(holder)
            .into_iter()
            .fold(err, |err, r| err.with_field("holder", Field::Ref(r)));
        Err(self.with_row_task(err, at))
    }

    fn second_id(&self, at: LineRef, row: &Row, tags: &Tags<'_>) -> Error {
        let id = tags.id.unwrap_or_default();
        let err = self.already_has(at, row.task, id, Words::OneId);
        self.with_row_task(err, at)
    }

    /// `wrong_state`: the row has an id, so it can't take another.
    fn already_has(
        &self,
        at: LineRef,
        task: Option<TaskId>,
        id: &[u8],
        hint: Words,
    ) -> Error {
        let state = task
            .and_then(|i| self.snap.task(i))
            .map_or(State::Todo, Task::state);
        let said = self.line_name(at).of(Of::AlreadyHasId(lossy(id)));
        Error::new(Code::WrongState, said)
            .with_hint(hint)
            .with_field("state", Field::Str(state.as_str().to_owned()))
    }

    fn with_row_task(&self, err: Error, at: LineRef) -> Error {
        self.row_ref(at).into_iter().fold(err, Error::with_task)
    }

    /// The line number a row has now: the one it was read at, or its
    /// place among the lines to be written.
    pub(super) fn row_nr(&self, at: LineRef) -> Option<Nr> {
        match self.row_at(at)?.nr {
            Some(nr) => Some(nr),
            None => Nr::from_index(self.file(at.source).position(at.index)?),
        }
    }

    /// The reference to the line of `at` that errors carry: its line now,
    /// and, as `Snapshot::ref_of` gives, the id that found it as read; a
    /// refused write leaves every line as read, so an added line has none.
    fn row_ref(&self, at: LineRef) -> Option<Ref> {
        let read = self.row_at(at).and_then(Row::was);
        let read = read.and_then(|t| self.snap.task(t));
        Some(Ref {
            nr: self.row_nr(at)?,
            source: at.source,
            id: read.and_then(|t| self.snap.found_id(t)).map(FoundId::text),
        })
    }

    /// The line of `at` as a message names it. A line that was read is
    /// named by the line it was read at; one that was added has no line
    /// in the list read, and the command line names it by its place.
    pub(super) fn row_name(&self, at: LineRef) -> Name {
        let row = self.row_at(at);
        let typed = row
            .and_then(|r| r.handle.clone())
            .or_else(|| Some(at.source.numbered(self.row_nr(at)?)));
        let place = row.and_then(|r| r.nr).map(Place::Read);
        let mut name =
            Name::staged(typed.unwrap_or_default(), at.source, place);
        name.row = StagedRow::Row(at);
        name
    }

    /// Gives `name`, when it names an id, the one its line was read with,
    /// when that finds it. A refused write leaves every line as read, so a
    /// refusal never names a task by an id the write would have given; a
    /// line the write added keeps the one it has, and the name its line.
    pub(super) fn as_read(&self, name: &mut Name) {
        let row = name.row().and_then(|at| self.row_at(at));
        let read = row.and_then(Row::was).and_then(|t| self.snap.task(t));
        if let (Some(task), true) =
            (read, name.id.is_some() || name.staged != Staged::No)
        {
            name.id = self.snap.found_id(task);
        }
        if let Some(row) = row.filter(|r| r.nr.is_none()) {
            name.row = StagedRow::Added(Box::new(Arc::clone(&row.raw)));
        }
    }

    /// The line of `at` named without its id, for a message about the id.
    fn line_name(&self, at: LineRef) -> Name {
        Name {
            staged: Staged::No,
            ..self.row_name(at)
        }
    }

    /// The hint of an undo or redo that would put `id` back after another
    /// writer gave it to the lines that hold it as read.
    pub(super) fn held_by(&self, id: &[u8]) -> Hint {
        let held = self.snap.tasks_with_id(id);
        let names = held.map(|t| self.line_name(t.line_ref())).collect();
        Hint::NowOn(lossy(id), names)
    }

    /// Refuses an id that no line to be written carries, as `no_task`,
    /// and one that several lines of the file a `dep:` on it names carry
    /// (todo.txt's, else done.txt's), as `ambiguous`.
    pub(super) fn check_dep_target(&self, id: &[u8]) -> Result<()> {
        let mut n = self.held_count(id);
        let first = match n {
            [0, 0] => return Err(no_task(id)),
            [0, _] => Source::Done,
            _ => Source::Todo,
        };
        n[slot(first)] -= 1;
        if finds_among(first, n) {
            return Ok(());
        }
        let mut here = self.holders(id);
        here.retain(|at| at.source == first);
        let refs =
            here.into_iter().filter_map(|at| self.row_ref(at)).collect();
        Err(ambiguous(&self.snap, id, refs))
    }

    /// The id a `dep:` on the task `pre` writes, one that finds it: refused
    /// as `ambiguous` when `pre` is twinned, naming its twins, and as
    /// `invalid_value` when lsty may not write it; the hint gives `pre` a
    /// new id, where `lsty id` is not known to refuse it.
    pub(super) fn link_id(&self, pre: TaskId) -> Result<Option<FoundId>> {
        let task = self.snap.task(pre).ok_or_else(gone)?;
        let Some(id) = self.named_id(pre)? else {
            return Ok(None);
        };
        if let Some(found) = self.snap.found_id(task) {
            return Ok(Some(found));
        }
        let hint = renew(&self.snap, task, &Reach::default())
            .map_or_default(Msg::from);
        let text = lossy(id);
        let said: Fail = Invalid::NotAnId(text.clone()).into();
        let err = Error::invalid_named(said, &text, &[Accepted::Id.words()])
            .with_field("field", Field::Str("id".to_owned()));
        Err(err.with_hint(hint).with_task(self.snap.ref_of(task)))
    }

    /// The id of `pre` that a `dep:` names, refused as `ambiguous` when
    /// `pre` is twinned: a `dep:` on it names another line.
    pub(super) fn named_id(&self, pre: TaskId) -> Result<Option<&[u8]>> {
        let task = self.snap.task(pre).ok_or_else(gone)?;
        let Some(id) = self.snap.id_text(task) else {
            return Ok(None);
        };
        let twins = self.twins(task);
        if twins.is_empty() {
            return Ok(Some(id));
        }
        Err(self.twin_refusal(id, task, &twins))
    }

    /// The error for asking a row that has an id for another one.
    pub(super) fn id_kept_error(&self, at: LineRef, have: &[u8]) -> Error {
        let task = self.row_at(at).and_then(|row| row.task);
        let err = self.already_has(at, task, have, Words::IdKept);
        self.with_row_task(err, at)
    }

    /// The ids of the lines that will be written and are not as they were
    /// read; the others are found in the snapshot.
    pub(super) fn edited_ids(&self) -> Vec<Vec<u8>> {
        self.edited_rows()
            .filter_map(|(_, r)| r.line().tags().id.map(<[u8]>::to_vec))
            .collect()
    }
}

/// Refuses an id an agent `chose`: lsty gives agents their ids.
pub(super) fn refuse_agent_id(actor: &Actor, chose: bool) -> Result<()> {
    if !chose || actor.is_human() {
        return Ok(());
    }
    Err(Error::new(Code::InvalidValue, Refusal::AgentIds)
        .with_hint(Words::AgentIds)
        .with_field("field", Field::Str("id".to_owned())))
}

/// Refuses `new`, text an actor wrote over `old`, when it brings an id
/// the line did not have and the actor is an agent.
pub(super) fn check_typed_ids(
    actor: &Actor,
    old: &Line,
    new: &Line,
) -> Result<()> {
    let brought = id_values(new).any(|v| !id_values(old).any(|h| h == v));
    refuse_agent_id(actor, brought)
}

fn id_values(line: &Line) -> impl Iterator<Item = &[u8]> {
    line.tokens().filter(|t| t.is_tag(b"id")).map(|t| t.value)
}

/// The file of a line, for [`twin_of`].
const fn source(at: LineRef) -> Source {
    at.source
}

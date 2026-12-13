//! The id rules of the rule layer, checked for every staged line
//! whichever operation staged it.

use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    mem,
};

use super::{
    env::Actor,
    refs::invalid_id,
    staged::{LineRef, Row},
    tx::{Tx, gone},
};
use crate::{
    errs::{
        Accepted, Clause, Code, Error, Fail, Field, Hint, Invalid, Name, Nr,
        Of, Place, Ref, Refusal, Result, Source, Words, lossy,
    },
    list::{
        FoundId, State, Task, TaskId, ambiguous, expect_arg, finds, looked,
        no_task, twin_error, twin_of,
    },
    todotxt::{Id, Line, Tags, own_id},
};

/// The rows not as read that carry an id: the file and the index into
/// its rows.
type Held = HashMap<Vec<u8>, Vec<LineRef>>;

impl Tx {
    /// Checks the ids of every line that moved or changed.
    pub(super) fn check_ids(&mut self) -> Result<()> {
        self.check_moved()?;
        let held = OnceCell::new();
        for (at, row) in self.edited_rows() {
            self.check_row_id(at, row, &held)?;
        }
        Ok(())
    }

    /// Checks each id of a moved task once, at the first that moved.
    fn check_moved(&mut self) -> Result<()> {
        let mut seen = HashSet::new();
        let crowded = mem::take(&mut self.crowded).into_iter();
        let tasks = crowded.filter_map(|id| self.snap.task(id));
        for task in tasks.filter(|task| self.has_left(task)) {
            if let Some(id) =
                self.snap.id_text(task).filter(|id| seen.insert(*id))
            {
                self.check_not_twinned(task, id)?;
            }
        }
        Ok(())
    }

    /// Whether the line of `task` is gone from its file.
    fn has_left(&self, task: &Task) -> bool {
        let rows = self.file(task.source()).rows();
        rows.get(task.nr().index()).is_some_and(Row::is_gone)
    }

    /// Checks the ids of `row`; `held` is filled at the first new id.
    fn check_row_id(
        &self,
        at: LineRef,
        row: &Row,
        held: &OnceCell<Held>,
    ) -> Result<()> {
        if Line::is_blank_text(&row.raw) {
            return Ok(());
        }
        let cur = Line::parse_shared(&row.raw);
        let tags = cur.tags();
        let (old_id, old_extra) = self.old_ids(row);
        if tags.extra_ids.len() > old_extra {
            return Err(self.second_id(at, row, &tags));
        }
        let Some(id) = tags.id else {
            return Ok(());
        };
        if old_id.as_deref() == Some(id) {
            return Ok(());
        }
        if !Id::is_valid(id) {
            return Err(invalid_id(&lossy(id)));
        }
        let held = held.get_or_init(|| self.held_ids());
        self.check_taken(at, id, held)
    }

    /// Refuses a move that leaves a line with the id of the moved task in
    /// the file it left: the two could not be told apart from a move a
    /// crash left half done, and a retry would write over the moved one.
    fn check_not_twinned(&self, task: &Task, id: &[u8]) -> Result<()> {
        let file = self.file(task.source());
        let others: Vec<LineRef> = self
            .snap
            .tasks_with_id(id)
            .filter(|twin| twin.source() == task.source())
            .filter(|twin| !self.has_left(twin))
            .map(|twin| file.line_ref(twin.nr().index()))
            .collect();
        if others.is_empty() {
            return Ok(());
        }
        Err(self.twin_refusal(id, task, &others))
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
        if self.paired.contains(&task.task_id()) {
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

    pub(super) fn held_ids(&self) -> Held {
        let mut held = Held::new();
        for (at, row) in self.edited_rows() {
            if let Some(id) = self.row_id(row) {
                held.entry(id).or_default().push(at);
            }
        }
        held
    }

    /// Every line that will be written with `id`, in the order of the
    /// rows: those read with it that are as read, found in the snapshot's
    /// id index, and those of `edited` that have it.
    pub(super) fn holders(&self, id: &[u8], edited: &Held) -> Vec<LineRef> {
        let as_read =
            |at: &LineRef| self.row_at(*at).is_some_and(|row| !row.changed());
        let read = self.snap.tasks_with_id(id).map(Task::line_ref);
        let edited = edited.get(id).into_iter().flatten().copied();
        let mut all: Vec<LineRef> =
            read.filter(as_read).chain(edited).collect();
        all.sort_by_key(|at| (at.source, at.index));
        all
    }

    /// The id a row carries. A row as read uses the id the snapshot
    /// found; only a changed row is parsed again.
    pub(super) fn row_id(&self, row: &Row) -> Option<Vec<u8>> {
        looked();
        if row.as_read()
            && let Some(id) = row.task
        {
            return self.id_text(id);
        }
        own_id(&row.raw).map(<[u8]>::to_vec)
    }

    /// The id a name of a row carries: the one the row is written with,
    /// not checked to find the line (`Name::staged` says who does).
    pub(super) fn row_written_id(&self, row: &Row) -> Option<Id> {
        self.row_id(row).and_then(Id::new)
    }

    /// The other lines that will be written with the id of `task` that
    /// keep it from finding the task (see `finds`); none for a task without
    /// an id. A line that changed its id earlier in the write counts with
    /// its new one.
    fn twins(&self, task: &Task) -> Vec<LineRef> {
        let Some(id) = self.snap.id_text(task) else {
            return Vec::new();
        };
        let mut twins = self.holders(id, &self.held_ids());
        twins.retain(twin_of(task.line_ref(), source));
        twins
    }

    /// As `Snapshot::twinned`, over the lines that will be written: an id
    /// lsty may write that does not find `task`, so `lsty id` may give the
    /// line a new one.
    pub(super) fn twinned(&self, task: &Task) -> bool {
        let id = self.snap.id_text(task).filter(|id| Id::is_valid(id));
        id.is_some_and(|id| {
            let held = self.holders(id, &self.held_ids());
            !finds(task.line_ref(), &held, source)
        })
    }

    /// Refuses `id` for the task `task` when another line carries it, as
    /// a write that gives it is refused: also when it is the id the task
    /// has, which the write would leave as it is.
    pub(super) fn refuse_taken(&self, task: TaskId, id: &[u8]) -> Result<()> {
        let at = self.line_ref(task)?;
        self.check_taken(at, id, &self.held_ids())
    }

    fn check_taken(&self, at: LineRef, id: &[u8], held: &Held) -> Result<()> {
        let others = self.holders(id, held);
        let Some(&holder) = others.iter().find(|&&h| h != at) else {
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
        name.row = Some(at);
        name
    }

    /// Gives `name`, when it names an id, the one its line was read with,
    /// when that finds it. A refused write leaves every line as read, so a
    /// refusal never names a task by an id the write would have given; a
    /// line the write added keeps the one it has.
    pub(super) fn as_read(&self, name: &mut Name) {
        let row = name.row.and_then(|at| self.row_at(at));
        let read = row.and_then(Row::was).and_then(|t| self.snap.task(t));
        if let (Some(task), true) = (read, name.id.is_some() || name.staged) {
            name.id = self.snap.found_id(task);
        }
    }

    /// The line of `at` named without its id, for a message about the id.
    fn line_name(&self, at: LineRef) -> Name {
        Name {
            staged: false,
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
        let held = self.holders(id, &self.held_ids());
        let Some(&first) = held.first() else {
            return Err(no_task(id));
        };
        if finds(first, &held, source) {
            return Ok(());
        }
        let here = held.iter().filter(|at| at.source == first.source);
        let refs = here.filter_map(|&at| self.row_ref(at)).collect();
        Err(ambiguous(&self.snap, id, refs))
    }

    /// The id a `dep:` on the task `pre` writes, one that finds it: refused
    /// as `ambiguous` when `pre` is twinned, naming its twins, and as
    /// `invalid_value` when lsty may not write it; the hint gives `pre` a
    /// new id, which `lsty id` then allows.
    pub(super) fn link_id(&self, pre: TaskId) -> Result<Option<FoundId>> {
        let task = self.snap.task(pre).ok_or_else(gone)?;
        let Some(id) = self.named_id(pre)? else {
            return Ok(None);
        };
        if let Some(found) = self.snap.found_id(task) {
            return Ok(Some(found));
        }
        let name = self.snap.name(task, task.handle());
        let hint = Hint::RenewId(name, expect_arg(&self.snap, task));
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

    /// Whether a line of either file that will be written carries `id`.
    pub(super) fn holds_id(&self, id: &[u8]) -> bool {
        !self.holders(id, &self.held_ids()).is_empty()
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
            .filter_map(|(_, r)| {
                Line::parse_shared(&r.raw).tags().id.map(<[u8]>::to_vec)
            })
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

/// The file of a line, for [`finds`].
const fn source(at: LineRef) -> Source {
    at.source
}

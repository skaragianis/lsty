//! The id rules of the rule layer, checked for every staged line
//! whichever operation staged it.

use std::{
    cell,
    collections::{BTreeSet, HashMap, HashSet},
    mem,
    rc::Rc,
    sync::Arc,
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
        Of, Place, Ref, Refusal, Result, Source, Staged, StagedRow, Words,
        lossy,
    },
    list::{
        FoundId, State, Task, TaskId, ambiguous, expect_arg, finds, looked,
        no_task, twin_error, twin_of,
    },
    todotxt::{Id, Line, Tags, raw_id},
};

/// The lines that will be written with each id asked about, kept current
/// from the rows each staged file logs as touched: a question costs the
/// rows touched since the last one and the lines of its id, never a pass
/// over the files.
#[derive(Debug, Default)]
pub(super) struct Holders {
    by_id: HashMap<Rc<[u8]>, Bucket>,
    /// The id each touched row is filed under, `None` for one without an
    /// id or removed, and the length of its file's log when it was filed.
    /// A row with no id that was read with none is not filed.
    filed: HashMap<LineRef, Filed>,
    /// How much of the log of each file, the todo file's first, is filed.
    seen: [usize; 2],
    /// Whether a bucket was read: until then, none holds an untouched row.
    asked: bool,
}

/// The id a touched row is filed under, and its file's log length then.
type Filed = (Option<Rc<[u8]>>, usize);

/// The lines of one id: every touched row whose id it is now, and once
/// `read`, every row not touched that was read with it.
#[derive(Debug, Default)]
struct Bucket {
    read: bool,
    lines: Lines,
}

/// Lines in order, the least kept apart: an id on one line, as most are,
/// takes no node of a tree.
#[derive(Debug, Default)]
pub(super) struct Lines {
    least: Option<LineRef>,
    rest: BTreeSet<LineRef>,
}

/// The lines of an id no line carries.
static NONE: Lines = Lines {
    least: None,
    rest: BTreeSet::new(),
};

impl Lines {
    fn insert(&mut self, at: LineRef) {
        match self.least {
            Some(least) if least < at => _ = self.rest.insert(at),
            Some(least) => {
                self.rest.insert(least);
                self.least = Some(at);
            }
            None => self.least = Some(at),
        }
    }

    fn remove(&mut self, at: LineRef) {
        if self.least == Some(at) {
            self.least = self.rest.pop_first();
        } else {
            self.rest.remove(&at);
        }
    }

    pub(super) fn first(&self) -> Option<LineRef> {
        self.least
    }

    pub(super) fn is_empty(&self) -> bool {
        self.least.is_none()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = LineRef> + '_ {
        self.least.into_iter().chain(self.rest.iter().copied())
    }
}

impl Holders {
    /// Takes the row `at` out of the lines of `id`.
    fn take(&mut self, id: &[u8], at: LineRef) {
        if let Some(bucket) = self.by_id.get_mut(id) {
            bucket.lines.remove(at);
        }
    }

    /// Whether the row `at` is filed.
    #[cfg(test)]
    pub(super) fn files(&self, at: LineRef) -> bool {
        self.filed.contains_key(&at)
    }
}

/// The bucket of `id`, a new one when no line was filed with it, and its
/// key: an id is kept once, however many rows are filed with it.
fn bucket<'a>(
    by_id: &'a mut HashMap<Rc<[u8]>, Bucket>,
    id: &[u8],
) -> (Rc<[u8]>, &'a mut Bucket) {
    let key = by_id
        .get_key_value(id)
        .map_or_else(|| Rc::from(id), |(key, _)| Rc::clone(key));
    (Rc::clone(&key), by_id.entry(key).or_default())
}

impl Tx {
    /// Checks the ids of every line that moved or changed.
    pub(super) fn check_ids(&mut self) -> Result<()> {
        self.check_moved()?;
        for (at, row) in self.edited_rows() {
            self.check_row_id(at, row)?;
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

    fn check_row_id(&self, at: LineRef, row: &Row) -> Result<()> {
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
        if old_id.as_deref() == Some(id) {
            return Ok(());
        }
        if !Id::is_valid(id) {
            return Err(invalid_id(&lossy(id)));
        }
        self.check_taken(at, id)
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

    /// Every line that will be written with `id`, in the order of the
    /// rows, the todo file's first: the rows touched since the last
    /// question are filed under the id they have now, and the first
    /// question about `id` adds the rows read with it that no write
    /// touched, found in the snapshot's id index.
    pub(super) fn holders(&self, id: &[u8]) -> cell::Ref<'_, Lines> {
        {
            let mut held = self.holders.borrow_mut();
            self.file_touched(&mut held);
            if !held.by_id.get(id).is_some_and(|bucket| bucket.read) {
                let Holders {
                    by_id,
                    filed,
                    asked,
                    ..
                } = &mut *held;
                *asked = true;
                let (_, bucket) = bucket(by_id, id);
                bucket.read = true;
                let read = self.snap.tasks_with_id(id).map(Task::line_ref);
                read.filter(|at| !filed.contains_key(at))
                    .for_each(|at| bucket.lines.insert(at));
            }
        }
        cell::Ref::map(self.holders.borrow(), |held| {
            held.by_id.get(id).map_or(&NONE, |bucket| &bucket.lines)
        })
    }

    /// Files each row the files logged since the last question that is not
    /// as read under the id it has now. The log is read from its end, so a
    /// row logged again is filed once.
    fn file_touched(&self, held: &mut Holders) {
        for (slot, source) in
            [Source::Todo, Source::Done].into_iter().enumerate()
        {
            let file = self.file(source);
            let end = file.touched().len();
            let log =
                file.touched().get(held.seen[slot]..).unwrap_or_default();
            let rows = log.iter().rev().filter_map(|&index| {
                Some((LineRef { source, index }, file.rows().get(index)?))
            });
            for row in rows {
                self.file_row(held, row, end);
            }
            held.seen[slot] = end;
        }
    }

    /// Files the row `at` under the id it has now, out of the one it was
    /// filed under, or for its first touch, the one it was read with; a
    /// removed row is filed under none. A row filed when its file's log was
    /// `end` long is filed already; one as read that was never filed stays
    /// with the rows read with its id.
    fn file_row(
        &self,
        held: &mut Holders,
        (at, row): (LineRef, &Row),
        end: usize,
    ) {
        let when = held.filed.get(&at).map(|&(_, when)| when);
        if when.map_or_else(|| !row.changed(), |when| when == end) {
            return;
        }
        let now = if row.removed { None } else { self.row_id(row) };
        if !self.unfile(held, (at, row), now.is_some()) {
            return;
        }
        let now = now.map(|id| {
            let (key, bucket) = bucket(&mut held.by_id, id);
            bucket.lines.insert(at);
            key
        });
        held.filed.insert(at, (now, end));
    }

    /// Takes the row `at` out of the lines of the id it is filed under, or
    /// until then the one it was read with, once a bucket is read (until
    /// then, none holds a row as read); says whether the row is to be
    /// filed: it has an id now (`named`), or had one filed or read.
    fn unfile(
        &self,
        held: &mut Holders,
        (at, row): (LineRef, &Row),
        named: bool,
    ) -> bool {
        if let Some((was, _)) = held.filed.remove(&at) {
            if let Some(was) = was {
                held.take(&was, at);
            }
            return true;
        }
        if named && !held.asked {
            return true;
        }
        let read = row.task.and_then(|t| self.snap.task(t));
        let Some(was) = read.and_then(|t| self.snap.id_text(t)) else {
            return named;
        };
        held.take(was, at);
        true
    }

    /// The id a row carries. A row as read uses the id the snapshot
    /// found; only a changed row is parsed again.
    pub(super) fn row_id<'a>(&'a self, row: &'a Row) -> Option<&'a [u8]> {
        looked();
        if row.as_read()
            && let Some(task) = row.task.and_then(|id| self.snap.task(id))
        {
            return self.snap.id_text(task);
        }
        raw_id(&row.raw)
    }

    /// The other lines that will be written with the id of `task` that
    /// keep it from finding the task (see `finds`); none for a task without
    /// an id. A line that changed its id earlier in the write counts with
    /// its new one.
    fn twins(&self, task: &Task) -> Vec<LineRef> {
        let Some(id) = self.snap.id_text(task) else {
            return Vec::new();
        };
        let twin = twin_of(task.line_ref(), source);
        self.holders(id).iter().filter(twin).collect()
    }

    /// As `Snapshot::twinned`, over the lines that will be written: an id
    /// lsty may write that does not find `task`, so `lsty id` may give the
    /// line a new one.
    pub(super) fn twinned(&self, task: &Task) -> bool {
        let id = self.snap.id_text(task).filter(|id| Id::is_valid(id));
        id.is_some_and(|id| {
            !finds(task.line_ref(), self.holders(id).iter(), source)
        })
    }

    /// Refuses `id` for the task `task` when another line carries it, as
    /// a write that gives it is refused: also when it is the id the task
    /// has, which the write would leave as it is.
    pub(super) fn refuse_taken(&self, task: TaskId, id: &[u8]) -> Result<()> {
        let at = self.line_ref(task)?;
        self.check_taken(at, id)
    }

    fn check_taken(&self, at: LineRef, id: &[u8]) -> Result<()> {
        let holder = self.holders(id).iter().find(|&h| h != at);
        let Some(holder) = holder else {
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
        let held = self.holders(id);
        let Some(first) = held.first() else {
            return Err(no_task(id));
        };
        if finds(first, held.iter(), source) {
            return Ok(());
        }
        let here = held.iter().filter(|at| at.source == first.source);
        let refs = here.filter_map(|at| self.row_ref(at)).collect();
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

/// The file of a line, for [`finds`].
const fn source(at: LineRef) -> Source {
    at.source
}

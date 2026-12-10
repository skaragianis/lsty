//! The id rules of the rule layer, checked for every staged line
//! whichever operation staged it.

use std::collections::{HashMap, HashSet};

use super::{
    env::Actor,
    refs::invalid_id,
    staged::{LineRef, Row},
    tx::Tx,
};
use crate::{
    errs::{
        Code, Error, Field, Msg, Name, Nr, Place, Ref, Result, Source, lossy,
    },
    list::{State, Task, TaskId, ambiguous, no_task},
    todotxt::{Id, Line, Tags},
};

/// The rows that carry an id: the file and the index into its rows.
type Held = HashMap<Vec<u8>, Vec<LineRef>>;

impl Tx {
    /// Checks the ids of every line that changed.
    pub(super) fn check_ids(&self) -> Result<()> {
        let mut held: Option<Held> = None;
        for source in [Source::Todo, Source::Done] {
            for (index, row) in self.file(source).rows().iter().enumerate() {
                let at = LineRef { source, index };
                self.check_row_id(at, row, &mut held)?;
            }
        }
        Ok(())
    }

    fn check_row_id(
        &self,
        at: LineRef,
        row: &Row,
        held: &mut Option<Held>,
    ) -> Result<()> {
        if !row.edited() || Line::is_blank_text(&row.raw) {
            return Ok(());
        }
        let cur = Line::parse_shared(&row.raw);
        let tags = cur.tags();
        let (old_id, old_extra) = self.old_ids(row);
        if extra_ids(&tags) > old_extra {
            return Err(self.second_id(at, row, &tags, old_id.as_deref()));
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
        let held = held.get_or_insert_with(|| self.held_ids());
        self.check_taken(at, id, old_id.as_deref(), held)
    }

    /// The id the line had when read and how many extra `id:` tokens.
    fn old_ids(&self, row: &Row) -> (Option<Vec<u8>>, usize) {
        let Some(task) = row.was().and_then(|id| self.snap.task(id)) else {
            return (None, 0);
        };
        let tags = self.snap.tags(task);
        (tags.id.map(<[u8]>::to_vec), extra_ids(&tags))
    }

    fn held_ids(&self) -> Held {
        let mut held = Held::new();
        for (at, id) in self.live_ids() {
            held.entry(id).or_default().push(at);
        }
        held
    }

    /// The id a row carries. A row as read uses the id the snapshot
    /// found; only a changed row is parsed again.
    pub(super) fn row_id(&self, row: &Row) -> Option<Vec<u8>> {
        if row.raw == row.orig
            && let Some(id) = row.task
        {
            return self.id_bytes(id);
        }
        Line::parse_shared(&row.raw).tags().id.map(<[u8]>::to_vec)
    }

    /// The id of the task `id` when `id:<it>` finds that task in the files
    /// as read: one lsty may write, on no other line of its file, nor on
    /// a todo line when the task is done.
    pub(super) fn usable_id(&self, id: TaskId) -> Option<Vec<u8>> {
        let finds = |have: &Vec<u8>| {
            Id::is_valid(have)
                && self.snap.by_id(have).is_ok_and(|t| t.task_id() == id)
        };
        self.id_bytes(id).filter(finds)
    }

    /// Whether `id:<id>` finds the line `at` in the files as written, for
    /// each id of `ids` (see `finds`).
    pub(super) fn id_finder<'a>(
        &'a self,
        ids: &'a HashSet<Vec<u8>>,
    ) -> impl Fn(&[u8], LineRef) -> bool + 'a {
        let mut held: HashMap<&[u8], Vec<LineRef>> = HashMap::new();
        for (id, at) in self.read_with(ids).chain(self.edited_with(ids)) {
            held.entry(id).or_default().push(at);
        }
        move |id, at| finds(held.get(id).map_or(&[], Vec::as_slice), at)
    }

    /// The lines kept as read that carry an id of `ids`: the list has them.
    fn read_with<'a>(
        &'a self,
        ids: &'a HashSet<Vec<u8>>,
    ) -> impl Iterator<Item = (&'a [u8], LineRef)> {
        ids.iter().flat_map(move |id| {
            (self.snap.tasks_with_id(id))
                .filter(|task| self.row(task).is_some_and(|r| !r.changed()))
                .map(|task| {
                    self.file(task.source()).line_ref(task.nr().index())
                })
                .map(move |at| (id.as_slice(), at))
        })
    }

    /// The edited lines that carry an id of `ids`, read again.
    fn edited_with<'a>(
        &'a self,
        ids: &'a HashSet<Vec<u8>>,
    ) -> impl Iterator<Item = (&'a [u8], LineRef)> {
        let sources = [Source::Todo, Source::Done].into_iter();
        sources.filter(|_| !ids.is_empty()).flat_map(move |source| {
            let rows = self.file(source).rows().iter().enumerate();
            rows.filter(|(_, row)| row.edited()).filter_map(
                move |(index, row)| {
                    let id =
                        ids.get(Line::parse_shared(&row.raw).tags().id?)?;
                    Some((id.as_slice(), LineRef { source, index }))
                },
            )
        })
    }

    /// The id of every line that will be written, with its place.
    pub(super) fn live_ids(&self) -> impl Iterator<Item = (LineRef, Vec<u8>)> {
        [Source::Todo, Source::Done]
            .into_iter()
            .flat_map(move |source| {
                let rows = self.file(source).rows().iter().enumerate();
                rows.filter(|(_, row)| !row.removed).filter_map(
                    move |(index, row)| {
                        let id = self.row_id(row)?;
                        Some((LineRef { source, index }, id))
                    },
                )
            })
    }

    fn check_taken(
        &self,
        at: LineRef,
        id: &[u8],
        old_id: Option<&[u8]>,
        held: &Held,
    ) -> Result<()> {
        let others = held.get(id).map_or_default(Vec::as_slice);
        let Some(&holder) = others.iter().find(|&&h| h != at) else {
            return Ok(());
        };
        let text = lossy(id);
        let said = Msg::from(format!("id:{text} is taken by "))
            .and(self.row_name(holder));
        let err = Error::named(Code::IdTaken, said)
            .with_field("taken", Field::Str(text));
        let err = self
            .row_ref(holder, Some(id))
            .into_iter()
            .fold(err, |err, r| err.with_field("holder", Field::Ref(r)));
        Err(self.with_row_task(err, at, old_id))
    }

    fn second_id(
        &self,
        at: LineRef,
        row: &Row,
        tags: &Tags<'_>,
        old_id: Option<&[u8]>,
    ) -> Error {
        let id = tags.id.unwrap_or_default();
        let err = self.already_has(at, row.task, id, "a task has one id");
        self.with_row_task(err, at, old_id)
    }

    /// `wrong_state`: the row has an id, so it can't take another.
    fn already_has(
        &self,
        at: LineRef,
        task: Option<TaskId>,
        id: &[u8],
        hint: &str,
    ) -> Error {
        let state = task
            .and_then(|i| self.snap.task(i))
            .map_or(State::Todo, Task::state);
        let said = self
            .row_name(at)
            .then(format!(" already has id:{}", lossy(id)));
        Error::named(Code::WrongState, said)
            .with_hint(hint)
            .with_field("state", Field::Str(state.as_str().to_owned()))
    }

    fn with_row_task(
        &self,
        err: Error,
        at: LineRef,
        old_id: Option<&[u8]>,
    ) -> Error {
        let row = self.row_ref(at, old_id);
        row.into_iter().fold(err, Error::with_task)
    }

    /// The line number a row has now: the one it was read at, or its
    /// place among the lines to be written.
    pub(super) fn row_nr(&self, at: LineRef) -> Option<Nr> {
        let file = self.file(at.source);
        match file.rows().get(at.index)?.nr {
            Some(nr) => Some(nr),
            None => Nr::from_index(file.position(at.index)?),
        }
    }

    fn row_ref(&self, at: LineRef, id: Option<&[u8]>) -> Option<Ref> {
        Some(Ref {
            nr: self.row_nr(at)?,
            source: at.source,
            id: id.map(lossy),
        })
    }

    /// The line of `at` as a message names it. A line that was read is
    /// named by the line it was read at; one that was added has no line
    /// in the list read, and the command line names it by its place.
    pub(super) fn row_name(&self, at: LineRef) -> Name {
        let row = self.file(at.source).rows().get(at.index);
        let typed = row
            .and_then(|r| r.handle.clone())
            .or_else(|| Some(at.source.numbered(self.row_nr(at)?)));
        let id = row.and_then(|r| self.row_id(r));
        let place = row.and_then(|r| r.nr).map(Place::Read);
        let mut name = Name::new(
            typed.unwrap_or_default(),
            id.as_deref(),
            at.source,
            place,
        );
        name.row = Some((at.source, at.index));
        name
    }

    /// Refuses an id that no line to be written carries, as `no_task`,
    /// and one that several lines of a file carry, as `ambiguous`.
    pub(super) fn check_dep_target(&self, id: &[u8]) -> Result<()> {
        let held: Vec<LineRef> = self
            .live_ids()
            .filter(|(_, held)| *held == id)
            .map(|(at, _)| at)
            .collect();
        if held.is_empty() {
            return Err(no_task(id));
        }
        for source in [Source::Todo, Source::Done] {
            let here = held.iter().filter(|at| at.source == source);
            if here.clone().count() > 1 {
                let refs = here
                    .filter_map(|&at| self.row_ref(at, Some(id)))
                    .collect();
                return Err(ambiguous(id, refs));
            }
        }
        Ok(())
    }

    /// Whether a line of either file that will be written carries `id`.
    pub(super) fn holds_id(&self, id: &[u8]) -> bool {
        self.live_ids().any(|(_, held)| held == id)
    }

    /// The error for asking a row that has an id for another one.
    pub(super) fn id_kept_error(&self, at: LineRef, have: &[u8]) -> Error {
        let row = self.file(at.source).rows().get(at.index);
        let task = row.and_then(|row| row.task);
        let err = self.already_has(at, task, have, "an id is never changed");
        self.with_row_task(err, at, Some(have))
    }

    /// The ids of the lines that will be written and are not as they were
    /// read; the others are found in the snapshot.
    pub(super) fn edited_ids(&self) -> Vec<Vec<u8>> {
        [Source::Todo, Source::Done]
            .into_iter()
            .flat_map(|source| self.file(source).rows().iter())
            .filter(|r| r.edited())
            .filter_map(|r| {
                Line::parse_shared(&r.raw).tags().id.map(<[u8]>::to_vec)
            })
            .collect()
    }
}

fn extra_ids(tags: &Tags<'_>) -> usize {
    tags.extra.iter().filter(|t| t.key == b"id").count()
}

/// Refuses an id an agent `chose`: lsty gives agents their ids.
pub(super) fn refuse_agent_id(actor: &Actor, chose: bool) -> Result<()> {
    if !chose || actor.is_human() {
        return Ok(());
    }
    Err(
        Error::new(Code::InvalidValue, "lsty gives agents their ids")
            .with_hint(
                "leave the id out; read it back with --print-id or --json",
            )
            .with_field("field", Field::Str("id".to_owned())),
    )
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

/// Whether `id:` finds the line `at` among `found`, the lines that carry
/// the id, by the rule of `Snapshot::by_id`: the one line of the todo file
/// that carries it, else the one of the done file.
fn finds(found: &[LineRef], at: LineRef) -> bool {
    let todo = found.iter().filter(|r| r.source == Source::Todo).count();
    let first = found.iter().min_by_key(|r| r.source != Source::Todo);
    todo <= 1 && found.len() - todo <= 1 && first == Some(&at)
}

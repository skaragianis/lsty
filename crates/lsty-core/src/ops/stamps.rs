//! The stamps of a line: what a text edit may not change, and the tags it
//! may not bring: a `dep:` must name a task, and a priority is given by
//! `pri`, not by a `pri:` tag.

use super::{
    cycle::new_deps,
    env::Actor,
    finish::do_hint,
    lifecycle::{emptied, hollowed},
    pri::parse_letter,
    staged::{Path, Row},
    tx::{Tx, gone, run_hint, stamped, wrong_state},
};
use crate::{
    errs::{Code, Error, Field, Msg, Result, Source, lossy},
    list::{State, Task, TaskId},
    todotxt::{Line, Priority},
};

impl Tx {
    /// Checks every line staged on the text path against the line it
    /// replaces, and refuses any write that leaves a task with no text.
    pub(super) fn check_stamps(&self, actor: &Actor) -> Result<()> {
        for source in [Source::Todo, Source::Done] {
            for row in self.file(source).rows() {
                self.check_emptied(row)?;
                self.check_row(row, actor)?;
            }
        }
        Ok(())
    }

    /// Refuses a task that keeps its line but loses its text, whatever
    /// wrote it: only a delete may empty a task.
    fn check_emptied(&self, row: &Row) -> Result<()> {
        let Some(id) = row.task.filter(|_| !row.blanked && row.edited())
        else {
            return Ok(());
        };
        let task = self.snap.task(id).ok_or_else(gone)?;
        if hollowed(self.snap.line(task), &Line::parse_shared(&row.raw)) {
            return Err(emptied(self, id));
        }
        Ok(())
    }

    fn check_row(&self, row: &Row, actor: &Actor) -> Result<()> {
        let Some(cur) = row.edited_line() else {
            return Ok(());
        };
        if row.added {
            new_line_error(&cur)?;
        } else if let Some(id) = row.task {
            self.stamp_error((id, actor), &cur, row.path)?;
        }
        self.check_written_tags(row, &cur)
    }

    /// Refuses a change `cur` makes to the stamps of task `id` that a text
    /// by `actor` on `path` may not make.
    pub(super) fn stamp_error(
        &self,
        (id, actor): (TaskId, &Actor),
        cur: &Line,
        path: Path,
    ) -> Result<()> {
        let handle = self.handle(id);
        let task = self.snap.task(id).ok_or_else(gone)?;
        let old = self.snap.line(task);
        if let Some(hint) =
            self.life_hint(cur, (id, actor), path == Path::Typed)
        {
            return Err(stamped(&self.snap, id, &handle, hint));
        }
        if self.id_fixed(task, cur) {
            let said = (": an id is never changed", Msg::default());
            return Err(self.refused(task, handle, said));
        }
        if old.is_done()
            && old.effective_priority() != cur.effective_priority()
        {
            return Err(self.closed(task));
        }
        Ok(())
    }
}

impl Tx {
    /// The hint for a change of the done mark or, unless the dates are
    /// `typed` text, of a date, if there is one.
    fn life_hint(
        &self,
        cur: &Line,
        (id, actor): (TaskId, &Actor),
        typed: bool,
    ) -> Option<Msg> {
        let old = self.line(id)?;
        let named = || (id, self.typed(id));
        if !old.is_done() && cur.is_done() {
            Some(do_hint(self, actor, id))
        } else if old.is_done() && !cur.is_done() {
            Some(self.reopen_hint(named(), ""))
        } else if typed {
            None
        } else if old.completed() != cur.completed() {
            Some("the completion date is stamped".into())
        } else if old.created() != cur.created() {
            Some("the creation date is stamped".into())
        } else {
            None
        }
    }

    /// Whether `cur` changes the id of `task`, which only a twin may.
    fn id_fixed(&self, task: &Task, cur: &Line) -> bool {
        self.snap
            .id_of(task)
            .is_some_and(|id| cur.tags().id != Some(id))
            && !self.twinned(task)
    }

    /// The refusal of `task`, which `said` follows the name of.
    fn refused(
        &self,
        task: &Task,
        handle: String,
        (said, hint): (&str, Msg),
    ) -> Error {
        let said = self.snap.name(task, handle).then(said);
        wrong_state(&self.snap, task, task.state(), said, hint)
    }

    /// Refuses a `dep:` that names no task and a `pri:` tag, when the
    /// text of `row`, now `cur`, brought it.
    fn check_written_tags(&self, row: &Row, cur: &Line) -> Result<()> {
        for dep in new_deps(row) {
            self.check_dep_target(&dep)?;
        }
        let old = Line::parse_shared(&row.orig);
        match new_pri(&old, cur)? {
            Some(priority) => Err(self.pri_tag_error(row, priority)),
            None => Ok(()),
        }
    }

    /// The refusal of a `pri:` tag the text of `row` brought.
    fn pri_tag_error(&self, row: &Row, priority: Priority) -> Error {
        let Some(id) = row.task else {
            return new_line(
                &format!("a new line can't carry pri:{priority}"),
                Msg::from(format!("give the priority first, as ({priority})")),
            );
        };
        let Some(task) = self.snap.task(id) else {
            return gone();
        };
        // `pri` gives one priority to each task named: the refused one, or
        // under a selection every task of it
        let name = self.typed(id).called();
        let hint = run_hint("pri", [name], &format!(" {priority}"));
        let said = (": a priority isn't set by tag", hint);
        self.refused(task, self.handle(id), said)
    }
}

/// The priority of a `pri:` tag `cur` has and `old` has not; a value that
/// is no letter is refused as the `pri` command refuses it.
fn new_pri(old: &Line, cur: &Line) -> Result<Option<Priority>> {
    let has = |value: &[u8]| {
        old.tokens().any(|t| t.is_tag(b"pri") && t.value == value)
    };
    cur.tokens()
        .find(|t| t.is_tag(b"pri") && !has(t.value))
        .map(|t| parse_letter(&lossy(t.value)))
        .transpose()
}

fn new_line_error(cur: &Line) -> Result<()> {
    if !cur.is_done() {
        return Ok(());
    }
    Err(new_line(
        "a new line can't start as done",
        Msg::from("add it open, then use ").lsty().then("do"),
    ))
}

/// The refusal of a new line, which no task holds yet.
fn new_line(said: &str, hint: Msg) -> Error {
    Error::new(Code::WrongState, said)
        .with_hint(hint)
        .with_field("state", Field::Str(State::Todo.as_str().to_owned()))
}

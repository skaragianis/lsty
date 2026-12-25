//! The stamps of a line: what a text edit may not change, and the tags it
//! may not bring: a `dep:` must name a task, and a priority is given by
//! `pri`, not by a `pri:` tag.

use super::{
    lifecycle::{emptied, hollowed},
    pri::parse_letter,
    staged::{Path, Row},
    tx::{Tx, gone, stamped, wrong_state},
};
use crate::{
    errs::{
        After, Code, Error, Fail, Field, Fixed, Hint, Msg, Of, Refusal,
        Result, Source, Verb, Words, lossy,
    },
    list::{State, Task, TaskId},
    todotxt::{Line, Priority, is_gap},
};

impl Tx {
    /// Checks every line staged on the text path against the line it
    /// replaces, and refuses any write that leaves a task with no text.
    pub(super) fn check_stamps(&self) -> Result<()> {
        for source in [Source::Todo, Source::Done] {
            for row in self.file(source).rows() {
                self.check_emptied(row)?;
                self.check_row(row)?;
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
        if hollowed(self.snap.line(task), &row.line()) {
            return Err(emptied(self, id));
        }
        Ok(())
    }

    fn check_row(&self, row: &Row) -> Result<()> {
        let Some(cur) = row.edited_line() else {
            return Ok(());
        };
        if row.added {
            new_line_error(&cur)?;
        } else if let Some(id) = row.task {
            self.stamp_error(id, &cur, row.path)?;
        }
        self.check_written_tags(row, &cur)
    }

    /// Refuses a change `cur` makes to the stamps of task `id` that a text
    /// on `path` may not make.
    pub(super) fn stamp_error(
        &self,
        id: TaskId,
        cur: &Line,
        path: Path,
    ) -> Result<()> {
        let handle = self.handle(id);
        let task = self.snap.task(id).ok_or_else(gone)?;
        let old = self.snap.line(task);
        if let Some(hint) = self.life_hint(cur, id, path == Path::Typed) {
            return Err(stamped(&self.snap, id, &handle, hint));
        }
        if self.id_fixed(task, cur) {
            let said = (Fixed::IdNeverChanged, Msg::default());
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

/// The first word of the head of `line`, empty without a head.
fn first_word(line: &Line) -> &[u8] {
    line.head()
        .split(|b| is_gap(*b))
        .find(|w| !w.is_empty())
        .unwrap_or_default()
}

/// Whether the stamp `cur` starts with is new and was a word of the text of
/// `old`: it is not the first word of `old`'s head, and `old` reads it at
/// least as often as all of `cur`, so a word typed in front of an equal one
/// is not.
pub(super) fn word_read(old: &Line, cur: &Line) -> bool {
    let count = |text: &[u8], word: &[u8]| {
        text.split(|b| is_gap(*b)).filter(|w| *w == word).count()
    };
    let word = first_word(cur);
    !word.is_empty()
        && word != first_word(old)
        && count(old.description(), word) >= count(cur.raw(), word)
}

/// The hint for a change of a date.
fn date_hint(old: &Line, cur: &Line) -> Option<Hint> {
    if old.completed() != cur.completed() {
        Some(Hint::Words(Words::CompletionStamped))
    } else if old.created() != cur.created() {
        Some(Hint::Words(Words::CreationStamped))
    } else {
        None
    }
}

impl Tx {
    /// The hint for a change of the done mark or, unless the dates are
    /// `typed` text, of a date, if there is one.
    fn life_hint(&self, cur: &Line, id: TaskId, typed: bool) -> Option<Hint> {
        let old = self.line(id)?;
        let task = self.task(id)?;
        let run =
            |verb| self.call_step(verb, (task, self.typed(id)), After::None);
        if !old.is_done() && cur.is_done() {
            Some(if word_read(old, cur) {
                Hint::Words(Words::StampWord)
            } else {
                run(Verb::Do)
            })
        } else if old.is_done() && !cur.is_done() {
            Some(run(Verb::Reopen))
        } else {
            date_hint(old, cur).filter(|_| !typed)
        }
    }

    /// Whether `cur` changes the id of `task`, which only a twin may.
    fn id_fixed(&self, task: &Task, cur: &Line) -> bool {
        self.snap
            .id_text(task)
            .is_some_and(|id| cur.tags().id != Some(id))
            && !self.twinned(task)
    }

    /// The refusal of `task`, which `said` follows the name of.
    fn refused(
        &self,
        task: &Task,
        handle: String,
        (said, hint): (Fixed, Msg),
    ) -> Error {
        let said = self.snap.name(task, handle).of(Of::Fixed(said));
        wrong_state(&self.snap, task, task.state(), said, hint)
    }

    /// Refuses a `dep:` that names no task and a `pri:` tag, when the
    /// text of `row`, now `cur`, brought it.
    fn check_written_tags(&self, row: &Row, cur: &Line) -> Result<()> {
        for dep in self.new_deps(row, cur) {
            self.check_dep_target(&dep)?;
        }
        let old = super::staged::parse(&row.orig);
        match new_pri(&old, cur)? {
            Some(priority) => Err(self.pri_tag_error(row, priority)),
            None => Ok(()),
        }
    }

    /// The refusal of a `pri:` tag the text of `row` brought.
    fn pri_tag_error(&self, row: &Row, priority: Priority) -> Error {
        let Some(id) = row.task else {
            return new_line(
                Refusal::NewLinePriority(priority).into(),
                Hint::PriorityFirst(priority),
            );
        };
        let Some(task) = self.snap.task(id) else {
            return gone();
        };
        let hint = self.call_step(
            Verb::Pri,
            (task, self.typed(id)),
            After::Priority(priority),
        );
        let said = (Fixed::PriorityByTag, hint.into());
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
    Err(new_line(Refusal::NewLineDone.into(), Words::AddOpenThenDo))
}

/// The refusal of a new line, which no task holds yet.
fn new_line(said: Fail, hint: impl Into<Msg>) -> Error {
    Error::new(Code::WrongState, said)
        .with_hint(hint)
        .with_field("state", Field::Str(State::Todo.as_str().to_owned()))
}

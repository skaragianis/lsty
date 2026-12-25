//! The stamps of a line: what a text edit may not change, and the tags it
//! may not bring: a `dep:` must name a task, and a priority is given by
//! `pri`, not by a `pri:` tag.

use super::{
    env::Env,
    finish::unarchived,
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
    pub(super) fn check_stamps(&self, env: &Env<'_>) -> Result<()> {
        for source in [Source::Todo, Source::Done] {
            for row in self.file(source).rows() {
                self.check_emptied(row)?;
                self.check_row(env, row)?;
            }
        }
        Ok(())
    }

    /// Refuses a task that keeps its line but loses its text, whatever
    /// wrote it: only a delete may empty a task. A word of its text that
    /// became a stamp is said as such.
    fn check_emptied(&self, row: &Row) -> Result<()> {
        let Some(id) = row.task.filter(|_| !row.blanked && row.edited())
        else {
            return Ok(());
        };
        let task = self.snap.task(id).ok_or_else(gone)?;
        let (old, cur) = (self.snap.line(task), row.line());
        if !hollowed(old, &cur, row.path) {
            return Ok(());
        }
        Err(if word_read(old, &cur, row.path) {
            self.stamp_word_refusal(id)
        } else {
            emptied(self, id)
        })
    }

    fn check_row(&self, env: &Env<'_>, row: &Row) -> Result<()> {
        let Some(cur) = row.edited_line() else {
            return Ok(());
        };
        if row.added {
            new_line_error(&cur)?;
        } else if let Some(id) = row.task {
            self.stamp_error(env, (&cur, id, row.path))?;
        }
        self.check_written_tags(row, &cur)
    }

    /// Refuses a change `cur` makes to the stamps of task `id` that a text
    /// on `path` may not make.
    fn stamp_error(
        &self,
        env: &Env<'_>,
        (cur, id, path): (&Line, TaskId, Path),
    ) -> Result<()> {
        let handle = self.handle(id);
        let task = self.snap.task(id).ok_or_else(gone)?;
        let old = self.snap.line(task);
        if let Some(hint) = self.life_hint(env, (cur, id, path)) {
            return Err(stamped(&self.snap, id, &handle, hint));
        }
        if word_read(old, cur, path) {
            return Err(self.stamp_word_refusal(id));
        }
        if self.id_fixed(task, cur) {
            let said = (Fixed::IdNeverChanged, None);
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

/// The words of the head of `line`: its done mark, priority and dates.
fn head_words(line: &Line) -> impl Iterator<Item = &[u8]> {
    line.head().split(|b| is_gap(*b)).filter(|w| !w.is_empty())
}

/// Whether the head word `word` of `cur` was a word of the text of `old`
/// on `path`: a text edit (`Text`) or a typed line (`Line`) that puts it in
/// front, where `cur`'s head holds it more often than `old`'s head, and all
/// of `old` holds it at least as often as all of `cur`, so a word typed in
/// front of an equal one is not. A stamp typed as one (`Head`) never is.
fn own(old: &Line, cur: &Line, path: Path, word: &[u8]) -> bool {
    let in_head =
        |line: &Line| head_words(line).filter(|w| *w == word).count();
    let in_text =
        |line: &Line| line.tokens().filter(|t| t.text == word).count();
    let (was, now) = (in_head(old), in_head(cur));
    matches!(path, Path::Text | Path::Line)
        && now > was
        && was + in_text(old) >= now + in_text(cur)
}

/// Whether `cur` changes the stamps of `old` in a way a write on `path`
/// reads a word of the text as: any change on `Text`, one with a word of
/// the task's own text in front on `Line`.
pub(super) fn word_read(old: &Line, cur: &Line, path: Path) -> bool {
    !old.same_stamps(cur)
        && (path == Path::Text
            || head_words(cur).any(|w| own(old, cur, path, w)))
}

impl Tx {
    /// The hint for a change of the done mark, if there is one: a done
    /// mark that was a word of the text is the stamp word.
    fn life_hint(
        &self,
        env: &Env<'_>,
        (cur, id, path): (&Line, TaskId, Path),
    ) -> Option<Msg> {
        let old = self.line(id)?;
        let task = self.task(id)?;
        let run =
            |verb| self.call_step(verb, (task, self.typed(id)), After::None);
        let on = (&*self.snap, &self.keeps, env);
        let renew = |again: &Hint| unarchived(on, again, self.archives);
        let hint = if !old.is_done() && cur.is_done() {
            if own(old, cur, path, b"x") {
                return Some(Words::StampWord.into());
            }
            let again = run(Verb::Do);
            again.as_ref().and_then(renew).or(again)
        } else if old.is_done() && !cur.is_done() {
            run(Verb::Reopen)
        } else {
            return None;
        };
        Some(hint.map_or_default(Msg::from))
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
        (said, hint): (Fixed, Option<Hint>),
    ) -> Error {
        let said = self.snap.name(task, handle).of(Of::Fixed(said));
        wrong_state(&self.snap, task, task.state(), said, hint)
    }

    /// Refuses a `dep:` that names no task and a `pri:` tag, when the
    /// text of `row`, now `cur`, brought it.
    fn check_written_tags(&self, row: &Row, cur: &Line) -> Result<()> {
        for dep in self.new_deps(row, cur) {
            self.check_dep_target(dep)?;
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
        let said = (Fixed::PriorityByTag, hint);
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

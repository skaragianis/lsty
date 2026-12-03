//! The rule layer of text edits: dates, `rec:`, claims and the empty
//! task. Every line staged on the text path passes through it.

use std::io::Write as _;

use super::{
    env::{Actor, Env},
    idrules::check_typed_ids,
    lifecycle::emptied,
    staged::{LineRef, Path, Row},
    tokens::{ENDED_HINT, claim_tokens},
    tx::{Tx, gone, wrong_state},
};
use crate::{
    dates::{self, Date},
    errs::{Code, Error, Field, Msg, Name, Result, Source, lossy},
    list::{Snapshot, Task, TaskId},
    todotxt::{Kind, Line, Rec, TokenView, trim},
};

/// The keys a text may set once; a repeat of one of them is warned about.
pub(super) const SETTABLE_KEYS: [&[u8]; 4] = [b"due", b"t", b"rec", b"pri"];

/// The text of a typed edit: trimmed, one line, with every fuzzy `due:`
/// and `t:` written as a date and the first `rec:` checked.
pub(super) fn edit_text(
    raw: &str,
    action: &str,
    today: Date,
) -> Result<String> {
    let text = edit_line(raw.as_bytes(), action, today)?;
    Ok(lossy(&text))
}

/// [`edit_text`] for bytes, which keeps bytes that are not UTF-8.
pub(super) fn edit_line(
    raw: &[u8],
    action: &str,
    today: Date,
) -> Result<Vec<u8>> {
    let text = trim(raw);
    if text.is_empty() {
        return Err(Error::new(Code::Usage, format!("{action} needs text")));
    }
    if text.iter().any(|b| matches!(b, b'\r' | b'\n')) {
        return Err(super::newline::invalid_text("a task is one line", ""));
    }
    resolve_line(text, today)
}

/// `text` with every `due:` and `t:` written as an ISO date and its first
/// `rec:` checked.
pub(super) fn resolve_line(text: &[u8], today: Date) -> Result<Vec<u8>> {
    let expanded = expand(text, today, true)?;
    check_rec(&Line::parse(&expanded))?;
    Ok(expanded)
}

/// `body` with the first `due:` and the first `t:` written as ISO dates.
pub(super) fn expand_first(body: &str, today: Date) -> Result<Vec<u8>> {
    expand(body.as_bytes(), today, false)
}

fn expand(body: &[u8], today: Date, all: bool) -> Result<Vec<u8>> {
    let line = Line::parse(body);
    let mut seen = [false; 2];
    let mut out = Vec::with_capacity(body.len());
    let mut last = 0;
    for tok in line.tokens().filter(|t| t.kind == Kind::Tag) {
        let Some(slot) = date_slot(tok.key) else {
            continue;
        };
        if std::mem::replace(&mut seen[slot], true) && !all {
            continue;
        }
        let Some(date) = resolve_value(&tok, today)? else {
            continue;
        };
        out.extend_from_slice(body.get(last..tok.start).unwrap_or_default());
        out.extend_from_slice(tok.key);
        write!(out, ":{date}").ok();
        last = tok.start + tok.text.len();
    }
    out.extend_from_slice(body.get(last..).unwrap_or_default());
    Ok(out)
}

const fn date_slot(key: &[u8]) -> Option<usize> {
    match key {
        b"due" => Some(0),
        b"t" => Some(1),
        _ => None,
    }
}

fn resolve_value(tok: &TokenView<'_>, today: Date) -> Result<Option<Date>> {
    let value = lossy(tok.value);
    dates::resolve(&value, today).map_err(|e| {
        let key = lossy(tok.key);
        e.with_field("field", Field::Str(key))
    })
}

/// Refuses a first `rec:` token that is not a recurrence.
pub(super) fn check_rec(line: &Line) -> Result<()> {
    let Some(tok) = line.tokens().find(|t| t.is_tag(b"rec")) else {
        return Ok(());
    };
    if Rec::parse(tok.value).is_some() {
        return Ok(());
    }
    let value = lossy(tok.value);
    let message = format!("not a recurrence: {value}");
    Err(
        Error::invalid_value(message, &value, &["3d, 2w, 1m, 1y, 5b, +1m"])
            .with_field("field", Field::Str("rec".to_owned())),
    )
}

/// The `blocked` error for `task`, as it is in `after`.
pub(super) fn blocked_error(
    after: &Snapshot,
    task: &Task,
    said: Msg,
    hint: &str,
) -> Error {
    let blockers = task
        .blockers()
        .iter()
        .filter_map(|id| after.task(*id))
        .map(|b| after.ref_of(b))
        .collect();
    Error::named(Code::Blocked, said)
        .with_hint(hint)
        .with_field("blockers", Field::Refs(blockers))
}

/// A warning for each single-valued key that `new` has more often than
/// `old`, and more than once: the first one counts.
pub(super) fn repeated_keys(old: &Line, new: &[u8]) -> Vec<Vec<u8>> {
    let new = Line::parse(new);
    let count = |line: &Line, key: &[u8]| {
        line.tokens().filter(|t| t.is_tag(key)).count()
    };
    SETTABLE_KEYS
        .iter()
        .filter(|key| count(&new, key) > count(old, key).max(1))
        .filter_map(|key| new.tokens().find(|t| t.is_tag(key)))
        .map(|first| {
            [b" already has ", first.text, b"; the first one counts"].concat()
        })
        .collect()
}

impl Tx {
    /// Says each warning of [`repeated_keys`] after `name`.
    pub(super) fn say_repeats(&mut self, name: &Name, old: &Line, new: &[u8]) {
        for tail in repeated_keys(old, new) {
            self.note(name.clone().then(tail));
        }
    }

    /// Stages `raw` as the new text of a task on the text path. A human
    /// who ends the work also drops the owners; an edit that empties the
    /// task, or brings an agent's own id, is refused. Returns the line as
    /// staged.
    pub(super) fn set_edited(
        &mut self,
        actor: &Actor,
        id: TaskId,
        raw: Vec<u8>,
    ) -> Result<Vec<u8>> {
        self.set_edited_on(actor, id, raw, Path::Text)
    }

    /// [`Tx::set_edited`] on the given path.
    pub(super) fn set_edited_on(
        &mut self,
        actor: &Actor,
        id: TaskId,
        raw: Vec<u8>,
        path: Path,
    ) -> Result<Vec<u8>> {
        let old = self.line_of(id)?;
        let raw = self.without_claim(actor, id, old, raw)?;
        let new = Line::parse(&raw);
        check_typed_ids(actor, old, &new)?;
        if raw != old.raw() && !new.has_text() {
            return Err(emptied(self, id));
        }
        self.set(id, &raw, path);
        Ok(raw)
    }

    /// `raw` without its owners, when a human ends the work on `id`.
    pub(super) fn without_claim(
        &self,
        actor: &Actor,
        id: TaskId,
        old: &Line,
        raw: Vec<u8>,
    ) -> Result<Vec<u8>> {
        let cur = Line::parse(&raw);
        if !actor.is_human() || !old.tags().underway || cur.tags().underway {
            return Ok(raw);
        }
        let (out, _) = self.remove_where(id, &cur, |t| t.is_tag(b"owner"))?;
        Ok(out.raw().to_vec())
    }

    /// Checks the claim tokens of every edited line against the actor's
    /// rights.
    pub(super) fn check_claims(&mut self, env: &Env<'_>) -> Result<()> {
        let mut started = self.claim_file(&env.actor, Source::Todo)?;
        started.extend(self.claim_file(&env.actor, Source::Done)?);
        self.check_not_blocked(env, &started)
    }

    /// The tasks of one file that an edit starts.
    fn claim_file(
        &self,
        actor: &Actor,
        source: Source,
    ) -> Result<Vec<(LineRef, TaskId)>> {
        let file = self.file(source);
        let mut started = Vec::new();
        for (index, row) in file.rows().iter().enumerate() {
            if let Some(id) = self.claim_row(actor, row)? {
                started.push((file.line_ref(index), id));
            }
        }
        Ok(started)
    }

    /// Refuses an agent's change to a claim. For the human, gives the task
    /// when the edit starts it.
    fn claim_row(&self, actor: &Actor, row: &Row) -> Result<Option<TaskId>> {
        let (Some(id), Some(cur)) = (row.task, row.edited_line()) else {
            return Ok(None);
        };
        let task = self.snap.task(id).ok_or_else(gone)?;
        let old = self.snap.line(task);
        let (was, now) = (claim_tokens(old), claim_tokens(&cur));
        if was == now {
            return Ok(None);
        }
        if actor.is_human() {
            let starts = !old.tags().underway && cur.tags().underway;
            return Ok(starts.then_some(id));
        }
        let ended = |t: &&Vec<u8>| t.starts_with(b"ended:");
        let hint = if was.iter().filter(ended).ne(now.iter().filter(ended)) {
            ENDED_HINT
        } else if now.len() > was.len() {
            "use lsty start"
        } else {
            "use lsty stop"
        };
        let said = self.name(id).then(": a text edit can't change a claim");
        Err(wrong_state(
            &self.snap,
            task,
            task.state(),
            said,
            hint.to_owned(),
        ))
    }

    /// Refuses a start of a task that waits for another.
    fn check_not_blocked(
        &mut self,
        env: &Env<'_>,
        started: &[(LineRef, TaskId)],
    ) -> Result<()> {
        if started.is_empty() {
            return Ok(());
        }
        let after = self.snapshot_after(env);
        for &(line, id) in started {
            let found = self.tasks_after(&after, &[line]);
            let Some(task) = found.first().and_then(|i| after.task(*i)) else {
                continue;
            };
            if task.blocked() {
                return Err(blocked_error(
                    &after,
                    task,
                    self.name(id).then(" is blocked"),
                    "finish what it waits for first",
                ));
            }
        }
        Ok(())
    }

    /// Lets the staged line of `id` lose its `id:`.
    pub(super) fn allow_id_loss(&mut self, id: TaskId) {
        if let Some(row) = self.row_mut(id) {
            row.drops_id = true;
        }
    }
}

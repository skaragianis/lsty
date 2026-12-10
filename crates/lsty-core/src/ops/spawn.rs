//! The next occurrence of a recurring task, and the copy of a line it is
//! built from.

use super::{
    add::drawn_id,
    env::Env,
    ids::Taken,
    lifecycle::is_pri_tag,
    staged::{LineRef, Path},
    tokens::{cut_where, first_of_key, is_claim_tag},
    tx::{Tx, gone},
};
use crate::{
    dates::Date,
    errs::{Code, Error, Field, Msg, Result, Source},
    list::TaskId,
    todotxt::{Line, Parts, Rec, RecUnit, TokenView, build, is_wontdo},
};

/// A fresh open copy of `line`: today's creation date when the
/// configuration asks for one, the priority (restored from `pri:` for a
/// done line, which also leaves its `wontdo:true` behind), and every token
/// but `id:`, `started:` and `owner:` as it was. Dates are left alone.
/// `None` when removing a token would turn a word into a stamp, or the
/// copy would read as done.
pub(crate) fn spawn(env: &Env<'_>, line: &Line) -> Option<Line> {
    let today = env.clock.today().to_string();
    let mut out = Line::parse(build(&Parts {
        priority: if line.is_done() {
            line.restored_priority()
        } else {
            line.priority()
        },
        created: env.config.include_creation.then_some(today.as_str()),
        description: line.description(),
        ..Parts::default()
    }));
    if line.is_done() {
        out = cut_where(&out, |t| is_pri_tag(t) || is_wontdo(t))?.0;
    }
    let (open, _) = cut_where(&out, is_structure_tag)?;
    (!open.is_done()).then_some(open)
}

fn is_structure_tag(tok: &TokenView<'_>) -> bool {
    tok.is_tag(b"id") || is_claim_tag(tok)
}

/// A spawn whose message waits for its final line number.
pub(super) struct Pending {
    at: usize,
    line: LineRef,
    next: Line,
}

/// Makes the next occurrence of the task `id`, which `do` is completing,
/// and stages it: directly below the task, or at the end of the todo file
/// for a task of the done file. A task without a valid `rec:` says why
/// it makes none, and so does one that `done` shows finished as won't do,
/// which ends the series. The spawn it makes is returned, to be said once
/// its line number is final.
pub(super) fn spawn_next(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    done: &Line,
    taken: &mut Taken,
) -> Result<Option<Pending>> {
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task);
    let Some(rec) = line.tags().rec else {
        if first_of_key(line, b"rec").is_some() {
            let said = " has a bad rec: value; no next occurrence";
            tx.note(tx.name(id).then(said));
        }
        return Ok(None);
    };
    if done.has_wontdo() {
        tx.note(tx.name(id).then(" has rec:; the series ended"));
        return Ok(None);
    }
    let (source, after) = (task.source(), task.nr().index() + 1);
    let origin = tx.snapshot().ref_of(task);
    let Some(copy) = spawn(env, line) else {
        let said = " has rec:; its next would read as done; no next occurrence";
        tx.note(tx.name(id).then(said));
        return Ok(None);
    };
    let next = advanced(&copy, rec, env.clock.today())
        .map_err(|e| e.with_task(origin))?;
    let raw = drawn_id(tx, env, taken, &next)?;
    let next = Line::parse_shared(&raw);
    let at = match source {
        Source::Done => tx.append(Source::Todo, raw, Path::Action),
        Source::Todo => tx.insert(source, after, raw, Path::Action),
    };
    tx.spawned.push(at);
    let pending = Pending {
        at: tx.messages.len(),
        line: at,
        next,
    };
    tx.did(Msg::default());
    Ok(Some(pending))
}

/// Writes the messages of the spawns, now that their line numbers are
/// final.
pub(super) fn say_nexts(tx: &mut Tx, pending: Vec<Pending>) -> Result<()> {
    for Pending { at, line, next } in pending {
        let tags = next.tags();
        let name = tx.written_name(line)?;
        let note = match (tags.due, tags.threshold) {
            (Some(due), _) => format!("due {due}"),
            (None, threshold) => {
                format!("from {}", threshold.unwrap_or_default())
            }
        };
        if let Some(slot) = tx.messages.get_mut(at) {
            *slot = Msg::next_added(name, next.text(), &note);
        }
    }
    Ok(())
}

/// `line` with `due:` and `t:` moved on by `rec`. The base is today, or
/// for a strict recurrence the old date; the lead time of `t:` is kept
/// in days.
fn advanced(line: &Line, rec: Rec, today: Date) -> Result<Line> {
    let tags = line.tags();
    let due = tags.due.and_then(Date::parse);
    let thr = tags.threshold.and_then(Date::parse);
    let step = |old: Date| -> Result<Date> {
        let base = if rec.strict { old } else { today };
        moved(base, rec)
    };
    if let Some(due) = due {
        let new = step(due)?;
        let line = with_date(line, b"due", new);
        let Some(thr) = thr else {
            return Ok(line);
        };
        let lead = thr.add(due.days_until(new), RecUnit::Day);
        return Ok(with_date(&line, b"t", lead.ok_or_else(|| range(rec))?));
    }
    if let Some(thr) = thr {
        return Ok(with_date(line, b"t", step(thr)?));
    }
    Ok(with_date(line, b"due", moved(today, rec)?))
}

fn moved(base: Date, rec: Rec) -> Result<Date> {
    base.add(i32::from(rec.n), rec.unit)
        .ok_or_else(|| range(rec))
}

fn range(rec: Rec) -> Error {
    Error::new(
        Code::InvalidValue,
        "the next occurrence is outside the years 0000 to 9999",
    )
    .with_field("field", Field::Str("rec".to_owned()))
    .with_field("value", Field::Str(rec_text(rec)))
}

fn rec_text(rec: Rec) -> String {
    let plus = if rec.strict { "+" } else { "" };
    format!("{plus}{}{}", rec.n, char::from(rec.unit.letter()))
}

/// `line` with the first `key:` written as `date`, over a bad value if
/// need be, or else appended.
fn with_date(line: &Line, key: &[u8], date: Date) -> Line {
    let text = [key, b":", date.to_string().as_bytes()].concat();
    let replaced =
        first_of_key(line, key).and_then(|at| line.replace_token(at, &text));
    if let Some(done) = replaced {
        return done;
    }
    line.append_token(&text).unwrap_or_else(|_| line.clone())
}

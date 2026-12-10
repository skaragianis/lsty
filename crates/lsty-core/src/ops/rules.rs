//! The rule layer of text edits: dates, `rec:`, claims and the empty
//! task. Every line staged on the text path passes through it.

use std::io::Write as _;

use super::{
    env::{Actor, Env},
    idrules::check_typed_ids,
    lifecycle::blocked_said,
    staged::{LineRef, Path, Row},
    tokens::claim_tokens,
    tx::{Tx, gone, wrong_state},
};
use crate::{
    dates::{self, Date},
    errs::{
        Accepted, Code, Error, Field, First, Fixed, Hint, Invalid, Msg, Name,
        Of, Piece, Ref, Refusal, Result, Token, Words, lossy,
    },
    list::{Snapshot, Task, TaskId},
    todotxt::{Kind, Line, Rec, TokenView, anchored, trim},
};

/// The keys `tag` sets in place.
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
        let failed = Refusal::NeedsText(action.into());
        return Err(Error::new(Code::Usage, failed));
    }
    super::newline::refuse_break(text, Piece::Task, None)?;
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
    let failed = Invalid::NotARecurrence(value.clone()).into();
    Err(
        Error::invalid_value(failed, &value, &[Accepted::Recurrence])
            .with_field("field", Field::Str("rec".to_owned())),
    )
}

/// The `blocked` error for `task`, as it is in `after`, each blocker
/// referred to by `refer`.
pub(super) fn blocked_error(
    after: &Snapshot,
    task: &Task,
    said: Msg,
    refer: &impl Fn(&Task) -> Ref,
) -> Error {
    let blockers = after.blockers_of(task).map(refer).collect();
    Error::new(Code::Blocked, said)
        .with_field("blockers", Field::Refs(blockers))
}

/// The single-value keys that `new` repeats more often than `old`, or
/// whose tag that counts it changes to another of its tags: the tag of
/// each that counts, in the order of their first tags, with the one that
/// counted in `old` when the write put another before it.
pub(super) fn repeated_keys(old: &Line, new: &[u8]) -> Vec<First> {
    let new = Line::parse(new);
    let (before, now) = (old.repeats(), new.repeats());
    let repeats = |extra: &[TokenView<'_>], key: &[u8]| {
        extra.iter().filter(|t| t.key == key).count()
    };
    let first = |t: &TokenView<'_>| !t.ignored(&now);
    let lost = |t: &TokenView<'_>| {
        let had = old.tokens().find(|o| o.is_tag(t.key))?.text;
        (had != t.text && now.iter().any(|e| e.text == had)).then_some(had)
    };
    let tags = new.tokens().filter(|t| t.kind == Kind::Tag && first(t));
    tags.filter_map(|t| {
        let was = lost(&t).map(<[u8]>::to_vec);
        let more = repeats(&now, t.key) > repeats(&before, t.key);
        (was.is_some() || more).then(|| First {
            tag: Token {
                key: t.key.to_vec(),
                text: t.text.to_vec(),
            },
            was,
        })
    })
    .collect()
}

impl Tx {
    /// Says the warning of [`repeated_keys`] after `name`, if there is one.
    pub(super) fn say_repeats(&mut self, name: &Name, old: &Line, new: &[u8]) {
        let firsts = repeated_keys(old, new);
        if !firsts.is_empty() {
            self.note(name.clone().of(Of::FirstCounts(firsts)));
        }
    }

    /// Stages `raw` as the new text of a task on the text path. A human
    /// who ends the work also drops the owners; an edit that empties the
    /// task, or brings an agent's own id, is refused. Returns the line as
    /// staged.
    pub(super) fn set_edited(
        &mut self,
        env: &Env<'_>,
        id: TaskId,
        raw: Vec<u8>,
    ) -> Result<Vec<u8>> {
        self.set_edited_on(env, id, raw, Path::Text)
    }

    /// [`Tx::set_edited`] on the given path. When the owner it drops gives
    /// the text a date in front, the stamps are checked here, on the text
    /// as edited, and the dates of the row are then not.
    pub(super) fn set_edited_on(
        &mut self,
        env: &Env<'_>,
        id: TaskId,
        raw: Vec<u8>,
        path: Path,
    ) -> Result<Vec<u8>> {
        let old = self.line_of(id)?;
        let edited = Line::parse(raw);
        let new = without_claim(env, old, &edited);
        let path = if new.created() == edited.created() {
            path
        } else {
            self.stamp_error((id, &env.actor), &edited, path)?;
            path.min(Path::Typed)
        };
        check_typed_ids(&env.actor, old, &new)?;
        self.set(id, new.raw(), path);
        Ok(new.raw().to_vec())
    }

    /// Checks the claim tokens of every edited line against the actor's
    /// rights, and gives the lines an edit starts.
    pub(super) fn check_claims(
        &self,
        env: &Env<'_>,
    ) -> Result<Vec<(LineRef, TaskId)>> {
        let mut started = Vec::new();
        for (at, row) in self.edited_rows() {
            if let Some(id) = self.claim_row(&env.actor, row)? {
                started.push((at, id));
            }
        }
        Ok(started)
    }

    /// Refuses an agent's change to a claim. For the human, gives the task
    /// when the edit `starts` it.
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
        let ended = |t: &&Vec<u8>| t.starts_with(b"ended:");
        if actor.is_human() {
            let mut claims = now.iter().filter(|t| !ended(t));
            let new = claims.any(|t| !was.contains(t));
            return Ok(starts(task, old, &cur, new).then_some(id));
        }
        let hint = if was.iter().filter(ended).ne(now.iter().filter(ended)) {
            Words::Ended
        } else if now.len() > was.len() {
            Words::Start
        } else {
            Words::Stop
        };
        let said = self.name(id).of(Of::Fixed(Fixed::ClaimByText));
        Err(wrong_state(&self.snap, task, task.state(), said, hint))
    }

    /// Refuses a start of a task that waits for another.
    pub(super) fn check_not_blocked(
        &mut self,
        env: &Env<'_>,
        started: &[(LineRef, TaskId)],
    ) -> Result<()> {
        if started.is_empty() {
            return Ok(());
        }
        let after = self.snapshot_after(env);
        let blocked = started.iter().find_map(|&(line, id)| {
            let found = self.tasks_after(&after, [line]);
            let task = found.first().and_then(|i| after.task(*i))?;
            task.blocked().then_some((id, task))
        });
        let Some((id, task)) = blocked else {
            return Ok(());
        };
        let read = |b: &Task| self.name_read(&after, b);
        let said = blocked_said(&after, task, self.name(id), &|b| read(b).0);
        // Nothing on a cycle can be finished first.
        let hint: Msg = if task.cycle() {
            Words::Unstarted.into()
        } else {
            Hint::Blocked(None).into()
        };
        let err = blocked_error(&after, task, said, &|b| read(b).1);
        Err(err.with_hint(hint))
    }
}

/// Whether `task`, read as `old`, is started by its edit to `cur`: from no
/// claim, or, when it is read blocked, with a `new` claim token, a
/// `started:` or an owner it did not hold.
fn starts(task: &Task, old: &Line, cur: &Line, new: bool) -> bool {
    cur.tags().underway && (!old.tags().underway || (task.blocked() && new))
}

/// `edited` without its owners when a human ends the work `old` held; a
/// text that then starts like a stamp gets today's creation date in front.
pub(super) fn without_claim(env: &Env<'_>, old: &Line, edited: &Line) -> Line {
    let ended = old.tags().underway && !edited.tags().underway;
    if !ended || !env.actor.is_human() {
        return edited.clone();
    }
    anchored(&edited.parts(), env.clock.today_stamp(), |l| {
        l.cut(|t| t.is_tag(b"owner"))
    })
}

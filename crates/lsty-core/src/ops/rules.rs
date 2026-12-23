//! The rule layer of text edits: dates, `rec:`, claims and the empty
//! task. Every line staged on the text path passes through it.

use std::io::Write as _;

use super::{
    claim::other_holder,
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
        Accepted, After, Code, Error, Field, First, Fixed, Hint, Invalid, Msg,
        Name, Of, Piece, Ref, Refusal, Result, Token, Verb, Words, lossy,
    },
    list::{Snapshot, Task, TaskId},
    todotxt::{Firsts, Key, Kind, Line, Rec, TokenView},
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
    let text = raw.trim();
    if text.is_empty() {
        return Err(needs_text(action));
    }
    super::newline::refuse_break(text.as_bytes(), Piece::Task, None)?;
    Ok(lossy(&resolve_line(text.as_bytes(), today)?))
}

/// The refusal of `action` without text.
pub(super) fn needs_text(action: &str) -> Error {
    Error::new(Code::Usage, Refusal::NeedsText(action.into()))
}

/// `text` with every `due:` and `t:` written as an ISO date and its first
/// `rec:` checked.
pub(super) fn resolve_line(text: &[u8], today: Date) -> Result<Vec<u8>> {
    let line = Line::parse(text);
    let expanded = expand(&line, text, today, true)?;
    // a date written over a `due:` or `t:` moves no other token
    check_rec(&line)?;
    Ok(expanded)
}

/// `body` with the first `due:` and the first `t:` written as ISO dates.
pub(super) fn expand_first(body: &[u8], today: Date) -> Result<Vec<u8>> {
    expand(&Line::parse(body), body, today, false)
}

/// `body`, read as `line`, with the first `due:` and `t:`, or `all` of
/// them, written as ISO dates.
fn expand(
    line: &Line,
    body: &[u8],
    today: Date,
    all: bool,
) -> Result<Vec<u8>> {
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

/// The keys with a single value of which the write from `old` to `new`
/// leaves a tag ignored that was not: the tag of each that counts, in the
/// order of the line, with the one that counted in `old` when the write put
/// another before it.
pub(super) fn repeated_keys(old: &Line, new: &Line) -> Vec<First> {
    // The tags up to the first that differs are as they were.
    let mut was = old.of_kind(Kind::Tag);
    let differs =
        |t: TokenView<'_>| was.next().map(|w| w.text) != Some(t.text);
    let Some(equal) = new.of_kind(Kind::Tag).position(differs) else {
        return Vec::new();
    };
    let mut same = Firsts::default();
    let mut now = new.of_kind(Kind::Tag);
    for tag in now.by_ref().take(equal) {
        same.ignores(tag);
    }
    let (mut had, mut counts) = (same.clone(), same);
    let mut now = now.filter(|t| counts.ignores(*t)).peekable();
    if now.peek().is_none() {
        return Vec::new();
    }
    // The ignored tags both lines start with say nothing.
    let was = old.of_kind(Kind::Tag).skip(equal);
    let mut was = was.filter(|t| had.ignores(*t)).peekable();
    while let Some(tag) = now.peek()
        && was.next_if(|w| w.text == tag.text).is_some()
    {
        now.next();
    }
    let (was, now): (Vec<_>, Vec<_>) = (was.collect(), now.collect());
    let mut said = Said::default();
    put_behind(&mut said, &had, &counts, new);
    newly_ignored(&mut said, was, now);
    warnings(said, new)
}

/// What the warning says of each key with a single value: nothing, or the
/// tag that counted before when the write put another before it.
type Said<'a> = [Option<Option<&'a [u8]>>; Key::SINGLE];

/// Notes each key whose tag that counted, `had`, is in `new` behind
/// another.
fn put_behind<'a>(
    said: &mut Said<'a>,
    had: &Firsts<'a>,
    counts: &Firsts<'_>,
    new: &Line,
) {
    for ((said, &had), &counts) in said.iter_mut().zip(&had.0).zip(&counts.0) {
        let other = had.filter(|_| had != counts);
        if other.is_some_and(|h| new.of_kind(Kind::Tag).any(|t| t.text == h)) {
            *said = Some(other);
        }
    }
}

/// Notes each key with a tag ignored `now` that `was` not, a copy of one
/// counting for itself.
fn newly_ignored(
    said: &mut Said<'_>,
    mut was: Vec<TokenView<'_>>,
    mut now: Vec<TokenView<'_>>,
) {
    was.sort_unstable_by_key(|t| t.text);
    now.sort_unstable_by_key(|t| t.text);
    let mut was = was.into_iter().map(|t| t.text).peekable();
    for tag in now {
        while was.next_if(|w| *w < tag.text).is_some() {}
        if was.next_if(|w| *w == tag.text).is_none()
            && let Some(key) = Key::single(tag.key)
        {
            said[key.index()].get_or_insert(None);
        }
    }
}

/// The tag of `new` that counts for each key in `said`, in the order of
/// the line.
fn warnings(mut said: Said<'_>, new: &Line) -> Vec<First> {
    let many = said.iter().flatten().count();
    let first = |tag: TokenView<'_>| {
        let was = said[Key::single(tag.key)?.index()].take()?;
        Some(First {
            tag: Token {
                key: tag.key.to_vec(),
                text: tag.text.to_vec(),
            },
            was: was.map(<[u8]>::to_vec),
        })
    };
    new.of_kind(Kind::Tag)
        .filter_map(first)
        .take(many)
        .collect()
}

impl Tx {
    /// Says the warning of [`repeated_keys`] after `name`, if there is one.
    pub(super) fn say_repeats(&mut self, name: &Name, old: &Line, new: &Line) {
        let firsts = repeated_keys(old, new);
        if !firsts.is_empty() {
            self.note(name.clone().of(Of::FirstCounts(firsts)));
        }
    }

    /// Stages `edited` as the new text of a task on the text path. A human
    /// who ends the work also drops the owners; an edit that empties the
    /// task, or brings an agent's own id, is refused. Returns the line as
    /// staged.
    pub(super) fn set_edited(
        &mut self,
        env: &Env<'_>,
        id: TaskId,
        edited: Line,
    ) -> Result<Line> {
        self.set_edited_on(env, id, edited, Path::Text)
    }

    /// [`Tx::set_edited`] on the given path.
    pub(super) fn set_edited_on(
        &mut self,
        env: &Env<'_>,
        id: TaskId,
        edited: Line,
        path: Path,
    ) -> Result<Line> {
        let old = self.line_of(id)?;
        let new = self.without_claim(env, id, edited)?;
        check_typed_ids(&env.actor, old, &new)?;
        let staged = new.clone();
        self.set_line(id, new, path);
        Ok(staged)
    }

    /// `edited` without its owners when a human ends the work task `id`
    /// held; a text that then starts like a stamp is refused.
    pub(super) fn without_claim(
        &self,
        env: &Env<'_>,
        id: TaskId,
        edited: Line,
    ) -> Result<Line> {
        let ended =
            self.line_of(id)?.tags().underway && !edited.tags().underway;
        if !ended || !env.actor.is_human() {
            return Ok(edited);
        }
        let (cut, _) =
            self.remove_where(id, &edited, |t| t.is_tag(b"owner"))?;
        Ok(cut)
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
        let hint: Msg =
            if was.iter().filter(ended).ne(now.iter().filter(ended)) {
                Words::Ended.into()
            } else {
                let stops = now.len() <= was.len();
                self.claim_hint(actor, (id, task), stops)
            };
        let said = self.name(id).of(Of::Fixed(Fixed::ClaimByText));
        Err(wrong_state(&self.snap, task, task.state(), said, hint))
    }

    /// What an agent runs in place of an edit of the claim of `task`: a
    /// stop when the edit ends or changes it (`stops`), else a start.
    fn claim_hint(
        &self,
        actor: &Actor,
        (id, task): (TaskId, &Task),
        stops: bool,
    ) -> Msg {
        let old = self.snap.line(task);
        let held = !old.is_done()
            && old.tags().underway
            && other_holder(old, actor).is_none();
        // its own: `start` would only say it is underway
        if held && !stops {
            return Msg::default();
        }
        let verb = if stops { Verb::Stop } else { Verb::Start };
        self.call_step(verb, (task, self.typed(id)), After::None)
            .into()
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
        let human = env.actor.is_human();
        let name = |b: &Task| self.name_read(&after, b, human).0;
        let said = blocked_said(&after, task, self.name(id), &name);
        let err =
            blocked_error(&after, task, said, &|b| self.ref_read(&after, b));
        Err(err.with_hint(Hint::Blocked(None)))
    }
}

/// Whether `task`, read as `old`, is started by its edit to `cur`: from no
/// claim, or, when it is read blocked, with a `new` claim token, a
/// `started:` or an owner it did not hold.
fn starts(task: &Task, old: &Line, cur: &Line, new: bool) -> bool {
    cur.tags().underway && (!old.tags().underway || (task.blocked() && new))
}

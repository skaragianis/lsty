//! What `start`, `stop`, `do` and `reopen` share: their flags, the blocked
//! check and the edits of a line's claim and priority tokens.

use super::{
    env::{Actor, Toggle},
    rules::blocked_error,
    tokens::is_claim_tag,
    tx::{Tx, gone, wrong_state},
};
use crate::{
    errs::{Error, Id, Msg, Name, Result, lossy},
    list::{Claim, Snapshot, Task, TaskId},
    todotxt::{Line, TokenView},
};

/// The flags that decide what happens to a claim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClaimOpts {
    /// Take the task over from whoever holds it.
    pub takeover: bool,
}

/// The flags of `do` and `wontdo`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoOpts {
    /// The claim flags.
    pub claim: ClaimOpts,
    /// Complete a task that waits for another.
    pub ignore_blocked: bool,
    /// `--archive` or `--no-archive`.
    pub archive: Toggle,
    /// Finish the task as won't do: with the tag, without a blocked check
    /// and without a next occurrence.
    pub wontdo: bool,
}

/// What a refusal of a blocked task tells to do.
pub(super) const BLOCKED_HINT: &str = "finish what it waits for first";

/// Whether `tok` is a `pri:` tag.
pub(super) fn is_pri_tag(tok: &TokenView<'_>) -> bool {
    tok.is_tag(b"pri")
}

/// Whether `new` has no description where `old` had one.
pub(super) fn hollowed(old: &Line, new: &Line) -> bool {
    old.has_text() && !new.has_text()
}

/// The refusal of a change that would leave a task with no description.
pub(super) fn emptied(tx: &Tx, id: TaskId) -> Error {
    let hint = format!("use lsty del {}", tx.given(id));
    would(tx, id, " would be empty", hint)
}

/// The refusal of a reopen of `line`, the task `id`, whose line would read
/// as done, with the steps that get out.
pub(super) fn read_as_done(
    tx: &Tx,
    actor: &Actor,
    (id, line): (TaskId, &Line),
) -> Error {
    let mut name = tx.name(id).typed(tx.given(id));
    // The refusal leaves the files as read: the id must find the task there.
    name.id = name.id.filter(finds(tx, id));
    let steps = reopen_steps(actor, name, line).map(|s| lossy(&s.cli()));
    would(tx, id, " would read as done", steps.unwrap_or_default())
}

/// Whether an id finds the task `id` in the files as read.
pub(super) fn finds(tx: &Tx, id: TaskId) -> impl Fn(&Id) -> bool {
    let snap = tx.snapshot();
    move |k| snap.by_id(k.as_str()).is_ok_and(|t| t.task_id() == id)
}

/// The refusal that says what the task `id` would become, with `hint`.
fn would(tx: &Tx, id: TaskId, said: &'static str, hint: String) -> Error {
    let Some(task) = tx.task(id) else {
        return gone();
    };
    wrong_state(
        tx.snapshot(),
        task,
        task.state(),
        tx.name(id).then(said),
        hint,
    )
}

/// The `replace` then `reopen` that open the task `name`, whose line `line`
/// would read as done, named as `actor` can run them: by its id when it has
/// one lsty may write and that finds it, else by its line; an agent, who
/// names a task by id, gives one first to a line without one, with the
/// text to paste when no control character in it is drawn as another,
/// else with the `--expect` that named it. None for an agent when the line
/// has an id that does not find it: `lsty id` keeps that id, so only a
/// person, who names a task by line, can reword it.
pub(super) fn reopen_steps(
    actor: &Actor,
    name: Name,
    line: &Line,
) -> Option<Msg> {
    let name = match name.id.clone() {
        Some(id) => name.typed(format!("id:{id}")),
        None if actor.is_human() => name,
        None if line.tags().id.is_some() => return None,
        None => {
            let text = line.text();
            let guard = str::from_utf8(&text)
                .ok()
                .filter(|t| !t.contains(char::is_control))
                .map_or_else(|| "with the --expect you gave".into(), expect);
            let given = name.cli();
            return Some(format!("use lsty id {given} {guard}, then replace and reopen it by that id").into());
        }
    };
    let steps = Msg::from("use lsty replace ")
        .and(name.clone())
        .then(", then lsty reopen ")
        .and(name);
    Some(steps)
}

/// `--expect` and `text`, one word of a shell: in single quotes, each `'`
/// as `'\''`.
fn expect(text: &str) -> String {
    format!("--expect '{}'", text.replace('\'', r"'\''"))
}

/// Refuses a task that waits for another open task, with `hint`.
pub(super) fn refuse_blocked(
    tx: &Tx,
    id: TaskId,
    task: &Task,
    hint: &str,
) -> Result<()> {
    if !task.blocked() {
        return Ok(());
    }
    Err(blocked_refusal(tx.snapshot(), task, tx.name(id), hint))
}

/// The refusal that `task`, named `name`, is blocked as `snap` has it.
pub(super) fn blocked_refusal(
    snap: &Snapshot,
    task: &Task,
    name: Name,
    hint: &str,
) -> Error {
    let said = Msg::from("task ").and(name).then(" is blocked by ");
    let mut said = and_blockers(snap, task, said);
    if task.cycle() {
        said = said.then(" (dependency cycle)");
    }
    blocked_error(snap, task, said, hint)
}

/// `said` and the blockers of `task`, each with its text.
pub(super) fn and_blockers(
    snap: &Snapshot,
    task: &Task,
    mut said: Msg,
) -> Msg {
    for (i, b) in snap.blockers_of(task).enumerate() {
        if i > 0 {
            said = said.then(", ");
        }
        said = said
            .and(snap.name(b, b.nr().to_string()))
            .then(" (")
            .then(snap.line(b).text())
            .then(")");
    }
    said
}

/// `line` with a new claim for `actor`: `started:` at `stamp`, and
/// `owner:` when the actor is an agent. Any `ended:` is dropped.
pub(super) fn with_claim(
    tx: &Tx,
    id: TaskId,
    line: &Line,
    actor: &Actor,
    stamp: &str,
) -> Result<Line> {
    let (bare, _) = tx.remove_where(id, line, is_claim_tag)?;
    let started =
        tx.append_tok(id, &bare, format!("started:{stamp}").as_bytes())?;
    let Actor::Agent(owner) = actor else {
        return Ok(started);
    };
    tx.append_tok(id, &started, format!("owner:{}", owner.as_str()).as_bytes())
}

/// `line` with its `ended:` replaced by one at `stamp`.
pub(super) fn with_end(
    tx: &Tx,
    id: TaskId,
    line: &Line,
    stamp: &str,
) -> Result<Line> {
    let (bare, _) = tx.remove_where(id, line, |t| t.is_tag(b"ended"))?;
    tx.append_tok(id, &bare, format!("ended:{stamp}").as_bytes())
}

/// Refuses an agent that completes a task it has not started; `task` is
/// not marked done.
pub(super) fn refuse_unstarted(
    tx: &Tx,
    actor: &Actor,
    id: TaskId,
    task: &Task,
) -> Result<()> {
    if actor.is_human() || task.claim() != Claim::None {
        return Ok(());
    }
    Err(wrong_state(
        tx.snapshot(),
        task,
        task.state(),
        tx.name(id).then(" is not started"),
        format!("start it first: lsty start {}", tx.given(id)),
    ))
}

/// Says which tasks `id` was blocked by, if it is blocked.
pub(super) fn say_was_blocked(tx: &mut Tx, id: TaskId) {
    let Some(task) = tx.task(id).filter(|i| i.blocked()) else {
        return;
    };
    let snap = tx.snapshot();
    let nrs = snap
        .blockers_of(task)
        .map(|b| snap.name(b, b.nr().to_string()));
    let said = tx.name(id).then(" was blocked by ").and_list(nrs);
    tx.note(said);
}

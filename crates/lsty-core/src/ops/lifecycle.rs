//! What `start`, `stop`, `do` and `reopen` share: their flags, the blocked
//! check and the edits of a line's claim and priority tokens.

use super::{
    env::{Actor, Env, Toggle},
    rules::blocked_error,
    tokens::is_claim_tag,
    tx::{Tx, gone, wrong_state},
};
use crate::{
    errs::{Error, Msg, Name, Result},
    list::{Claim, Snapshot, Task, TaskId},
    todotxt::{Line, anchored},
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

/// Whether `new` has no description where `old` had one.
pub(super) fn hollowed(old: &Line, new: &Line) -> bool {
    old.has_text() && !new.has_text()
}

/// The refusal of a change that would leave a task with no description.
pub(super) fn emptied(tx: &Tx, id: TaskId) -> Error {
    let Some(task) = tx.task(id) else {
        return gone();
    };
    wrong_state(
        tx.snapshot(),
        task,
        task.state(),
        tx.name(id).then(" would be empty"),
        tx.task_hint(("", "del"), id, ""),
    )
}

/// Refuses a task that waits for another open task, with `hint`.
pub(super) fn refuse_blocked(
    tx: &Tx,
    id: TaskId,
    task: &Task,
    hint: impl Into<Msg>,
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
    hint: impl Into<Msg>,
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

/// `line` with a new claim for the actor in place of its old one, and a
/// text that then starts like a stamp given today's creation date.
pub(super) fn with_claim(line: &Line, env: &Env<'_>) -> Line {
    anchored(&line.parts(), env.clock.today_stamp(), |line| {
        claimed(&line.cut(is_claim_tag), env)
    })
}

/// `line` with `started:` now and, when the actor is an agent, its
/// `owner:` appended.
pub(super) fn claimed(line: &Line, env: &Env<'_>) -> Line {
    let started = format!("started:{}", env.clock.stamp());
    let line = line.with_token(started.as_bytes());
    let Actor::Agent(owner) = &env.actor else {
        return line;
    };
    line.with_token(format!("owner:{}", owner.as_str()).as_bytes())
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
        Msg::from("start it first: ")
            .lsty()
            .then("start ")
            .and(tx.name(id).typed(tx.given(id))),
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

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

/// What a refusal of a blocked task that the text starts tells to do.
pub(super) const UNSTARTED_HINT: &str = "write it without started:";

/// Whether `new` has no description where `old` had one.
pub(super) fn hollowed(old: &Line, new: &Line) -> bool {
    old.has_text() && !new.has_text()
}

/// The words after a task a change would leave with no description.
pub(crate) const EMPTIED: &str = " would be empty";

/// The words between a task and the tasks it waits for.
pub(crate) const BLOCKED_BY: &str = " is blocked by ";

/// The words after the blockers of a task on a dependency cycle.
pub(crate) const CYCLE_NOTE: &str = " (dependency cycle)";

/// The refusal of a change that would leave a task with no description.
pub(super) fn emptied(tx: &Tx, id: TaskId) -> Error {
    let Some(task) = tx.task(id) else {
        return gone();
    };
    wrong_state(
        tx.snapshot(),
        task,
        task.state(),
        tx.name(id).then(EMPTIED),
        tx.task_hint(("", "del"), id, ""),
    )
}

/// Refuses a task that waits for another open task, with `hint`, its
/// blockers named `by_actor`.
pub(super) fn refuse_blocked(
    tx: &Tx,
    (id, task): (TaskId, &Task),
    hint: impl Into<Msg>,
    human: bool,
) -> Result<()> {
    if !task.blocked() {
        return Ok(());
    }
    let snap = tx.snapshot();
    let said = blocked_said(snap, task, tx.name(id), &by_actor(snap, human));
    let err = blocked_error(snap, task, said, &|b| snap.ref_of(b));
    Err(err.with_hint(hint))
}

/// What a refusal to start the blocked task `id` tells to do: on a
/// cycle, its `undep_hint`.
pub(super) fn start_hint(tx: &Tx, id: TaskId, human: bool) -> Msg {
    let undep = undep_hint(tx.snapshot(), id, tx.typed(id), human);
    undep.unwrap_or_else(|| BLOCKED_HINT.into())
}

/// For the task `id`, named `task`, on a cycle, where nothing it waits
/// for can be finished first: to take off its `dep:` on each
/// prerequisite that leads back, named `by_actor`. `None` off a cycle.
pub(super) fn undep_hint(
    snap: &Snapshot,
    id: TaskId,
    task: Name,
    human: bool,
) -> Option<Msg> {
    let backs = snap.blockers_back(id).filter_map(|b| snap.task(b));
    let mut backs = backs.map(by_actor(snap, human)).peekable();
    backs.peek()?;
    let hint = Msg::from("use ")
        .lsty()
        .then("undep ")
        .and(task)
        .then(" on");
    Some(backs.fold(hint, |h, b| h.then(" ").and(b)).then(" first"))
}
/// That `task`, named `name`, is blocked as `snap` has it, with each
/// blocker named by `blocker`.
pub(super) fn blocked_said(
    snap: &Snapshot,
    task: &Task,
    name: Name,
    blocker: &impl Fn(&Task) -> Name,
) -> Msg {
    let said = Msg::from("task ").and(name).then(BLOCKED_BY);
    let said = and_blockers(snap, task, said, blocker);
    if task.cycle() {
        return said.then(CYCLE_NOTE);
    }
    said
}

/// A task of `snap` named for an agent by the `id:` that finds it, when
/// lsty takes that id; else, and for the `human`, by its number.
pub(super) fn by_actor(
    snap: &Snapshot,
    human: bool,
) -> impl Fn(&Task) -> Name {
    move |b| {
        let mut name = snap.name(b, String::new());
        name.typed = match &name.id {
            Some(id) if !human && snap.found_id(b).is_some() => {
                ["id:", id.as_str()].concat()
            }
            _ => b.nr().to_string(),
        };
        name
    }
}

/// `said` and the blockers of `task`, each named by `name`, with its text.
pub(super) fn and_blockers(
    snap: &Snapshot,
    task: &Task,
    mut said: Msg,
    name: &impl Fn(&Task) -> Name,
) -> Msg {
    let mut blockers = snap.blockers_of(task).peekable();
    while let Some(b) = blockers.next() {
        let end: &[u8] = if blockers.peek().is_some() {
            b"), "
        } else {
            b")"
        };
        let text = [b" (", &*snap.line(b).text(), end].concat();
        said = said.and(name(b)).then(text);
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
pub(super) fn say_was_blocked(tx: &mut Tx, id: TaskId, human: bool) {
    let Some(task) = tx.task(id).filter(|i| i.blocked()) else {
        return;
    };
    let snap = tx.snapshot();
    let nrs = snap.blockers_of(task).map(by_actor(snap, human));
    let said = tx.name(id).then(" was blocked by ").and_list(nrs);
    tx.note(said);
}

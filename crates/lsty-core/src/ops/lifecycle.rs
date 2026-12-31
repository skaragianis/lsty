//! What `start`, `stop`, `do` and `reopen` share: their flags, the blocked
//! check and the edits of a line's claim and priority tokens.

use std::{cell::Cell, iter};

use super::{
    env::{Actor, Env, Toggle},
    result::renew,
    rules::blocked_error,
    staged::Path,
    tokens::is_claim_tag,
    tx::{Tx, gone, wrong_state},
};
use crate::{
    errs::{
        After, Blocker, Clause, Error, Fixed, Given, Hint, Msg, Name, Of,
        Result, TaskWords, Verb,
    },
    list::{Claim, Reach, Snapshot, Task, TaskId},
    todotxt::{Holds, Line, anchored_line},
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

impl From<ClaimOpts> for Given {
    fn from(opts: ClaimOpts) -> Self {
        Self {
            takeover: opts.takeover,
            archive: None,
        }
    }
}

impl From<DoOpts> for Given {
    fn from(opts: DoOpts) -> Self {
        let archive = match opts.archive {
            Toggle::Config => None,
            Toggle::On => Some(true),
            Toggle::Off => Some(false),
        };
        Self {
            archive,
            ..opts.claim.into()
        }
    }
}

/// Whether `new`, written on `path`, holds less than `old` did: a task keeps
/// its words, and one of tags alone keeps a token (the floor is the line
/// before the write). In a line of white space alone or with tags, an action
/// may leave the white space, and text typed over it must bring a word.
pub(super) fn hollowed(old: &Line, new: &Line, path: Path) -> bool {
    let has = new.holds();
    let blank =
        |held, l: &Line| held == Holds::Nothing && l.tokens().len() > 0;
    // Nothing is above text, so what `old` holds is not asked for then.
    if has == Holds::Text {
        return false;
    }
    let floor = match path {
        Path::Rule | Path::Action
            if blank(has, new) || old.description() == new.description() =>
        {
            Holds::Nothing
        }
        Path::Rule | Path::Action | Path::Text => old.holds(),
        Path::Head | Path::Line => match old.holds() {
            held if blank(held, old) => Holds::Text,
            held => held,
        },
    };
    has < floor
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
        tx.name(id).of(Of::Fixed(Fixed::WouldBeEmpty)),
        tx.step(task, Verb::Del, After::None),
    )
}

/// Refuses a task that waits for another open task, with the `hint` it
/// then builds, its blockers named `by_actor`.
pub(super) fn refuse_blocked(
    tx: &Tx,
    (id, task): (TaskId, &Task),
    hint: impl FnOnce() -> Option<Hint>,
    human: bool,
) -> Result<()> {
    if !task.blocked() {
        return Ok(());
    }
    let snap = tx.snapshot();
    let said = blocked_said(snap, task, tx.name(id), &by_actor(snap, human));
    let err = blocked_error(snap, task, said, &|b| snap.ref_of(b));
    Err(err.with_hint(hint().map_or_default(Msg::from)))
}

/// For the task `from`, named `name`, on a cycle, where nothing it waits
/// for can be finished first: to take off its `dep:` on each
/// prerequisite that leads back ([`undep_step`]).
pub(super) fn undep_hint(
    snap: &Snapshot,
    (from, name): (&Task, Name),
    by: (bool, &Reach),
) -> Option<Hint> {
    let backs = snap.blockers_back(from.task_id());
    let backs = backs.filter_map(|b| snap.task(b));
    undep_step(snap, (from, name), backs, by)
}

/// To cut the link of the task `from`, named `name`, to `to`, with each
/// other that leads `from` back to itself: a write that leaves it on a loop
/// is refused.
pub(super) fn cut_step(
    snap: &Snapshot,
    (from, name): (&Task, Name),
    to: &Task,
    human: bool,
) -> Msg {
    cut_within(snap, (from, name), to, (human, &Reach::default()))
        .map_or_default(Msg::from)
}

/// [`cut_step`] within what `reach` has left for the command.
pub(super) fn cut_within(
    snap: &Snapshot,
    (from, name): (&Task, Name),
    to: &Task,
    by: (bool, &Reach),
) -> Option<Hint> {
    // `to` last, unless it is one of the others
    let left = Cell::new(Some(to));
    let backs = snap.blockers_back(from.task_id()).inspect(|&b| {
        if b == to.task_id() {
            left.set(None);
        }
    });
    let backs = backs.filter_map(|b| snap.task(b));
    let on = backs.chain(iter::from_fn(|| left.take()));
    undep_step(snap, (from, name), on, by)
}

/// To take the `dep:` on each of `on` off the task `from`, named `typed`.
/// An agent names tasks by id alone, and an `undep` on a task whose id is
/// on another line too is refused: the step is first to give the one it
/// cannot name an id that finds it ([`renew`]). `from` among `on` has the
/// id of `typed`, which this write may give it.
pub(super) fn undep_step<'a>(
    snap: &'a Snapshot,
    (from, mut typed): (&'a Task, Name),
    on: impl Iterator<Item = &'a Task>,
    (human, reach): (bool, &Reach),
) -> Option<Hint> {
    // whether a call finds `task` by `name`: by its id where a number does not
    let finds = |task: &Task, name: &mut Name, runs: bool| {
        if human && runs {
            return true;
        }
        let id = name.id.clone().or_else(|| snap.found_id(task));
        if let Some(id) = &id {
            name.typed = format!("id:{id}");
        }
        id.is_some()
    };
    if !finds(from, &mut typed, true) {
        return renew(snap, from, reach);
    }
    // most loops are left by one link
    let mut names = Vec::with_capacity(1);
    for t in on {
        let mut name = snap.name(t, t.handle());
        if t == from {
            name.id.clone_from(&typed.id);
        }
        if !finds(t, &mut name, t.found()) {
            return renew(snap, t, reach);
        }
        names.push(name);
    }
    Some(Hint::Undep(typed, names))
}

/// That `task`, named `name`, is blocked as `snap` has it, with each
/// blocker named by `blocker`.
pub(super) fn blocked_said(
    snap: &Snapshot,
    task: &Task,
    name: Name,
    blocker: &impl Fn(&Task) -> Name,
) -> Msg {
    let blockers = blockers(snap, task, blocker);
    Clause::Blocked(name, blockers, task.cycle()).into()
}

/// A task of `snap` named for an agent by the `id:` that finds it, for
/// the `human` or when no id finds it alone by its number.
pub(super) fn by_actor(
    snap: &Snapshot,
    human: bool,
) -> impl Fn(&Task) -> Name {
    move |b| {
        let typed = id_typed(snap, b, human);
        snap.name(b, typed.unwrap_or_else(|| b.nr().to_string()))
    }
}

/// `name`, of `task` in `snap`, as an agent reads it: by the `id:` that
/// finds the task; as it is for the `human` or when no id finds it alone.
pub(super) fn for_actor(
    snap: &Snapshot,
    task: &Task,
    name: Name,
    human: bool,
) -> Name {
    match id_typed(snap, task, human) {
        Some(typed) => name.typed(typed),
        None => name,
    }
}

/// The `id:` that finds `task` in `snap`, as an agent types it: none for
/// the `human` or when no id finds it alone. A list of blockers makes one
/// for each, so it is made in one piece.
fn id_typed(snap: &Snapshot, task: &Task, human: bool) -> Option<String> {
    let id = snap.found_text(task).filter(|_| !human)?;
    Some(["id:", str::from_utf8(id).ok()?].concat())
}

/// The blockers of `task`, each named by `name`, with its text.
pub(super) fn blockers(
    snap: &Snapshot,
    task: &Task,
    name: &impl Fn(&Task) -> Name,
) -> Vec<Blocker> {
    let blockers = snap.blockers_of(task);
    blockers
        .map(|b| Blocker(name(b), TaskWords::of(snap.line(b))))
        .collect()
}

/// `line` with a new claim for the actor in place of its old one, and a
/// text that then starts like a stamp given today's creation date.
pub(super) fn with_claim(line: &Line, env: &Env<'_>) -> Line {
    anchored_line(line, env.clock.today_stamp(), |line| {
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
/// not marked done. A blocked task is refused as `start` refuses it, as
/// starting it is the next step.
pub(super) fn refuse_unstarted(
    tx: &Tx,
    actor: &Actor,
    (id, task): (TaskId, &Task),
) -> Result<()> {
    if actor.is_human() || task.claim() != Claim::None {
        return Ok(());
    }
    let start = || tx.step(task, Verb::Start, After::None);
    refuse_blocked(tx, (id, task), start, false)?;
    Err(wrong_state(
        tx.snapshot(),
        task,
        task.state(),
        tx.name(id).of(Of::Fixed(Fixed::NotStarted)),
        tx.step(task, Verb::Do, After::None),
    ))
}

//! The call a hint gives: chosen by the checks that call will meet, asked
//! of the task it names, never copied from the call that was refused.

use std::{cell::OnceCell, iter::once};

use super::{
    Actor,
    claim::held_by_other,
    lifecycle::{cut_within, undep_hint},
    moves::{self, Keeps, Reopened, held_back, may_leave_twin},
    refs::Target,
    reopen::reopens_empty,
    result::renew,
    tx::hinted,
};
use crate::{
    errs::{After, Call, Given, Hint, Name, Source, Verb, Words},
    list::{
        Alone, Claim, Opening, Reach, Snapshot, State, Task, TaskId, TaskSet,
        expect_arg,
    },
};

/// Why no call passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A task to start or finish waits for another.
    Blocked,
    /// Another actor holds the task.
    Claimed,
    /// The task would be on a loop of open tasks once open, or with the new
    /// id it needs, and no other line of its file has the one it has.
    Loop,
}

/// The verb of the call that passes the checks of `task` in `snap` when
/// `want` then `after` is wanted, asked in the order the operation asks
/// them by `actor` with the options `given`: a line of the done file is
/// reopened first, or deleted where reopening would empty it, but by `id` when
/// it has an id, which `id` checks in place. A line of the done file whose id
/// is on another staying there is given a new one by `id` before it can
/// move back, but for the half a stopped move left, which moves as it is.
/// `--ignore-blocked` meets no blocked check. With it the line it names:
/// `task`, but where `id` would close a loop the next line with its id.
/// `keeps` is one for every hint of a command.
///
/// # Errors
///
/// Why no call passes: a task to start or finish is blocked, another holds
/// it, or the call, or the new id it needs first, would put it on a loop.
pub fn passing<'s>(
    (snap, keeps): (&'s Snapshot, &Keeps),
    task: &'s Task,
    want: (Verb, After),
    by: (&Actor, Given),
) -> Result<(Verb, &'s Task), Stop> {
    let alone = || alone(&mut snap.opening(), task);
    passing_if((snap, keeps, by), task, want, alone)
}

/// [`passing`], where `alone` says what `task` would be once open.
fn passing_if<'s>(
    (snap, keeps, by): (&'s Snapshot, &Keeps, (&Actor, Given)),
    task: &'s Task,
    (want, after): (Verb, After),
    alone: impl FnOnce() -> Alone,
) -> Result<(Verb, &'s Task), Stop> {
    let verb = own_step(snap, task, (want, after), by)?;
    // a line with an id is never emptied, so no `del` is meant instead
    let verb = if keeps.held(snap, task) {
        Verb::Id
    } else if opens(task, verb) && !matches!(alone(), Alone::Free) {
        return Err(Stop::Loop);
    } else {
        verb
    };
    let task = if verb == Verb::Id {
        snap.to_renew(task, &keeps.reach).ok_or(Stop::Loop)?
    } else {
        task
    };
    Ok((verb, task))
}

/// Whether a reopen of the closed `tasks` in one call is proven to go
/// through: no line left behind has the id of one, and none is on a loop
/// once all are open.
pub fn reopens(snap: &Snapshot, tasks: &[TaskId]) -> bool {
    let keeps = Keeps::default();
    let tasks = tasks.iter().filter_map(|id| snap.task(*id));
    let back =
        |task| held_back((snap, &keeps), task, Source::Todo, |t| t == task);
    tasks.clone().all(|task| back(task) == Some(false))
        && snap
            .opening()
            .together(tasks.map(|task| half_or((snap, &keeps), task)))
}

/// The task a reopen of the closed `task` leaves open: for an archived one
/// the half in the todo file, where an interrupted move left one. The links
/// to its id lead there.
#[inline]
fn half_or<'s>(
    (snap, keeps): (&'s Snapshot, &Keeps),
    task: &'s Task,
) -> &'s Task {
    if !across(snap, task) {
        return task;
    }
    let left = keeps.back(snap, task).filter(|t| !t.is_open());
    left.unwrap_or(task)
}

/// Whether `task` is archived, a line of the todo file has its id, and it or
/// the first such line waits for a task: else neither is on a loop once open,
/// and the half is not looked for.
#[inline]
fn across(snap: &Snapshot, task: &Task) -> bool {
    let waits = |line: &Task| !snap.waits(line).is_empty();
    first_across(snap, task).is_some_and(|first| waits(task) || waits(first))
}

/// The line of the todo file that the links to the id of the archived `task`
/// lead to, when one has it.
#[inline]
fn first_across<'s>(snap: &'s Snapshot, task: &Task) -> Option<&'s Task> {
    let archived = task.source() == Source::Done;
    archived.then(|| snap.ring(task, true).next()).flatten()
}

/// What the closed `task`, which no line beside it holds back, would be once
/// it alone is open. Of an archived one whose id is in the todo file, only the
/// first line there may be on a loop, and only the half of `task` opens.
fn alone(opening: &mut Opening<'_>, task: &Task) -> Alone {
    let snap = opening.snap;
    match first_across(snap, task) {
        None => opening.alone(task),
        // no walk but for the half: it would leave the next unproven
        Some(first) if !first.is_open() && goes_to(snap, task, first) => {
            opening.alone(first)
        }
        Some(_) => Alone::Free,
    }
}

/// Whether `first`, a closed task and the first line of the todo file with the
/// id of the archived `task`, is its half ([`Keeps::back`]), when no line
/// beside `task` holds it back (see [`Keeps::held`]). One with its bytes is.
/// Beside other archived lines no other is, as `task` is then a whole half;
/// alone it has the only copy of its day, and each open line that it may
/// reopen to is a copy.
pub(super) fn goes_to(snap: &Snapshot, task: &Task, first: &Task) -> bool {
    let line = snap.line(task);
    let copies = |other: &&Task| {
        let other = snap.line(other);
        !other.of_other_day(line.day()) && other.copy_of(line)
    };
    line.raw() == snap.line(first).raw()
        || !task.id_beside()
            && snap.ring(task, true).filter(copies).eq([first])
}

/// Whether no link needs the half of the archived `task`, or no other line
/// of its file has the id: the half is found without a look at each line of
/// the id for each task of a call, and a reopen of the others changes no link
/// to it.
#[inline]
fn near(snap: &Snapshot, task: &Task) -> bool {
    !snap.has_links() || snap.next_twin(task).is_none_or(|t| t == task)
}

/// Whether `verb` leaves the closed `task` open.
fn opens(task: &Task, verb: Verb) -> bool {
    matches!(verb, Verb::Reopen | Verb::Restore) && !task.is_open()
}

/// [`passing`] but for the other lines with the id of `task`.
fn own_step(
    snap: &Snapshot,
    task: &Task,
    (want, after): (Verb, After),
    by: (&Actor, Given),
) -> Result<Verb, Stop> {
    // an id, which others share, stays on the line
    let empties = !task.shares_id() && reopens_empty(snap.line(task));
    match (is_closed(snap, task, want, empties), empties) {
        (true, true) => Ok(Verb::Del),
        (true, false) => Ok(Verb::Reopen),
        (false, _) => open_step(snap, task, (want, after), by),
    }
}

/// Whether `want` waits for `task` to be reopened first, or for a line that
/// `empties` when it is, to be deleted.
fn is_closed(snap: &Snapshot, task: &Task, want: Verb, empties: bool) -> bool {
    let archived = task.source() == Source::Done;
    match want {
        Verb::Reopen => true,
        // A line of the todo file is reopened, not restored.
        Verb::Restore => !archived || empties,
        // Of the done file, a line reopening would empty is deleted, any
        // other reopened; one with an id has it checked in place.
        Verb::Id => archived && snap.id_text(task).is_none(),
        Verb::Del | Verb::Do | Verb::Pri => archived,
        // A claim of a done line is changed only once it is open.
        Verb::Start | Verb::Stop => archived || task.state() == State::Done,
    }
}

/// [`passing`] of an open `task`: another's claim refuses an agent without
/// `--takeover` that finishes, deletes, starts or stops it, an agent
/// finishes only what it started, and a blocked task is neither started nor
/// finished but by `--ignore-blocked`.
fn open_step(
    snap: &Snapshot,
    task: &Task,
    (want, after): (Verb, After),
    (actor, given): (&Actor, Given),
) -> Result<Verb, Stop> {
    if refused_for_claim(snap, task, want, (actor, given)) {
        return Err(Stop::Claimed);
    }
    let agent = !actor.is_human();
    let unstarted = agent && task.claim() == Claim::None;
    let step = if want == Verb::Do && unstarted {
        (Verb::Start, After::None)
    } else {
        (want, after)
    };
    if waits(task, step) {
        return Err(Stop::Blocked);
    }
    Ok(step.0)
}

/// Whether `want` of `task` is refused to an agent for another's claim: a
/// finish, delete, start or stop without `--takeover`.
fn refused_for_claim(
    snap: &Snapshot,
    task: &Task,
    want: Verb,
    (actor, given): (&Actor, Given),
) -> bool {
    let checked = match want {
        Verb::Do | Verb::Del | Verb::Start | Verb::Stop => true,
        Verb::Reopen | Verb::Pri | Verb::Id | Verb::Restore => false,
    };
    // only a claimed task is read for who holds it
    let asked = checked && !actor.is_human() && !given.takeover;
    asked
        && task.claim() != Claim::None
        && held_by_other(snap, actor, task).is_some()
}

/// Whether `want` then `after` meets the blocked check of `task`: a start,
/// or a do without `--ignore-blocked`. A stop or a priority of a task on a
/// cycle meets it too: nothing writes such a task but what takes it off.
fn waits(task: &Task, (want, after): (Verb, After)) -> bool {
    match want {
        Verb::Stop | Verb::Pri => task.cycle(),
        Verb::Do | Verb::Start => {
            task.blocked() && after != After::IgnoreBlocked
        }
        Verb::Del | Verb::Reopen | Verb::Id | Verb::Restore => false,
    }
}

/// [`own_step`] of a task of the call of `ids`, which a do of them all takes
/// past the prerequisites in it.
fn own_step_in(
    ids: &TaskSet,
    (snap, task): (&Snapshot, &Task),
    (want, after): (Verb, After),
    by: (&Actor, Given),
) -> Result<Verb, Stop> {
    let past =
        want == Verb::Do && !snap.waits_outside(task, |t| ids.contains(t));
    let after = if past { After::IgnoreBlocked } else { after };
    own_step(snap, task, (want, after), by)
}

/// A task of a call and the target that names it, `None` for the one refused.
pub(super) type Called<'t> = (Option<&'t Target>, &'t Task);

/// `call` when each task of it passes as `want` with all of them in it, and
/// what each is once open is near to find, in an order that runs: as typed, or
/// else with the lines of the todo file first (see [`moves::reopens`]).
fn each_passes<'t>(
    (snap, keeps, by): (&'t Snapshot, &Keeps, (&Actor, Given)),
    (want, after): (Verb, After),
    call: Vec<Called<'t>>,
    lone: &Lone<'t>,
) -> Option<Vec<Called<'t>>> {
    let mut ids = TaskSet::default();
    for (_, task) in &call {
        ids.insert(task.task_id(), snap.tasks().len());
    }
    let named = |t: &Task| ids.contains(t.task_id());
    let reopening = want == Verb::Reopen;
    let mut asks = false;
    // the last line of an id tells whether one stays, so it is asked first
    let passes = call.iter().rev().all(|&(_, task)| {
        own_step_in(&ids, (snap, task), (want, after), by) == Ok(want)
            && match task.source() {
                Source::Todo => {
                    asks = asks || (reopening && may_leave_twin(snap, task));
                    true
                }
                Source::Done => comes_back((snap, keeps), task, named),
            }
    });
    if !passes {
        return None;
    }
    if asks {
        in_order((snap, keeps), call, lone)
    } else {
        Some(call)
    }
}

/// Whether the archived `task` is known to move back with the lines `named`,
/// what it is once open near to find.
fn comes_back(
    (snap, keeps): (&Snapshot, &Keeps),
    task: &Task,
    named: impl Fn(&Task) -> bool,
) -> bool {
    held_back((snap, keeps), task, Source::Todo, named) == Some(false)
        && near(snap, task)
}

/// The `call` of a reopening that may leave twins, in the order known to
/// leave none, if any (see [`each_passes`]).
fn in_order<'t>(
    asked: (&'t Snapshot, &Keeps),
    mut call: Vec<Called<'t>>,
    lone: &Lone<'t>,
) -> Option<Vec<Called<'t>>> {
    let leaves = |call: &[Called<'t>]| {
        if call.len() == 1 {
            return lone.leaves(asked);
        }
        let tasks = call.iter().map(|&(_, task)| task);
        moves::reopens(asked, tasks, lone.held(asked))
    };
    match leaves(&call) {
        Reopened::Runs => return Some(call),
        // past the room no order is known to run
        Reopened::NotKnown => return None,
        Reopened::Twin(_) => {}
    }
    let archived = |(_, task): &Called<'t>| task.source() == Source::Done;
    if call.is_sorted_by_key(archived) {
        return None;
    }
    call.sort_by_key(archived);
    matches!(leaves(&call), Reopened::Runs).then_some(call)
}

/// What reopening the refused line alone leaves, asked once for a hint.
struct Lone<'t> {
    refused: &'t Task,
    left: OnceCell<Reopened<'t>>,
    twinned: OnceCell<bool>,
}

impl<'t> Lone<'t> {
    /// Whether it is a line of the todo file that may leave a twin, while the
    /// room is open to tell.
    fn twinned(&self, (snap, keeps): (&Snapshot, &Keeps)) -> bool {
        *self.twinned.get_or_init(|| {
            !keeps.is_spent()
                && self.refused.source() == Source::Todo
                && may_leave_twin(snap, self.refused)
        })
    }

    /// What to hold back for it of the room while its call is judged.
    fn held(&self, (snap, keeps): (&Snapshot, &Keeps)) -> usize {
        if self.twinned((snap, keeps)) {
            keeps.held_for(snap, self.refused)
        } else {
            0
        }
    }

    fn leaves(&self, (snap, keeps): (&'t Snapshot, &Keeps)) -> Reopened<'t> {
        let ask = || moves::reopens((snap, keeps), once(self.refused), 0);
        *self.left.get_or_init(ask)
    }

    /// The hint its reopening prints when it leaves a twin (see
    /// [`twin_hint`]), where `passed` is that step: a reopening is refused
    /// for a twin it leaves before a loop it closes.
    fn hint(
        &self,
        asked: (&'t Snapshot, &Keeps),
        passed: Result<(Verb, &Task), Stop>,
    ) -> Option<Hint> {
        let reopens =
            matches!(passed, Ok((Verb::Reopen, _)) | Err(Stop::Loop));
        (reopens && self.twinned(asked))
            .then(|| twin_hint(asked, self))
            .flatten()
    }
}

/// What each target of `call` is named, `refused` the one that has no target.
fn names_of(
    snap: &Snapshot,
    call: &[Called<'_>],
    refused: &Name,
) -> Vec<Name> {
    let called = |&(target, task): &Called<'_>| match target {
        Some(t) => t.naming(snap.name(task, String::new())).called(),
        None => refused.clone().called(),
    };
    call.iter().map(called).collect()
}

/// The hint of the call [`passing`] chooses for `refused`, the task a
/// refusal names, as `name` calls it, when `want` then `after` is wanted
/// by `actor`: over `call`, the targets of the call it is one of, when
/// each of them passes as `want` in an order, a do past the prerequisites
/// in it, and none is on a loop once all are open; else of it alone, named
/// even over a selection when the call is another than `want`. On a cycle,
/// where nothing it waits for can be finished first, a do is past its
/// blockers and a start takes off the `dep:` that leads back; that of a
/// closed task which would be on a loop once open cuts it. None passing, the
/// words of why, or nothing where no step is known to work. A reopening of
/// it alone that leaves a twin has the hint of its own refusal.
pub(super) fn step_of<'t>(
    (snap, keeps, by): (&'t Snapshot, &Keeps, (&Actor, Given)),
    want: (Verb, After),
    named: (Name, &'t Task),
    call: Option<Vec<Called<'t>>>,
) -> Option<Hint> {
    let (name, refused) = named;
    let named = (move || name, refused);
    step_in((&mut snap.opening(), keeps, by), want, named, call)
}

/// [`step_of`] that shares the walks of `opening`, and makes the name only
/// for a step that says it.
pub(super) fn step_in<'t>(
    (opening, keeps, by): (&mut Opening<'t>, &Keeps, (&Actor, Given)),
    (want, after): (Verb, After),
    (name, refused): (impl FnOnce() -> Name, &'t Task),
    call: Option<Vec<Called<'t>>>,
) -> Option<Hint> {
    let snap = opening.snap;
    hinted();
    let cycle = want == Verb::Do && refused.cycle();
    let after = if cycle { After::IgnoreBlocked } else { after };
    let (left, twinned) = (OnceCell::new(), OnceCell::new());
    let lone = Lone {
        refused,
        left,
        twinned,
    };
    let each =
        |call| each_passes((snap, keeps, by), (want, after), call, &lone);
    let mut back = None;
    if let Some(call) = call.and_then(each) {
        // asked first: a walk of the call would leave it unproven
        back = opens(refused, want).then(|| alone(opening, refused));
        let tasks = call.iter().map(|&(_, task)| task);
        let closed = tasks.filter(|task| opens(task, want));
        let closed = closed.map(|task| half_or((snap, keeps), task));
        if opening.together(closed) {
            let called = (names_of(snap, &call, &name()), &call[..]);
            return Some(chosen((snap, by), (want, want), called, after));
        }
    }
    let ask = || *back.get_or_insert_with(|| alone(opening, refused));
    let passed = passing_if((snap, keeps, by), refused, (want, after), ask);
    if let Some(hint) = lone.hint((snap, keeps), passed) {
        return Some(hint);
    }
    let (verb, task) = match passed {
        Ok(step) => step,
        Err(stop) => {
            let by = (by.0.is_human(), &keeps.reach);
            return stopped(snap, (name, refused), (stop, back), by);
        }
    };
    let name = name_of(snap, (name, refused), task);
    let name = if verb == want {
        name.alone()
    } else {
        name.own()
    };
    let named = (vec![name], &[(None, task)][..]);
    Some(chosen((snap, by), (verb, want), named, after))
}

/// The step past `stop`, which stops the call for `refused`, called `name`,
/// or the words of why; `back` is what is known of the loop it would be on.
fn stopped(
    snap: &Snapshot,
    (name, refused): (impl FnOnce() -> Name, &Task),
    (stop, back): (Stop, Option<Alone>),
    by: (bool, &Reach),
) -> Option<Hint> {
    match stop {
        Stop::Claimed => Some(Hint::Words(Words::Claimed)),
        Stop::Blocked if refused.cycle() => {
            undep_hint(snap, (refused, name()), by)
        }
        Stop::Blocked => Some(Hint::Blocked(None)),
        Stop::Loop => cut_back(snap, (name, refused), back, by),
    }
}

/// The hint the reopening of `refused` alone, a line of the todo file, prints
/// when it is known to leave a twin in the done file: that takes a new id.
#[cold]
#[inline(never)]
fn twin_hint<'t>(
    (snap, keeps): (&'t Snapshot, &Keeps),
    lone: &Lone<'t>,
) -> Option<Hint> {
    let Reopened::Twin(stays) = lone.leaves((snap, keeps)) else {
        return None;
    };
    renew(snap, stays, &keeps.reach)
}

/// The step that opens the loop the closed `refused`, called `name`, would
/// be on once open: of the two links at its ends, the one the todo file
/// holds is cut. Nothing when it is not known which.
fn cut_back(
    snap: &Snapshot,
    (name, refused): (impl FnOnce() -> Name, &Task),
    back: Option<Alone>,
    by: (bool, &Reach),
) -> Option<Hint> {
    let Some(Alone::Loop(back)) = back else {
        return None;
    };
    // of an archived one only the first line across is on a loop (`alone`)
    let task = first_across(snap, refused).unwrap_or(refused);
    let (from, to) = if task.source() == Source::Todo {
        (task, snap.task(back.first)?)
    } else {
        (snap.task(back.last)?, task)
    };
    if from.source() == Source::Done {
        return None;
    }
    let name = name_of(snap, (name, refused), from);
    cut_within(snap, (from, name), to, by)
}

/// The name of `task` in a step: that of `refused` is called `name`, of
/// another its number.
fn name_of(
    snap: &Snapshot,
    (name, refused): (impl FnOnce() -> Name, &Task),
    task: &Task,
) -> Name {
    if task.task_id() == refused.task_id() {
        name()
    } else {
        snap.name(task, task.handle())
    }
}

/// What the hint of `verb` says after its call when `want` then `after` was
/// wanted: nothing for another verb, which takes its own words, `del …`,
/// `start it first: …`, but `id` in place of the verb keeps it: that call
/// too comes `first`.
fn said_after((verb, want): (Verb, Verb), after: After) -> After {
    if verb == want || verb == Verb::Id {
        after
    } else {
        After::None
    }
}

/// The hint to run `verb` on `named`, then what [`said_after`] keeps of
/// `after`. The call repeats the options given that `verb`
/// takes. An agent's number carries its guard.
fn chosen(
    (snap, (actor, given)): (&Snapshot, (&Actor, Given)),
    (verb, want): (Verb, Verb),
    (names, call): (Vec<Name>, &[Called<'_>]),
    after: After,
) -> Hint {
    let after = said_after((verb, want), after);
    let guards = names
        .iter()
        .zip(call)
        .filter(|(name, _)| !actor.is_human() && !name.by_id)
        .map(|(_, (_, task))| expect_arg(snap, task))
        .collect();
    let step = Call::chosen(verb, names, guards, after).repeating(given);
    if verb == Verb::Start && want != Verb::Start {
        Hint::StartFirst(step)
    } else {
        Hint::Run(step)
    }
}

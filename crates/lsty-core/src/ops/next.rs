//! `next`: the task an agent should work on. Its own underway task comes
//! first, so that a restarted agent resumes; otherwise the first ready
//! task. With a claim, the choice and the claim happen under one lock.

use super::{
    claim::owner_of,
    env::{Actor, Env},
    id::{Pick, own_id},
    ids::Taken,
    lifecycle::{blockers, by_actor, undep_hint, with_claim},
    result::Outcome,
    run::run,
    staged::Path,
    tx::{Tx, gone},
};
use crate::{
    errs::{
        Clause, Count, Fixed, Hint, Msg, Name, Of, Ref, Result, Skip, Source,
        TaskWords, Waits, Words,
    },
    list::{
        FoundId, Lender, Order, Reach, Snapshot, SortField, State, Task,
        TaskId, Wanted,
    },
    priority::Priority,
    query::{Context, Query},
};

/// What the caller is told when nothing is ready: the reasons matching
/// tasks were skipped, in the order blocked, later, claimed.
fn nothing_ready(chosen: &Chosen) -> Msg {
    Clause::NothingReady(vec![
        (chosen.seen.blocked, Skip::Blocked),
        (chosen.seen.later, Skip::Later),
        (chosen.seen.claimed, Skip::Claimed),
    ])
    .into()
}

/// The flags of `next`.
#[derive(Clone, Debug)]
pub struct NextParams {
    /// The tasks to choose among. One that waits hands over what it
    /// waits on, though only the negated terms allow that.
    pub filter: Query,
    /// How the candidates are ordered; the first is chosen.
    pub sort: SortField,
}

/// What the choice saw on the way, and whether it resumed.
#[derive(Debug, Default)]
pub struct Survey {
    /// Underway for another agent, stale and matching the filter, in
    /// file order.
    pub stale: Vec<Ref>,
    /// Open, unclaimed tasks matching the filter that are skipped because
    /// they start later.
    pub later: usize,
    /// Open, unclaimed tasks matching the filter that are blocked.
    pub blocked: usize,
    /// Tasks matching the filter that are underway for another worker and
    /// not stale.
    pub claimed: usize,
    /// The task is already the actor's own claim: no claim is added,
    /// though an id may be.
    pub resumed: bool,
}

/// What a read of `next` found.
#[derive(Debug)]
pub struct Reading {
    /// The lists as read, which `task` points into.
    pub snapshot: Snapshot,
    /// The chosen task, if there is one.
    pub task: Option<TaskId>,
    /// The waiting task the chosen task ranks by, when not itself.
    lender: Option<TaskId>,
    /// What was seen on the way.
    pub seen: Survey,
    /// What to tell the caller.
    pub said: Vec<Msg>,
}

impl Reading {
    /// The waiting task the chosen one ranks by and its letter, named
    /// only when asked: a text answer never needs it.
    pub fn lent_by(&self) -> Option<(Option<Priority>, Ref)> {
        lent_by(&self.snapshot, self.lender)
    }
}

#[cfg(test)]
impl Reading {
    /// What to tell the caller, each command after a bare `lsty`, for
    /// tests; the command line repeats the call's options.
    pub(crate) fn messages(&self) -> Vec<Vec<u8>> {
        self.said.iter().map(Msg::cli).collect()
    }
}

/// What `next` with a claim did.
#[derive(Debug)]
pub struct Started {
    /// What was written; its tasks are the claimed task, if there was one.
    pub outcome: Outcome,
    /// The waiting task the claimed task ranks by, in `outcome.read()`,
    /// when not itself.
    lender: Option<TaskId>,
    /// What was seen on the way.
    pub seen: Survey,
}

impl Started {
    /// The waiting task the claimed one ranks by and its letter, named in
    /// the lists that chose, only when asked.
    pub fn lent_by(&self) -> Option<(Option<Priority>, Ref)> {
        lent_by(self.outcome.read(), self.lender)
    }
}

/// The choice: a task, and what was seen on the way.
#[derive(Debug)]
struct Chosen {
    task: Option<TaskId>,
    /// The waiting task the chosen one ranks by, when not itself.
    lender: Option<TaskId>,
    /// The filter does not match the chosen task: the lender's match
    /// brought it.
    outside: bool,
    /// The own claim does not match the filter.
    mismatch: bool,
    seen: Survey,
}

/// `lender` and its letter, named in `snap`, which chose.
fn lent_by(
    snap: &Snapshot,
    lender: Option<TaskId>,
) -> Option<(Option<Priority>, Ref)> {
    let lender = snap.task(lender?)?;
    Some((snap.line(lender).priority(), snap.ref_of(lender)))
}

/// Reads the lists under shared locks and chooses; nothing is written.
///
/// # Errors
///
/// Whatever reading the lists fails with.
pub fn next_read(env: &Env<'_>, params: &NextParams) -> Result<Reading> {
    let snapshot = env.load()?;
    let chosen = choose(&snapshot, env, params);
    let mut said = Vec::new();
    let task = chosen.task.and_then(|id| snapshot.task(id));
    match task {
        Some(task) => {
            let name = snapshot.name(task, handle_of(&snapshot, task));
            said.extend(self_notes(&snapshot, task, &chosen, &name));
            said.extend(outside_note(&snapshot, &chosen, name));
        }
        None => said.push(nothing_ready(&chosen)),
    }
    said.extend(stale_note(chosen.seen.stale.len()));
    said.extend(filter_notes(&params.filter));
    said.extend(snapshot.warnings_for(task));
    Ok(Reading {
        task: task.map(Task::task_id),
        lender: chosen.lender,
        seen: chosen.seen,
        said,
        snapshot,
    })
}

/// Chooses and claims under one exclusive lock. The caller's own claim is
/// returned again without a change; a task without an id gets one.
///
/// # Errors
///
/// Whatever the operation refuses with.
pub fn next_start(env: &Env<'_>, params: &NextParams) -> Result<Started> {
    let mut seen = Survey::default();
    let mut lender = None;
    let outcome = run(env, "next", false, |tx| {
        let chosen = choose(tx.snapshot(), env, params);
        lender = chosen.lender;
        let planned = plan(tx, env, &chosen);
        seen = chosen.seen;
        for note in filter_notes(&params.filter) {
            tx.say(note);
        }
        planned
    })?;
    Ok(Started {
        outcome,
        lender,
        seen,
    })
}

fn plan(tx: &mut Tx, env: &Env<'_>, chosen: &Chosen) -> Result<()> {
    match chosen.task {
        None => tx.say(nothing_ready(chosen)),
        Some(id) => {
            tx.mark_primary(id)?;
            claim(tx, env, chosen, id)?;
        }
    }
    if let Some(note) = stale_note(chosen.seen.stale.len()) {
        tx.say(note);
    }
    Ok(())
}

fn filter_notes(filter: &Query) -> impl Iterator<Item = Msg> {
    filter
        .warnings()
        .iter()
        .cloned()
        .map(|w| Clause::Fail(w).into())
}

fn claim(
    tx: &mut Tx,
    env: &Env<'_>,
    chosen: &Chosen,
    id: TaskId,
) -> Result<()> {
    let given = own_id(
        tx,
        env,
        id,
        Pick {
            chosen: None,
            taken: &mut Taken::new([]),
        },
    )?;
    if given.is_some() {
        tx.did_last();
    }
    let mut line = tx.current(id).ok_or_else(gone)?;
    let task = tx.task(id).ok_or_else(gone)?;
    let snap = tx.snapshot();
    let text = TaskWords::of(snap.line(task));
    let handle = given
        .as_ref()
        .map_or_else(|| handle_of(snap, task), ToString::to_string);
    let mut name = snap.name(task, task.nr().to_string());
    // the id this write gives it, which a hint then names it by
    name.id = name.id.or_else(|| given.map(FoundId::new));
    let named = name.clone().typed(&handle);
    let mut notes = self_notes(snap, task, chosen, &named);
    notes.extend(outside_note(snap, chosen, named));
    if !chosen.seen.resumed {
        line = with_claim(&line, env);
        let by = Of::StartedBy(env.actor.name().to_owned(), text);
        tx.did(name.typed(handle).of(by));
    }
    tx.set_line(id, line, Path::Action);
    for note in notes {
        tx.say(note);
    }
    Ok(())
}

/// The id of the task when it has one, else its number.
fn handle_of(snap: &Snapshot, task: &Task) -> String {
    snap.ref_of(task)
        .id
        .unwrap_or_else(|| task.nr().to_string())
}

/// What is said about a task that is the caller's own claim.
fn self_notes(
    snap: &Snapshot,
    task: &Task,
    chosen: &Chosen,
    name: &Name,
) -> Vec<Msg> {
    if !chosen.seen.resumed {
        return Vec::new();
    }
    let said = |of| name.clone().of(of);
    let mut notes = vec![said(Of::Resumed(TaskWords::of(snap.line(task))))];
    if task.blocked() {
        notes.push(blocked_note(snap, task, name.clone()));
    }
    if task.later() {
        let until = snap.tags(task).threshold.unwrap_or_default();
        notes.push(said(Of::StartsOn(until.to_owned())));
    }
    if chosen.mismatch {
        notes.push(said(Of::Fixed(Fixed::NoLongerMatches)));
    }
    notes
}

/// Why the chosen task, `named`, comes though the filter does not match
/// it: its lender waits for it.
fn outside_note(snap: &Snapshot, chosen: &Chosen, named: Name) -> Option<Msg> {
    let lender = snap.task(chosen.lender.filter(|_| chosen.outside)?)?;
    let name = snap.name(lender, handle_of(snap, lender));
    Some(name.of(Of::Waits(Waits::Does, vec![named], None)))
}

/// The agent's own `task`, `named`, is blocked by its blockers, by id;
/// then the step it can take: on a cycle, where no blocker can be worked
/// on, to take off its `dep:` on each that leads back, if one is known.
fn blocked_note(snap: &Snapshot, task: &Task, named: Name) -> Msg {
    let name = by_actor(snap, false);
    let blockers = blockers(snap, task, &name);
    let said = named.clone().of(Of::BlockedBy(blockers, task.cycle()));
    if !task.cycle() {
        return said.with(Hint::Words(Words::OwnBlocked));
    }
    let undep = undep_hint(snap, (task, named), (false, &Reach::default()));
    match undep {
        Some(undep) => said.with(undep),
        None => said,
    }
}

fn stale_note(count: usize) -> Option<Msg> {
    (count > 0).then(|| Count::Stale(count).into())
}

/// What a walk over the todo file collects.
struct Scan<'a> {
    actor: &'a Actor,
    params: &'a NextParams,
    ctx: Context<'a>,
    /// The oldest own claim, and whether the filter matches it.
    own: Option<(&'a Task, bool)>,
    seen: Survey,
    /// The first ready task by the sort, ties in file order.
    best: Option<(Order<'a>, &'a Task)>,
    /// The waiting tasks the filter matches.
    wanted: Wanted,
}

fn choose(snap: &Snapshot, env: &Env<'_>, params: &NextParams) -> Chosen {
    let mut scan = Scan {
        actor: &env.actor,
        params,
        ctx: Context::from_clock(env.clock),
        own: None,
        seen: Survey::default(),
        best: None,
        wanted: Wanted::new(params.filter.narrows()),
    };
    for task in snap.in_source(Source::Todo) {
        scan.visit(snap, task);
    }
    scan.finish(snap)
}

impl<'a> Scan<'a> {
    fn visit(&mut self, snap: &'a Snapshot, task: &'a Task) {
        let own = is_own_claim(snap, self.actor, task);
        let matches = self.params.filter.matches(snap, task, &self.ctx);
        if own && self.own.is_none_or(|(held, _)| older(task, held)) {
            self.own = Some((task, matches));
        }
        if !matches {
            return;
        }
        if task.stale() && !own {
            self.seen.stale.push(snap.ref_of(task));
        } else if task.state() == State::Doing && !own {
            self.seen.claimed += 1;
        }
        if task.state() == State::Todo {
            if task.later() {
                self.seen.later += 1;
            }
            if task.blocked() {
                self.seen.blocked += 1;
            } else if !task.later() {
                self.offer(snap, task);
            }
        }
        self.wanted.note(snap, task);
    }

    /// Keeps `task`, which is ready, when it sorts before the best so far.
    fn offer(&mut self, snap: &'a Snapshot, task: &'a Task) {
        let order = snap.order(task, self.params.sort);
        if self.best.as_ref().is_none_or(|(best, _)| order < *best) {
            self.best = Some((order, task));
        }
    }

    /// Whether `own`, a claim the filter does not match, is still the
    /// wanted work: a task the filter matches waits on it.
    fn handed(&self, snap: &Snapshot, own: &Task) -> bool {
        self.params.sort == SortField::Priority
            && self.params.filter.admits(snap, own, &self.ctx)
            && snap.wanted_by(own, &self.wanted)
    }

    fn finish(self, snap: &'a Snapshot) -> Chosen {
        if let Some((own, matches)) = self.own {
            let mismatch = !matches && !self.handed(snap, own);
            let mut seen = self.seen;
            seen.resumed = true;
            return Chosen {
                task: Some(own.task_id()),
                lender: None,
                outside: false,
                mismatch,
                seen,
            };
        }
        let Self {
            seen,
            best,
            params,
            ctx,
            wanted,
            ..
        } = self;
        let best = best.map(|(_, task)| task);
        let ready = |t: &Task, by| {
            t.state() == State::Todo
                && !t.later()
                && match by {
                    Lender::Wanted => params.filter.admits(snap, t, &ctx),
                    Lender::Other => params.filter.matches(snap, t, &ctx),
                }
        };
        let lent = if params.sort == SortField::Priority {
            snap.lent(best, &wanted, &ready)
        } else {
            None
        };
        let outside = lent
            .and_then(|l| snap.task(l.task))
            .is_some_and(|t| !params.filter.matches(snap, t, &ctx));
        Chosen {
            task: lent
                .map_or_else(|| best.map(Task::task_id), |l| Some(l.task)),
            lender: lent.map(|l| l.lender),
            outside,
            mismatch: false,
            seen,
        }
    }
}

fn is_own_claim(snap: &Snapshot, actor: &Actor, task: &Task) -> bool {
    !actor.is_human()
        && task.state() == State::Doing
        && owner_of(snap, task) == actor.name().as_bytes()
}

/// Whether `a` was started before `b`; a bad `started:` is the oldest and
/// ties keep file order.
fn older(a: &Task, b: &Task) -> bool {
    match (a.started(), b.started()) {
        (None, other) => other.is_some(),
        (Some(_), None) => false,
        (Some(x), Some(y)) => x < y,
    }
}

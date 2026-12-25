//! `do` and `wontdo`: complete tasks.

use std::{collections::HashSet, sync::Arc};

use super::{
    Pass,
    claim::{ClaimMode, Guard},
    env::{Actor, Env, Unmarked},
    ids::Taken,
    lifecycle::{DoOpts, refuse_blocked, refuse_unstarted},
    moves::{Halves, Keeps, held_back},
    refs::Target,
    result::{Outcome, renewal},
    run::run,
    spawn::{Pending, say_nexts, spawn_next},
    staged::Path,
    tokens::first_of_key,
    tx::{Tx, gone},
};
use crate::{
    errs::{After, Clause, Hint, Of, Place, Result, Source, TaskWords, Verb},
    list::{Snapshot, State, Task, TaskId, TaskSet},
    todotxt::{Line, Parts, anchored},
};

/// The tag `wontdo` writes.
const WONTDO: &[u8] = b"wontdo:true";

/// What the refusal of the blocked `task` tells to do, by a call that
/// `archives` what it completes or not.
fn do_blocked_hint(
    tx: &Tx,
    env: &Env<'_>,
    task: &Task,
    archives: bool,
) -> Option<Hint> {
    let typed = tx.typed(task.task_id());
    let mut again =
        tx.call_step(Verb::Do, (task, typed), After::IgnoreBlocked)?;
    let snap = tx.snapshot();
    if archives && several_heirs(snap, &again) {
        // what they lead to once all are named is not known
        again = tx.step(task, Verb::Do, After::IgnoreBlocked)?;
    }
    let on = (snap, &tx.keeps, env);
    if let Some(renew) = unarchived(on, &again, archives) {
        return Some(renew);
    }
    // Nothing on a cycle can be finished first.
    if task.cycle() {
        return Some(again);
    }
    Some(Hint::Blocked(Some(Box::new(again))))
}

/// The step before the call `again`, which `archives` what it completes or
/// not, when it cannot archive a task: to give a new id to that one, or to
/// the archived line that its id would name on a loop.
pub(super) fn unarchived(
    (snap, keeps, env): (&Snapshot, &Keeps, &Env<'_>),
    again: &Hint,
    archives: bool,
) -> Option<Hint> {
    if !archives {
        return None;
    }
    let held = held_in((snap, keeps), again)
        .or_else(|| looped_in(snap, env, again))?;
    Some(renewal(snap, held, snap.name(held, held.handle())))
}

/// The tasks that the call `again` moves to the done file: a done one is
/// passed over, and stays.
fn moved_by<'a>(
    snap: &'a Snapshot,
    again: &Hint,
) -> impl Iterator<Item = &'a Task> {
    let names = if let Hint::Run(call) = again {
        call.names()
    } else {
        &[]
    };
    let tasks = names.iter().filter_map(|name| match name.place {
        Some(Place::Read(nr)) => snap.at(name.source, nr),
        _ => None,
    });
    tasks.filter(|t| t.state() != State::Done)
}

/// Each task that the call `again` archives, with the line of the done file
/// that its id names from then on, where that one waits for a task.
fn heirs<'a>(
    snap: &'a Snapshot,
    again: &Hint,
) -> impl Iterator<Item = (&'a Task, &'a Task)> {
    moved_by(snap, again).filter_map(|task| {
        let heir = snap.ring(task, true).next()?;
        (!snap.waits(heir).is_empty()).then_some((task, heir))
    })
}

/// Whether the ids of the tasks that `again` archives name several lines
/// that wait for a task from then on.
fn several_heirs(snap: &Snapshot, again: &Hint) -> bool {
    let mut lines = heirs(snap, again).map(|(_, heir)| heir);
    lines.next().is_some_and(|first| lines.any(|t| t != first))
}

/// The line of the done file that the call `again` is refused for: the id of
/// the task it archives names it from then on, on a loop. The half of that
/// task is written over, and is the task.
fn looped_in<'a>(
    snap: &'a Snapshot,
    env: &Env<'_>,
    again: &Hint,
) -> Option<&'a Task> {
    let (task, heir) = heirs(snap, again).next()?;
    // the links that will lead to `heir` lead there now
    let named = snap.first_with(snap.id_text(task)?)?.task_id();
    if !snap.leads_to(heir, named) {
        return None;
    }
    let done = completion(env, snap.line(task), false).shared();
    let half = Halves::default().ahead(snap, task, &done);
    (half != Some(heir)).then_some(heir)
}

/// The first task the call `again` cannot archive: another line with its id
/// stays in the todo file.
fn held_in<'a>(
    (snap, keeps): (&'a Snapshot, &Keeps),
    again: &Hint,
) -> Option<&'a Task> {
    let moved: Vec<&Task> = moved_by(snap, again).collect();
    let mut ids = TaskSet::default();
    for task in &moved {
        ids.insert(task.task_id(), snap.tasks().len());
    }
    let leaves = |t: &Task| ids.contains(t.task_id());
    let is_held = |task: &&&Task| {
        held_back((snap, keeps), task, Source::Done, leaves) == Some(true)
    };
    // one of those with an id answers for all, so the first is looked up
    let held: HashSet<_> = moved
        .iter()
        .filter(is_held)
        .filter_map(|task| snap.id_text(task))
        .collect();
    let is_named =
        |task: &&Task| snap.id_text(task).is_some_and(|id| held.contains(id));
    moved.into_iter().find(is_named)
}

/// Completes each target. A task of the done file is accepted, and is a
/// no-op.
///
/// # Errors
///
/// `claimed` for an agent on another actor's claim without `takeover`.
/// Unless `wontdo`: `wrong_state` for an agent that has not started the
/// task, and `blocked` for a task that waits for another unless
/// `ignore_blocked`. And whatever the rules refuse.
pub fn finish(
    env: &Env<'_>,
    targets: &[Target],
    opts: DoOpts,
) -> Result<Outcome> {
    let targets: Vec<Target> =
        targets.iter().cloned().map(Target::archived).collect();
    let action = if opts.wontdo { "wontdo" } else { "do" };
    // The done file is locked for writing: completing can move the task
    // there once archiving is applied.
    run(env, action, true, |tx| {
        let archive = opts.archive.resolve(env.config.auto_archive)
            && !spawns_from_done(tx, &targets, env.unmarked, opts.wontdo);
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Guarded,
            given: opts.into(),
        };
        let mut fin = Finishing {
            opts,
            archive,
            call: named_tasks(tx, &targets),
            pending: Vec::new(),
            taken: Taken::new([]),
        };
        let done = tx.each_guarded(&targets, guard, |tx, id| {
            finish_task(tx, env, id, &mut fin)
        });
        say_nexts(tx, fin.pending)?;
        done
    })
}

/// What one `do` or `wontdo` call carries from task to task.
struct Finishing {
    opts: DoOpts,
    archive: bool,
    /// The tasks the targets name.
    call: HashSet<TaskId>,
    pending: Vec<Pending>,
    taken: Taken,
}

fn finish_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    fin: &mut Finishing,
) -> Result<()> {
    let opts = fin.opts;
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    let source = task.source();
    let line = tx.snapshot().line(task);
    // The mark, not the state: a call completes an open line of the done
    // file, and a press on tasks leaves it be.
    let left_be = source == Source::Done && env.unmarked == Unmarked::PassOver;
    if line.is_done() || left_be {
        let (why, back) = already_done(line, opts.wontdo);
        tx.pass(id, (why, None), back);
        return Ok(());
    }
    refuse_unready(tx, env, task, fin)?;
    let done = completion(env, line, opts.wontdo);
    tx.did(name.of(Of::Done(opts.wontdo, TaskWords::of(line))));
    let wontdo = done.has_wontdo();
    if fin.archive && source == Source::Todo {
        archive_done(tx, id, done.shared())?;
    } else {
        tx.set_line(id, done, Path::Action);
    }
    fin.pending
        .extend(spawn_next(tx, env, id, wontdo, &mut fin.taken)?);
    Ok(())
}

/// Refuses a task that is not started by this actor, or that waits for a
/// task the call does not name, unless `ignore_blocked`. `wontdo` refuses
/// neither.
fn refuse_unready(
    tx: &Tx,
    env: &Env<'_>,
    task: &Task,
    fin: &Finishing,
) -> Result<()> {
    if fin.opts.wontdo {
        return Ok(());
    }
    let id = task.task_id();
    refuse_unstarted(tx, &env.actor, (id, task))?;
    // A prerequisite of the call is done by the time its turn comes.
    if tx.snapshot().waits_outside(task, |t| fin.call.contains(&t))
        && !fin.opts.ignore_blocked
    {
        // the call hinted names no line of the done file, which could keep
        // it from archiving
        let archives = fin.opts.archive.resolve(env.config.auto_archive);
        let hint = || do_blocked_hint(tx, env, task, archives);
        refuse_blocked(tx, (id, task), hint, env.actor.is_human())?;
    }
    Ok(())
}

/// The tasks the targets name: a prerequisite among them is done by the
/// time the task waiting for it is, so it does not block.
fn named_tasks(tx: &Tx, targets: &[Target]) -> HashSet<TaskId> {
    let found = |t| tx.task_of(t).map(Task::task_id);
    targets.iter().filter_map(found).collect()
}

/// Why a command passes over a task that is already done, won't do or (an
/// unmarked line of the done file) archived, and whether the way to change
/// that follows, as it does unless the command repeats it.
pub(super) fn already_done(line: &Line, wontdo: bool) -> (Pass, bool) {
    let why = closed_as(line);
    let repeats = if wontdo {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    (why, why != repeats)
}

/// What a command that passes over the closed task of `line` says it is.
pub(super) fn closed_as(line: &Line) -> Pass {
    if !line.is_done() {
        Pass::Archived
    } else if line.has_wontdo() {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    }
}

/// Whether a target is an open line of the done file that spawns. The
/// run then completes todo tasks in place. A press leaves such a line be:
/// nothing spawns.
fn spawns_from_done(
    tx: &Tx,
    targets: &[Target],
    unmarked: Unmarked,
    wontdo: bool,
) -> bool {
    if unmarked == Unmarked::PassOver {
        return false;
    }
    targets.iter().filter_map(|t| tx.task_of(t)).any(|task| {
        let line = tx.snapshot().line(task);
        task.source() == Source::Done
            && !line.is_done()
            && line.tags().rec.is_some()
            && !wontdo
            && !line.has_wontdo()
    })
}

/// Puts the completed line of the task `id` into the done file and blanks
/// the todo line.
fn archive_done(tx: &mut Tx, id: TaskId, done: Arc<[u8]>) -> Result<()> {
    tx.dest = Some(Source::Done);
    let (line, over) = tx.send_to(Source::Done, id, done)?;
    let file = tx.file_of(Source::Done);
    let at = tx.written_name(line)?.moved_from(&tx.name(id));
    tx.did(Clause::Archived(file, Some(at)));
    if let Some(key) = over {
        tx.write_over([line]);
        tx.say_interrupted(line, key)?;
    }
    Ok(())
}

/// `line` completed: the mark and the date in front, the creation date
/// after them, `wontdo:true` in place of the first `wontdo:` when asked
/// for and not there yet, a new `ended:` for a started task, and the
/// priority as a `pri:` tag when it is kept. A text that then starts like
/// a stamp gets today's creation date; a line the finish would leave with
/// no text keeps the `owner:` it had.
fn completion(env: &Env<'_>, line: &Line, wontdo: bool) -> Line {
    let today = env.clock.today_stamp();
    let parts = Parts {
        done: true,
        priority: None,
        completed: Some(today),
        ..line.parts()
    };
    let settled = anchored(&parts, today, |before| {
        let mut done = finished_by(&env.actor, line, before.clone());
        if wontdo && !done.has_wontdo() {
            let first = first_of_key(&done, b"wontdo");
            let set = first.and_then(|at| done.replace_token(at, WONTDO));
            done = set.unwrap_or_else(|| done.with_token(WONTDO));
        }
        if line.tags().underway {
            let ended = format!("ended:{}", env.clock.stamp());
            done = done
                .cut(|t| t.is_tag(b"ended"))
                .with_token(ended.as_bytes());
        }
        match line.priority().filter(|_| env.config.keep_priority) {
            Some(priority) => done
                .cut(|t| t.is_tag(b"pri"))
                .with_token(format!("pri:{priority}").as_bytes()),
            None => done,
        }
    });
    // Asked of the settled line: the creation date it may have got makes
    // a date word text again.
    Some(settled)
        .filter(|done| done.tokens().len() > 0)
        .unwrap_or_else(|| anchored(&parts, today, Line::clone))
}

/// `done` with the `owner:` of whoever finished the task: kept when it is
/// the actor's, otherwise dropped and, for an agent, replaced.
fn finished_by(actor: &Actor, line: &Line, done: Line) -> Line {
    let owner = line.tags().owner.unwrap_or_default();
    let name = actor.name();
    if owner == name.as_bytes() {
        return done;
    }
    let bare = done.cut(|t| t.is_tag(b"owner"));
    if actor.is_human() {
        return bare;
    }
    bare.with_token(format!("owner:{name}").as_bytes())
}

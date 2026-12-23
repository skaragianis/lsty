//! `do` and `wontdo`: complete tasks.

use std::{collections::HashSet, sync::Arc};

use super::{
    Pass,
    claim::{ClaimMode, Guard},
    env::{Actor, Env, Unmarked},
    ids::Taken,
    lifecycle::{DoOpts, refuse_blocked, refuse_unstarted},
    moves::{Keeps, held_back},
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
fn do_blocked_hint(tx: &Tx, task: &Task, archives: bool) -> Hint {
    let typed = tx.typed(task.task_id());
    let again = tx.call_step(Verb::Do, (task, typed), After::IgnoreBlocked);
    let snap = tx.snapshot();
    if let Some(renew) = unarchived((snap, &tx.keeps), &again, archives) {
        return renew;
    }
    // Nothing on a cycle can be finished first.
    if task.cycle() {
        return again;
    }
    Hint::Blocked(Some(Box::new(again)))
}

/// The step before the call `again`, which `archives` what it completes or
/// not, when it cannot archive a task: to give that one a new id.
pub(super) fn unarchived(
    (snap, keeps): (&Snapshot, &Keeps),
    again: &Hint,
    archives: bool,
) -> Option<Hint> {
    let held = held_in((snap, keeps), again).filter(|_| archives)?;
    Some(renewal(snap, held, snap.name(held, held.handle())))
}

/// The first task the call `again` cannot archive: another line with its id
/// stays in the todo file.
fn held_in<'a>(
    (snap, keeps): (&'a Snapshot, &Keeps),
    again: &Hint,
) -> Option<&'a Task> {
    let Hint::Run(call) = again else { return None };
    let named = call.names().iter().filter_map(|name| match name.place {
        Some(Place::Read(nr)) => snap.at(name.source, nr),
        _ => None,
    });
    // a done one is passed over, and stays
    let moved: Vec<&Task> =
        named.filter(|t| t.state() != State::Done).collect();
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
        let (why, hint) = already_done(tx, id, line, opts.wontdo);
        tx.pass(id, (why, None), hint);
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
        let hint = || do_blocked_hint(tx, task, archives);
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

/// Why, and what follows it, a command says about a task that is already
/// done, won't do or (an unmarked line of the done file) archived: the way
/// to change that, as the task was given, unless the command repeats it.
pub(super) fn already_done(
    tx: &Tx,
    id: TaskId,
    line: &Line,
    wontdo: bool,
) -> (Pass, Option<Hint>) {
    let why = closed_as(line);
    let repeats = if wontdo {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    let task = tx.task(id).filter(|_| why != repeats);
    let hint = task.map(|task| tx.step(task, Verb::Reopen, After::First));
    (why, hint)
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

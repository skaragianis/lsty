//! `do` and `wontdo`: complete tasks.

use std::{collections::HashSet, sync::Arc};

use super::{
    Pass,
    claim::{ClaimMode, Guard, check_task_claim},
    env::{Actor, Env, Unmarked},
    ids::Taken,
    lifecycle::{ClaimOpts, DoOpts, refuse_blocked, refuse_unstarted},
    refs::Target,
    result::Outcome,
    run::run,
    spawn::{Pending, say_nexts, spawn_next},
    staged::Path,
    tokens::first_of_key,
    tx::{Tx, gone},
};
use crate::{
    errs::{After, Clause, Hint, Of, Result, Source, TaskWords, Verb},
    list::{Task, TaskId},
    todotxt::{Line, Parts, anchored},
};

/// The tag `wontdo` writes.
const WONTDO: &[u8] = b"wontdo:true";

/// What the refusal of the blocked `task` tells `actor` to do.
fn do_blocked_hint(tx: &Tx, actor: &Actor, task: &Task) -> Hint {
    let id = task.task_id();
    let again = (id, tx.typed(id));
    let takes = takes(tx, actor);
    let again = tx.call_hint((Verb::Do, &takes), again, After::IgnoreBlocked);
    // Nothing on a cycle can be finished first.
    if task.cycle() {
        return again;
    }
    Hint::Blocked(Some(Box::new(again)))
}

/// What a text edit that marks `id` done tells `actor` to do: `do`, over
/// the call when no task of it waits outside it.
pub(super) fn do_hint(tx: &Tx, actor: &Actor, id: TaskId) -> Hint {
    let call = named_tasks(tx.called_tasks());
    let takes = takes(tx, actor);
    let takes = |t: &Task| takes(t) && !tx.snapshot().waits_outside(t, &call);
    tx.call_hint((Verb::Do, &takes), (id, tx.typed(id)), After::None)
}

/// Whether a `do` by `actor` takes a task: one the actor started, or may
/// end the claim of.
fn takes<'a>(tx: &'a Tx, actor: &'a Actor) -> impl Fn(&Task) -> bool + 'a {
    move |t| {
        let snap = tx.snapshot();
        refuse_unstarted(tx, actor, t.task_id(), t).is_ok()
            && check_task_claim(snap, actor, t, "", ClaimOpts::default())
                .is_ok()
    }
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
            opts: opts.claim,
        };
        let mut fin = Finishing {
            opts,
            archive,
            call: named_tasks(targets.iter().map(|t| tx.found(t))),
            pending: Vec::new(),
            taken: Taken::new(tx.edited_ids()),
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
    let line = tx.snapshot().line(task).clone();
    // The mark, not the state: a call completes an open line of the done
    // file, and a press on tasks leaves it be.
    let left_be = source == Source::Done && env.unmarked == Unmarked::PassOver;
    if line.is_done() || left_be {
        let (why, hint) = already_done(tx, id, &line, opts.wontdo);
        tx.pass(id, (why, None), hint);
        return Ok(());
    }
    refuse_unready(tx, &env.actor, task, fin)?;
    let done = completion(env, &line, opts.wontdo);
    tx.did(name.of(Of::Done(opts.wontdo, TaskWords::of(&line))));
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
    actor: &Actor,
    task: &Task,
    fin: &Finishing,
) -> Result<()> {
    if fin.opts.wontdo {
        return Ok(());
    }
    let id = task.task_id();
    refuse_unstarted(tx, actor, id, task)?;
    // A prerequisite of the call is done by the time its turn comes.
    if tx.snapshot().waits_outside(task, &fin.call) && !fin.opts.ignore_blocked
    {
        let hint = || do_blocked_hint(tx, actor, task);
        refuse_blocked(tx, (id, task), hint, actor.is_human())?;
    }
    Ok(())
}

/// The ids of `tasks`, those targets name: a prerequisite among them is
/// done by the time the task waiting for it is, so it does not block.
fn named_tasks<'a>(
    tasks: impl Iterator<Item = Option<&'a Task>>,
) -> HashSet<TaskId> {
    tasks.flatten().map(Task::task_id).collect()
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
    let why = if !line.is_done() {
        Pass::Archived
    } else if line.has_wontdo() {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    let repeats = if wontdo {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    let hint =
        (why != repeats).then(|| tx.task_hint(Verb::Reopen, id, After::First));
    (why, hint)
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
    targets.iter().filter_map(|t| tx.found(t)).any(|task| {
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
        tx.say_interrupted(line, &key)?;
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
        .filter(Line::has_text)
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

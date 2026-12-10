//! `do` and `wontdo`: complete tasks.

use std::{collections::HashSet, sync::Arc};

use super::{
    claim::{ClaimMode, Guard},
    env::{Actor, Env, Unmarked},
    ids::Taken,
    lifecycle::{
        DoOpts, is_pri_tag, refuse_blocked, refuse_unstarted, say_was_blocked,
        with_end,
    },
    refs::{Target, find},
    result::{Outcome, Pass},
    run::run,
    spawn::{Pending, say_nexts, spawn_next},
    staged::Path,
    tx::{Tx, gone},
};
use crate::{
    errs::{Msg, Result, Source},
    list::{Task, TaskId},
    todotxt::{Line, Parts, build},
};

/// What the refusal of a blocked task tells to do.
const DO_BLOCKED_HINT: &str =
    "finish what it waits for first, or use --ignore-blocked";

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
            && !spawns_from_done(tx, env, &targets, opts.wontdo);
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Ends,
            opts: opts.claim,
        };
        let mut fin = Finishing {
            opts,
            archive,
            call: named_tasks(tx, &targets),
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
        tx.pass(id, why, &hint);
        return Ok(());
    }
    refuse_unready(tx, &env.actor, task, fin)?;
    let done = completion(tx, env, id, &line, opts.wontdo)?;
    let said = if opts.wontdo {
        " won't do: "
    } else {
        " done: "
    };
    tx.did(name.then(said).then(line.text()));
    if fin.archive && source == Source::Todo {
        archive_done(tx, id, done.shared())?;
    } else {
        tx.set(id, done.raw(), Path::Action);
    }
    fin.pending
        .extend(spawn_next(tx, env, id, &done, &mut fin.taken)?);
    if opts.ignore_blocked {
        say_was_blocked(tx, id);
    }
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
    if task.waits_outside(&fin.call) && !fin.opts.ignore_blocked {
        refuse_blocked(tx, id, task, DO_BLOCKED_HINT)?;
    }
    Ok(())
}

/// The tasks the targets name: a prerequisite among them is done by the
/// time the task waiting for it is, so it does not block.
fn named_tasks(tx: &Tx, targets: &[Target]) -> HashSet<TaskId> {
    let found = |t: &Target| {
        let task = find(tx.snapshot(), &tx.landed(t).ok()?).ok()??;
        Some(task.task_id())
    };
    targets.iter().filter_map(found).collect()
}

/// Why, and what follows it, a command says about a task that is already
/// done, or won't do: the way to change the decision, as the task was
/// given, unless a `wontdo` repeats it.
pub(super) fn already_done(
    tx: &Tx,
    id: TaskId,
    line: &Line,
    wontdo: bool,
) -> (Pass, String) {
    let why = if line.has_wontdo() {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    let hint = if line.has_wontdo() == wontdo {
        String::new()
    } else {
        format!("; use lsty reopen {} first", tx.given(id))
    };
    (why, hint)
}

/// Whether a target is an open line of the done file that spawns. The
/// run then completes todo tasks in place. A press leaves such a line be:
/// nothing spawns.
fn spawns_from_done(
    tx: &Tx,
    env: &Env<'_>,
    targets: &[Target],
    wontdo: bool,
) -> bool {
    let left_be = env.unmarked == Unmarked::PassOver;
    targets.iter().filter(|_| !left_be).any(|target| {
        let found = tx.landed(target);
        let Ok(Some(task)) = found.and_then(|t| find(tx.snapshot(), &t))
        else {
            return false;
        };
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
    let file = tx.file_name(Source::Done);
    let at = tx.written_name(line)?.moved_from(&tx.name(id));
    tx.did(
        Msg::from(format!("archived to {file}"))
            .then(" as ")
            .and(at),
    );
    if over && let Some(key) = tx.id_bytes(id) {
        tx.say_interrupted(&key);
    }
    Ok(())
}

/// `line` completed: the mark and the date in front, the creation date
/// after them, `wontdo:true` when asked for and not there yet, and the
/// priority as a `pri:` tag when it is kept.
fn completion(
    tx: &Tx,
    env: &Env<'_>,
    id: TaskId,
    line: &Line,
    wontdo: bool,
) -> Result<Line> {
    let today = env.clock.today().to_string();
    let head = Line::parse(build(&Parts {
        done: true,
        completed: Some(&today),
        created: line.created(),
        description: line.description(),
        ..Parts::default()
    }));
    let mut done = finished_by(tx, &env.actor, id, line, head)?;
    if wontdo && !done.has_wontdo() {
        done = tx.append_tok(id, &done, b"wontdo:true")?;
    }
    if line.tags().underway {
        done = with_end(tx, id, &done, &env.clock.stamp())?;
    }
    let Some(priority) = line.priority().filter(|_| env.config.keep_priority)
    else {
        return Ok(done);
    };
    let (bare, _) = tx.remove_where(id, &done, is_pri_tag)?;
    let tag = format!("pri:{priority}");
    tx.append_tok(id, &bare, tag.as_bytes())
}

/// `done` with the `owner:` of whoever finished the task: kept when it is
/// the actor's, otherwise dropped and, for an agent, replaced.
fn finished_by(
    tx: &Tx,
    actor: &Actor,
    id: TaskId,
    line: &Line,
    done: Line,
) -> Result<Line> {
    let owner = line.tags().owner.unwrap_or_default();
    let name = actor.name();
    if owner == name.as_bytes() {
        return Ok(done);
    }
    let (bare, _) = tx.remove_where(id, &done, |t| t.is_tag(b"owner"))?;
    if actor.is_human() {
        return Ok(bare);
    }
    tx.append_tok(id, &bare, format!("owner:{name}").as_bytes())
}

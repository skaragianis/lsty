//! The steps of an operation: lock, read, plan, check, write, report.

use std::{iter, path::Path};

use super::{
    env::Env,
    landing::Landing,
    result::Outcome,
    staged::SealedFile,
    tx::{Finished, Read, Tx},
};
use crate::{
    discover::{self, FileState},
    errs::{Clause, Error, Result, Settle, Source, lossy_path},
    fsio,
    list::Snapshot,
    lock::{self, Mode, Want},
    todotxt::File,
};

/// Locks the list, reads it again, lets `plan` stage its changes, checks
/// them and writes them. The lock is held throughout. An error from
/// `plan` or a check ends the run with nothing written.
pub(super) fn run<F>(
    env: &Env<'_>,
    action: &str,
    writes_done: bool,
    plan: F,
) -> Result<Outcome>
where
    F: FnMut(&mut Tx) -> Result<()>,
{
    run_with(env, action, writes_done, Rules::Apply, plan)
}

/// How the rule layer checks what a plan staged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rules {
    /// Claims, stamps, ids and cycles are checked.
    Apply,
    /// The plan restores what was there and checks it itself.
    Skip,
    /// As `Apply`, but a `dep:` that closes a loop, through tasks open or
    /// done, is only said, so that typing is never lost.
    WarnCycles,
}

/// Like [`run`], with a choice of rules. A plan that turns out to write
/// the done file while it is locked only for reading (an id renewed that a
/// done task waits for) runs again with it locked for writing, as `id`
/// takes it.
pub(super) fn run_with<F>(
    env: &Env<'_>,
    action: &str,
    writes_done: bool,
    rules: Rules,
    mut plan: F,
) -> Result<Outcome>
where
    F: FnMut(&mut Tx) -> Result<()>,
{
    // A dry run on the reading shown takes no lock.
    let unlocked = env.dry && env.aim.is_some();
    let mut done_mode = if writes_done || unlocked {
        Mode::Exclusive
    } else {
        Mode::Shared
    };
    loop {
        let wants = [
            Want {
                file: env.found.todo.clone(),
                mode: Mode::Exclusive,
            },
            Want {
                file: env.found.done.clone(),
                mode: done_mode,
            },
        ];
        let mut held = if unlocked {
            None
        } else {
            Some(lock::acquire(&wants, env.timeout, &env.cancel)?)
        };
        let result = run_locked(env, action, done_mode, rules, &mut plan);
        let released = held.as_mut().map_or(Ok(()), lock::Held::release);
        match (result, released) {
            (Ok(Some(outcome)), Ok(())) => return Ok(outcome),
            (Ok(None), Ok(())) => done_mode = Mode::Exclusive,
            (Err(e), _) | (_, Err(e)) => return Err(e),
        }
    }
}

/// Runs `plan` with the lock held, `done_mode` on the done file; `None`
/// when it stages the done file and holds it only for reading.
fn run_locked<F>(
    env: &Env<'_>,
    action: &str,
    done_mode: Mode,
    rules: Rules,
    plan: F,
) -> Result<Option<Outcome>>
where
    F: FnOnce(&mut Tx) -> Result<()>,
{
    let held = env.aim.filter(|_| env.dry);
    let Some(mut tx) = begin(env, done_mode, held)? else {
        return Ok(None);
    };
    tx.actor = env.actor.clone();
    tx.records = env.record_undo && !env.dry;
    if let Err(mut e) = planned(env, &mut tx, rules, plan) {
        e.names_mut().for_each(|name| tx.as_read(name));
        // Only a reading made here is worth showing: it says what is there.
        // The names in the error are lines of it.
        if held.is_none() {
            env.give_back(tx.snap);
        }
        return Err(told(e, tx.finished.as_ref()));
    }
    let sealed = tx.seal();
    if done_mode == Mode::Shared && sealed.stages_done() {
        return Ok(None);
    }
    let written = if env.dry {
        Vec::new()
    } else {
        sealed.write(env)?
    };
    Ok(Some(sealed.report(env, action, &written)))
}

/// Checks that the lines the action was aimed at are there, lets `plan`
/// stage its changes and checks them.
fn planned<F>(env: &Env<'_>, tx: &mut Tx, rules: Rules, plan: F) -> Result<()>
where
    F: FnOnce(&mut Tx) -> Result<()>,
{
    for target in env.aimed {
        tx.land(target)?;
    }
    plan(tx)?;
    if rules != Rules::Skip {
        tx.cascade(env);
        let started = tx.check_claims(env)?;
        // Ids first: a clash is told as one, not as a dep that names it.
        tx.check_ids()?;
        tx.check_stamps()?;
        // No rule after the stamps asks about the lines of an id: what
        // answers it goes before the checks that build the list after.
        tx.forget_holders();
        // A task that waits for itself is told as a loop, not as blocked.
        if rules == Rules::Apply {
            tx.check_cycles(env)?;
        }
        tx.check_not_blocked(env, &started)?;
        let stops = tx.stop_blocked(env);
        tx.say_claims(stops);
    }
    tx.say_cycles_back(env);
    Ok(())
}

/// The transaction of the reading `held` for a dry run, else of the files
/// read again; none when a write that stopped between its files is to be
/// finished first, which needs both files held for writing.
fn begin(
    env: &Env<'_>,
    done_mode: Mode,
    held: Option<&Snapshot>,
) -> Result<Option<Tx>> {
    if let Some(snap) = held {
        return Ok(Some(Tx::new(snap.clone(), false)));
    }
    // A dry run writes nothing, so it neither cleans nor finishes.
    let pending = !env.dry && fsio::clean_orphans(&env.found.todo)?;
    if pending && done_mode == Mode::Shared {
        return Ok(None);
    }
    open(env, done_mode, pending).map(Some)
}

/// Finishes the write that stopped when one is `pending`, then reads both
/// files again and builds the snapshot the plan sees.
fn open(env: &Env<'_>, done_mode: Mode, pending: bool) -> Result<Tx> {
    let settled = if pending { finish(env)? } else { None };
    let (todo, todo_read) = read_file(&env.found.todo)?;
    let todo_exists = todo_read.mode.is_some();
    if !todo_exists && !env.create {
        return Err(env.found.no_file());
    }
    let (done, done_read) = read_file(&env.found.done)?;
    if done_mode == Mode::Exclusive && !env.dry {
        fsio::clean_orphans(&env.found.done)?;
    }
    let mut found = env.found.clone();
    // The caller may show this reading: it says what is there now.
    found.state = if todo_exists {
        FileState::Exists
    } else {
        discover::locate(&found.todo)?.1
    };
    let snap = Snapshot::build(found, todo, done, &env.params());
    let mut tx = Tx::new(snap, !todo_exists);
    tx.reads = (todo_read, done_read);
    if let Some(settled) = settled {
        note_settled(env, &mut tx, settled);
    }
    tx.landing = landing(env, &tx);
    Ok(tx)
}

/// How the reading the action was aimed from stands in `tx`, the finish
/// included; with none, a number in a file the finish renamed names no
/// line.
fn landing(env: &Env<'_>, tx: &Tx) -> Landing {
    match env.aim {
        Some(from) => Landing::of(from, &tx.snap),
        None => {
            Landing::unread(tx.finished.as_ref().map_or(&[], |f| &f.sources))
        }
    }
}

/// `e`, which holds the note of the finish: it says it only when it
/// refuses what the person read, which the finish may have changed.
fn told(e: Error, finished: Option<&Finished>) -> Error {
    match finished {
        Some(f) if f.settle == Settle::Finished => e.with_note(f.said.clone()),
        _ => e,
    }
}

/// Keeps what a finish did, to say first, and the files it renamed.
fn note_settled(env: &Env<'_>, tx: &mut Tx, settled: fsio::Settled) {
    let fsio::Settled(settle, files) = settled;
    let renamed = |&s: &Source| {
        settle == Settle::Finished
            && files.iter().any(|f| f == env.found.path(s))
    };
    let sources = [Source::Todo, Source::Done];
    let names = files.iter().map(|f| lossy_path(fsio::base_name(f)));
    tx.finished = Some(Finished {
        settle,
        sources: sources.into_iter().filter(renamed).collect(),
        said: Clause::Pending(names.collect(), settle).into(),
    });
}

/// Finishes the write that stopped, of the files this list writes: the
/// todo file, the done file and the report file.
fn finish(env: &Env<'_>) -> Result<Option<fsio::Settled>> {
    let report = discover::report_file(env.found).ok();
    let others: Vec<&Path> = iter::once(env.found.done.as_path())
        .chain(report.as_deref())
        .collect();
    let settled = fsio::finish_pending(&env.found.todo, &others, env.hooks)?;
    // The record kept every temp: those of no file it named go now.
    fsio::clean_orphans(&env.found.todo)?;
    Ok(settled)
}

/// The file, and how it was read; a missing file is an empty one.
fn read_file(path: &Path) -> Result<(File, Read)> {
    let fsio::Fetched { data, mode, stamp } = fsio::read(path)?;
    Ok((File::parse(&data), Read { mode, stamp }))
}

/// A plan that is over: nothing can be staged any more, and the bytes
/// of each file are fixed.
#[derive(Debug)]
pub(super) struct Sealed {
    pub(super) tx: Tx,
    pub(super) todo: SealedFile,
    pub(super) done: SealedFile,
}

impl Tx {
    /// Ends the plan and fixes the bytes of both files. The parses the
    /// rows kept for the checks go first.
    fn seal(mut self) -> Sealed {
        // No rule after the stamps asks about the lines of an id.
        #[cfg(test)]
        assert!(!self.asked.get(), "the holders live to the seal");
        self.forget_lines();
        Sealed {
            todo: self.todo.seal(),
            done: self.done.seal(),
            tx: self,
        }
    }
}

impl Sealed {
    fn file(&self, source: Source) -> &SealedFile {
        source.pick(&self.todo, &self.done)
    }

    /// Whether the plan writes the done file.
    fn stages_done(&self) -> bool {
        self.done.changed || self.tx.dest == Some(Source::Done)
    }

    /// Writes each file that changed, the destination first. Returns
    /// the files written, in order.
    fn write(&self, env: &Env<'_>) -> Result<Vec<Source>> {
        let mut order: Vec<Source> = [Source::Todo, Source::Done]
            .into_iter()
            .filter(|&s| self.file(s).writes)
            .collect();
        if order.len() == 2 && Some(Source::Done) == self.tx.dest {
            order.reverse();
        }
        let (todo, done) = self.tx.reads;
        let log = self.tx.log.iter();
        let files: Vec<_> = order
            .iter()
            .map(|&s| {
                let (path, read) = (env.found.path(s), s.pick(todo, done));
                let kept = fsio::Kept {
                    path,
                    mode: read.mode,
                };
                fsio::Planned {
                    kept,
                    read: read.stamp,
                    data: self.file(s).bytes.as_slice(),
                }
            })
            .chain(log.map(|f| {
                let kept = fsio::Kept {
                    path: &f.path,
                    mode: f.file.mode,
                };
                fsio::Planned {
                    kept,
                    read: f.file.stamp,
                    data: f.file.data.as_slice(),
                }
            }))
            .collect();
        fsio::write_all(&env.found.todo, &files, env.hooks)?;
        Ok(order)
    }
}

//! The steps of an operation: lock, read, plan, check, write, report.

use std::{
    collections::HashMap,
    iter,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    env::Env,
    landing::Landing,
    result::Outcome,
    staged::SealedFile,
    tx::{Finished, Read, Tx},
};
use crate::{
    discover::{self, FileState, Found},
    errs::{Error, Result, Settle, Source},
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
    /// As `Apply`, of lines brought back: the hint of a loop they close cuts
    /// any link of it that the file holds.
    Paste,
    /// The plan restores what was there and checks it itself, but for the
    /// loops it leaves.
    Skip,
}

/// The stamps of the todo file and the done file.
type Stood = [Option<fsio::Stamp>; 2];

/// How a pass of [`run_with`] goes.
struct Pass {
    /// How it holds the done file.
    done: Mode,
    /// How both files stood when the pass before it saw a stopped write,
    /// which another command may have settled since.
    saw: Option<Stood>,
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
    let mut pass = Pass {
        done: if writes_done || unlocked {
            Mode::Exclusive
        } else {
            Mode::Shared
        },
        saw: None,
    };
    loop {
        let wants = [
            Want {
                file: env.found.todo.clone(),
                mode: Mode::Exclusive,
            },
            Want {
                file: env.found.done.clone(),
                mode: pass.done,
            },
        ];
        let mut held = if unlocked {
            None
        } else {
            Some(lock::acquire(&wants, env.timeout, &env.cancel)?)
        };
        let result = run_locked(env, action, &mut pass, rules, &mut plan);
        let released = held.as_mut().map_or(Ok(()), lock::Held::release);
        match (result, released) {
            (Ok(Some(outcome)), Ok(())) => return Ok(outcome),
            (Ok(None), Ok(())) => pass.done = Mode::Exclusive,
            (Err(e), _) | (_, Err(e)) => return Err(e),
        }
    }
}

/// Runs `plan` with the lock held as `pass` says; `None` when it stages
/// the done file and holds it only for reading.
fn run_locked<F>(
    env: &Env<'_>,
    action: &str,
    pass: &mut Pass,
    rules: Rules,
    plan: F,
) -> Result<Option<Outcome>>
where
    F: FnOnce(&mut Tx) -> Result<()>,
{
    let held = env.aim.filter(|_| env.dry);
    let Some(mut tx) = begin(env, pass, held)? else {
        return Ok(None);
    };
    tx.actor = env.actor.clone();
    tx.archives = env.config.auto_archive;
    tx.records = env.record_undo && !env.dry;
    if let Err(e) = planned(env, &mut tx, rules, plan) {
        return Err(refused(env, tx, held, e));
    }
    let sealed = tx.seal();
    if pass.done == Mode::Shared && sealed.stages_done() {
        return Ok(None);
    }
    sealed.write(env, action).map(Some)
}

/// The refusal `e` of the plan on `tx`, as it is told, once the caller has
/// what it asked for of what was read; `held` when that is its own reading.
fn refused(
    env: &Env<'_>,
    tx: Tx,
    held: Option<&Snapshot>,
    mut e: Error,
) -> Error {
    e.names_mut().for_each(|name| tx.as_read(name));
    #[cfg(feature = "fuzzing")]
    if let Some(slot) = env.would_back {
        slot.set(Some([tx.todo.build(), tx.done.build()]));
    }
    let e = told(e, tx.finished.as_ref());
    if let Some(kept) = env.kept.filter(|_| e.quotes_line()) {
        kept.keep(tx);
    } else if held.is_none() {
        // Only a reading made here is worth showing: it says what is there.
        // The names in the error are lines of it.
        env.give_back(Arc::unwrap_or_clone(tx.snap));
    }
    e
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
    // Nothing pairs lines after the plan.
    tx.halves.filed = HashMap::new();
    if rules == Rules::Skip {
        return tx.check_loops(env, rules);
    }
    tx.cascade(env);
    let started = tx.check_claims(env)?;
    // Ids first: a clash is told as one, not as a dep that names it.
    tx.check_ids()?;
    tx.check_stamps(env)?;
    // No rule after the stamps asks about the lines of an id: what
    // answers it goes before the checks that build the list after.
    tx.forget_holders();
    // A task that waits for itself is told as a loop, not as blocked.
    tx.check_loops(env, rules)?;
    tx.check_not_blocked(env, &started)?;
    let stops = tx.stop_blocked(env);
    tx.say_claims(stops);
    // Built while the rows a stop wrote still hold their parse.
    tx.snapshot_after(env);
    Ok(())
}

/// The transaction of the reading `held` for a dry run, else of the files
/// read again; none when a write that stopped between its files is to be
/// finished first, which needs both files held for writing: `pass` then
/// tells the next one.
fn begin(
    env: &Env<'_>,
    pass: &mut Pass,
    held: Option<&Snapshot>,
) -> Result<Option<Tx>> {
    if let Some(snap) = held {
        return Ok(Some(Tx::new(snap.clone(), false)));
    }
    // A dry run writes nothing, so it neither cleans nor finishes.
    let pending = !env.dry && fsio::clean_orphans(&env.found.todo)?;
    if pending && pass.done == Mode::Shared {
        pass.saw = Some(stood(env));
        return Ok(None);
    }
    // Asked before the finish, which changes them.
    let elsewhere = pass.saw.is_some_and(|saw| saw != stood(env));
    let mut tx = open(env, pass.done, pending)?;
    tx.landing = landing(env, &tx, elsewhere);
    Ok(Some(tx))
}

/// How both files stand now.
fn stood(env: &Env<'_>) -> Stood {
    [&env.found.todo, &env.found.done].map(|path| fsio::Stamp::at(path))
}

/// Finishes the write that stopped when one is `pending`, then opens the
/// list.
fn open(env: &Env<'_>, done_mode: Mode, pending: bool) -> Result<Tx> {
    let finished = if pending {
        finish(env, discover::report_file(env.found))?
    } else {
        None
    };
    let mut tx =
        read(env, done_mode).map_err(|e| told(e, finished.as_ref()))?;
    tx.finished = finished;
    Ok(tx)
}

/// Reads both files again and builds the snapshot the plan sees.
fn read(env: &Env<'_>, done_mode: Mode) -> Result<Tx> {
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
    Ok(tx)
}

/// How the reading the action was aimed from stands in `tx`, the finish
/// included; with none, a number in a file the finish renamed names no
/// line, nor one in either file when another command wrote one since the
/// stopped write was seen (`elsewhere`).
fn landing(env: &Env<'_>, tx: &Tx, elsewhere: bool) -> Landing {
    match env.aim {
        Some(from) => Landing::of(from, &tx.snap),
        None if elsewhere => Landing::unread(&[Source::Todo, Source::Done]),
        None => {
            Landing::unread(tx.finished.as_ref().map_or(&[], |f| &f.sources))
        }
    }
}

/// `e` with what was said of a write that stopped. One given up is said
/// with every error, as a task may now stand in both files; one finished
/// left them right, so [`Error::note`] says it only where it explains `e`.
fn told(e: Error, finished: Option<&Finished>) -> Error {
    match finished {
        Some(f) => e.with_note(f.said.clone()),
        None => e,
    }
}

/// What a finish did, to say first, and the files it renamed.
fn finished(env: &Env<'_>, settled: fsio::Settled) -> Finished {
    let said = settled.said().into();
    let fsio::Settled(settle, files) = settled;
    let renamed = |&s: &Source| {
        settle == Settle::Finished
            && files.iter().any(|f| f == env.found.path(s))
    };
    let sources = [Source::Todo, Source::Done];
    Finished {
        sources: sources.into_iter().filter(renamed).collect(),
        said,
    }
}

/// Finishes the write that stopped, of the files this list writes: the
/// todo file, the done file and the `report` file.
pub(super) fn finish(
    env: &Env<'_>,
    report: Result<PathBuf>,
) -> Result<Option<Finished>> {
    let report = fsio::known(report)?;
    let others: Vec<&Path> = iter::once(env.found.done.as_path())
        .chain(report.as_deref())
        .collect();
    let settled = fsio::finish_pending(&env.found.todo, &others, env.hooks)?;
    let settled = settled.map(|settled| finished(env, settled));
    // The record kept every temp: those of no file it named go now.
    fsio::clean_orphans(&env.found.todo)
        .map_err(|e| told(e, settled.as_ref()))?;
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

/// The files as a write that stopped left them.
struct Standing {
    found: Found,
    todo: File,
    done: File,
    /// Whether no other program wrote since ([`Outcome::alone`]).
    alone: bool,
}

impl Sealed {
    fn file(&self, source: Source) -> &SealedFile {
        source.pick(&self.todo, &self.done)
    }

    /// Whether the plan writes the done file.
    fn stages_done(&self) -> bool {
        self.done.changed || self.tx.dest == Some(Source::Done)
    }

    /// The files that changed, in the order they are written: the
    /// destination first.
    fn order(&self) -> Vec<Source> {
        let mut order: Vec<Source> = [Source::Todo, Source::Done]
            .into_iter()
            .filter(|&s| self.file(s).writes)
            .collect();
        if order.len() == 2 && Some(Source::Done) == self.tx.dest {
            order.reverse();
        }
        order
    }

    /// Writes the files, none of them on a dry run, and tells what that
    /// did. What stands of a write that failed goes to [`Env::stopped`].
    fn write(mut self, env: &Env<'_>, action: &str) -> Result<Outcome> {
        if env.dry {
            return Ok(self.report(env, action, &[]));
        }
        let order = self.order();
        let Err(halted) = self.write_files(env, &order) else {
            return Ok(self.report(env, action, &order));
        };
        let e = told(halted.error, self.tx.finished.as_ref());
        if let Some(slot) = env.stopped.filter(|_| halted.renamed > 0) {
            // The report file goes last: a stop there left both lists whole.
            let unwritten = order.get(halted.renamed).copied();
            let stands = self.stands(env, unwritten);
            let alone = stands.as_ref().is_ok_and(|s| s.alone);
            let ran = self.report(env, action, &order);
            slot.set(Some(ran.stopped(unwritten, alone)));
            // Built once what the plan held is gone.
            if let Ok(s) = stands {
                let now =
                    Snapshot::build(s.found, s.todo, s.done, &env.params());
                env.give_back(now);
            }
        }
        Err(e)
    }

    /// The files as a write that stopped left them, read under its lock: the
    /// todo file, then the done file. One that holds what was planned, or
    /// what was read, is not parsed again.
    fn stands(
        &mut self,
        env: &Env<'_>,
        unwritten: Option<Source>,
    ) -> Result<Standing> {
        let after = self.tx.snapshot_after(env);
        let mut alone = unwritten.is_some();
        let mut file = |source: Source| -> Result<File> {
            let data = fsio::read(env.found.path(source))?.data;
            let staged = source.pick(&self.tx.todo, &self.tx.done);
            let left = unwritten == Some(source);
            Ok(if data == self.file(source).bytes {
                alone &= !left;
                after.file(source).clone()
            } else if staged.reads_as_read(&data) {
                alone &= left;
                self.tx.snap.file(source).clone()
            } else {
                alone = false;
                File::parse(&data)
            })
        };
        let (todo, done) = (file(Source::Todo)?, file(Source::Done)?);
        let mut found = env.found.clone();
        found.state = discover::locate(&found.todo)?.1;
        alone &= found.state == after.found().state;
        Ok(Standing {
            found,
            todo,
            done,
            alone,
        })
    }

    /// Writes the files of `order`, then the report file.
    fn write_files(
        &self,
        env: &Env<'_>,
        order: &[Source],
    ) -> std::result::Result<(), fsio::Halted> {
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
        fsio::write_all(&env.found.todo, &files, env.hooks)
    }
}

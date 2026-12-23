//! `lsty edit REF`: one task in the editor, with no lock held while it
//! is open.

use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, Write as _},
    os::unix::{ffi::OsStringExt as _, fs::OpenOptionsExt as _},
    path::{Path, PathBuf},
};

use lsty_core::{
    errs::{self, Code, Error, Op, Result, Sys, Usage},
    ops::{self, EditPlan, IdSource, parse_one, prepare_edit},
};

use crate::{
    commands::Call,
    env::Env,
    output::Output,
    parse::{needs, usage},
    reflist::claim,
};

/// Where temp files go when `TMPDIR` is not set.
const FALLBACK_TMP: &str = "/tmp";

/// How often a clash of temp file names is tried again.
const NAME_TRIES: usize = 8;

/// `lsty edit`.
pub(crate) fn edit(call: &Call<'_>, env: &Env<'_>) -> Result<Output> {
    let [arg] = call.parsed.args.as_slice() else {
        if call.parsed.args.is_empty() {
            return Err(needs());
        }
        return Err(usage(Usage::OneReference("edit".into())));
    };
    let mut target = parse_one("edit", arg)?;
    call.bind([&mut target])?;
    let snap = call.load()?;
    let plan = prepare_edit(&snap, &call.ops.actor, &target, claim(call))?;
    // no editor opens for a call that would be refused after it
    if let Some((_, refusal)) = call.by_number.take() {
        return Err(refusal);
    }
    run_edit(call, env, &plan)
}

fn run_edit(
    call: &Call<'_>,
    env: &Env<'_>,
    plan: &EditPlan,
) -> Result<Output> {
    let path = temp_file(env, call.ops.ids, plan.raw())?;
    env.edit(&path)
        .map_err(|why| keep_text(Error::new(Code::Io, why), &path))?;
    let left = edited_text(&path).map_err(|e| keep_text(e, &path))?;
    let Some(text) = plan.typed(&left) else {
        drop(fs::remove_file(&path));
        return Ok(Output::lines([plan.unchanged().cli()]));
    };
    let outcome = ops::edit(&call.ops, plan, &text, claim(call))
        .map_err(|e| keep_text(e, &path))?;
    // The edit is saved; a temp file that stays is only litter.
    drop(fs::remove_file(&path));
    Ok(Output::lines(call.told(&outcome)))
}

/// Writes the raw line to a new private temp file and returns its path.
fn temp_file(
    env: &Env<'_>,
    ids: &dyn IdSource,
    raw: &[u8],
) -> Result<PathBuf> {
    let dir = match (env.vars)("TMPDIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        Some(_) | None => PathBuf::from(FALLBACK_TMP),
    };
    let (path, mut file) = create_unique(&dir, ids)?;
    let written = file.write_all(&[raw, b"\n"].concat());
    drop(file);
    if let Err(e) = written {
        drop(fs::remove_file(&path));
        return Err(errs::io(Op::Write, &path, e));
    }
    Ok(path)
}

fn create_unique(
    dir: &Path,
    ids: &dyn IdSource,
) -> Result<(PathBuf, fs::File)> {
    let mut tries = 1;
    loop {
        let mut name = OsString::from("lsty-edit-");
        name.push(OsString::from_vec(ids.next(10)?.into_bytes()));
        name.push(".txt");
        let path = dir.join(name);
        let made = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path);
        match made {
            Ok(file) => return Ok((path, file)),
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && tries < NAME_TRIES =>
            {
                tries += 1;
            }
            Err(e) => return Err(errs::io(Op::Open, &path, e)),
        }
    }
}

/// What the editor left in the temp file.
fn edited_text(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| {
        let failed = Sys::ReadEdited(path.to_owned(), (&e).into());
        Error::new(Code::Io, failed)
    })
}

/// The error with the path of the temp file in its hint, so that nothing
/// typed is lost.
fn keep_text(err: Error, path: &Path) -> Error {
    let kept = errs::Hint::KeptIn(errs::lossy_path(path));
    let hint = err.hint_said().cloned().unwrap_or_default().with(kept);
    err.with_hint(hint)
}

#[cfg(test)]
mod editor_tests;

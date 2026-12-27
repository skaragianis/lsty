//! Reading and writing the todo and done files without losing a byte.
//!
//! [`write()`] goes through a synced temp file in the target's folder, a
//! rename and a folder sync, so the target holds either the old content or
//! the new, never half of either. A path is resolved through symlinks
//! first, so a link stays a link and the temp file lands beside the real
//! file.

#[cfg(test)]
use std::{error::Error as StdError, fmt, io};

use crate::{Vars, errs};

/// `name`, when it is set to something: an empty value counts as unset.
#[must_use]
pub fn non_empty(vars: &Vars<'_>, name: &str) -> Option<std::ffi::OsString> {
    vars(name).filter(|v| !v.is_empty())
}

/// Whether `data` is `start` and then each of `lines`: its text, then its
/// ending.
pub(crate) fn reads_as<'a>(
    data: &[u8],
    start: &[u8],
    mut lines: impl Iterator<Item = (&'a [u8], &'a [u8])>,
) -> bool {
    data.strip_prefix(start)
        .and_then(|rest| {
            lines.try_fold(rest, |rest, (text, ending)| {
                rest.strip_prefix(text)?.strip_prefix(ending)
            })
        })
        .is_some_and(<[u8]>::is_empty)
}

mod hooks;
mod names;
mod read;
mod resolve;
mod write;

pub use hooks::{Hooks, OsHooks};
pub(crate) use names::{base_name, base_name_text, file, folder_of};
pub(crate) use read::read_in;
pub use read::{Fetched, Stamp, read};
pub(crate) use resolve::resolve;
pub(crate) use write::{
    Halted, Planned, Settled, clean_orphans, finish_pending, known, write_all,
};
pub use write::{Kept, Target, write, write_in};

pub(crate) use crate::todotxt::clean;

#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod resolve_tests;
#[cfg(test)]
pub(crate) mod test_util;

/// The cause of the error a hook returns to stand for a process that died
/// at that point.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Crash;

#[cfg(test)]
impl fmt::Display for Crash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("fsio: simulated crash")
    }
}

#[cfg(test)]
impl StdError for Crash {}

/// The error a hook returns to simulate a crash.
#[cfg(test)]
pub(crate) fn crash() -> io::Error {
    io::Error::other(Crash)
}

/// Whether `err` is the simulated crash of a hook.
#[cfg(test)]
pub(crate) fn is_crash(err: &errs::Error) -> bool {
    StdError::source(err)
        .and_then(|s| s.downcast_ref::<io::Error>())
        .and_then(io::Error::get_ref)
        .is_some_and(<dyn StdError + Send + Sync>::is::<Crash>)
}

/// Whether `err` says a folder does not exist.
pub(crate) fn is_no_dir(err: &errs::Error) -> bool {
    let said = err.said().clauses();
    matches!(said, [errs::Clause::Fail(errs::Fail::FolderGone(_))])
}

//! Copies a file-sync tool leaves beside the todo or done file when two
//! machines changed it at once: Syncthing's `todo.sync-conflict-…txt`,
//! Dropbox's `todo (… conflicted copy …).txt` and Nextcloud's
//! `todo (conflicted copy …).txt`. They are only named: lsty never reads
//! or writes one.

use std::{fs, os::unix::ffi::OsStrExt as _, path::Path};

use crate::{
    config::Warning,
    discover::Found,
    errs::{Sys, lossy},
    fsio::base_name,
};

/// What the middle of Syncthing's name starts with, after the file's stem.
const SYNCTHING: &str = ".sync-conflict-";

/// What the middle of Dropbox's and Nextcloud's names holds.
const COPY_OF: &str = "conflicted copy ";

/// Whether `middle`, the text between a file's stem and extension in
/// another name, is what a sync tool adds to a conflict copy.
fn is_conflict(middle: &str) -> bool {
    if let Some(rest) = middle.strip_prefix(SYNCTHING) {
        // date-time-device, as 20241231-235959-ABCDEFG
        let mut parts = rest.split('-');
        let digits = |p: Option<&str>, n| {
            p.is_some_and(|p| {
                p.len() == n && p.bytes().all(|b| b.is_ascii_digit())
            })
        };
        return digits(parts.next(), 8)
            && digits(parts.next(), 6)
            && parts.next().is_some_and(|d| {
                !d.is_empty() && d.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            && parts.next().is_none();
    }
    // ` (NAME's conflicted copy DATE)`, maybe with ` (N)` after it
    middle.strip_prefix(" (").is_some_and(|rest| {
        rest.ends_with(')')
            && rest.split_once(COPY_OF).is_some_and(|(_, date)| {
                date.contains(|c: char| c.is_ascii_digit())
            })
    })
}

/// Where the extension of a file name starts, as `4` in `todo.txt`.
fn stem_len(file: &[u8]) -> usize {
    file.iter()
        .rposition(|&b| b == b'.')
        .filter(|&at| at > 0)
        .unwrap_or(file.len())
}

/// A file name split before its extension, as `todo` and `.txt`.
fn stem_of(file: &str) -> (&str, &str) {
    file.split_at(stem_len(file.as_bytes()))
}

/// The names in `names` that are conflict copies of the file called
/// `file`, sorted: its stem, what a sync tool adds, then its extension.
pub fn copies_of<'a>(
    file: &str,
    names: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let (stem, ext) = stem_of(file);
    let mut found: Vec<&str> = names
        .into_iter()
        .filter(|name| {
            name.strip_prefix(stem)
                .and_then(|rest| rest.strip_suffix(ext))
                .is_some_and(is_conflict)
        })
        .collect();
    found.sort_unstable();
    found
}

/// Whether `path` is a conflict copy of `file`, in its folder.
#[must_use]
pub fn is_copy_of(file: &Path, path: &Path) -> bool {
    let name = lossy(base_name(path).as_bytes());
    file.parent() == path.parent()
        && !copies_of(&lossy(base_name(file).as_bytes()), [name.as_str()])
            .is_empty()
}

/// A warning for each conflict copy beside the todo file and the done
/// file, the todo file's first. A folder that cannot be listed has none,
/// and one that holds both files is listed once.
pub fn warnings(found: &Found) -> Vec<Warning> {
    let files = [&found.todo, &found.done];
    let raws = files.map(|f| base_name(f).as_bytes());
    let sources = raws.map(lossy);
    let stems = raws.map(|raw| &raw[..stem_len(raw)]);
    let (mut at, mut names) = (None, Vec::new());
    let mut warnings = Vec::new();
    for (file, source) in files.into_iter().zip(&sources) {
        let Some(dir) = file.parent() else { continue };
        if at != Some(dir) {
            // only the names that start as a file does are made into text
            let entries = fs::read_dir(dir).into_iter().flatten().flatten();
            names = entries
                .filter_map(|e| {
                    let name = e.file_name();
                    let name = name.as_bytes();
                    let like = stems.iter().any(|s| name.starts_with(s));
                    like.then(|| lossy(name))
                })
                .collect();
            at = Some(dir);
        }
        let copies = copies_of(source, names.iter().map(String::as_str));
        warnings.extend(copies.into_iter().map(|copy| {
            Warning::new(source, Sys::ConflictCopy(copy.to_owned()))
        }));
    }
    warnings
}

#[cfg(test)]
mod tests;

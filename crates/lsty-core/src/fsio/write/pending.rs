//! The record of a write of several files: what it still had to rename.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the finish is read by the locked writes")
)]

use std::{
    ffi::{OsStr, OsString},
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::ffi::{OsStrExt, OsStringExt},
    },
    path::{Path, PathBuf},
};

use rustix::{
    fs::{AtFlags, CWD, statat},
    io::Errno,
};

use super::{
    Hooks, Stamp, base_name, folder_of, is_orphan_name, move_into,
    open_folder, remove_quietly, settle,
};
use crate::{
    errs,
    errs::{Op, io_at},
    fsio,
};

/// The first field of the record: what it is and the version of its form.
const TAG: &[u8] = b"lsty-pending 1";

/// The record of the todo file `todo`: `.<todo>.lsty-pending`.
pub(super) fn pending_name(todo: &Path) -> OsString {
    let mut name = OsString::from(".");
    name.push(base_name(todo));
    name.push(".lsty-pending");
    name
}

fn pending_path(todo: &Path) -> PathBuf {
    folder_of(todo).join(pending_name(todo))
}

/// A file of the write, as the record holds it.
pub(super) struct Entry {
    pub(super) target: PathBuf,
    pub(super) temp: OsString,
    pub(super) read: Option<Stamp>,
    pub(super) temp_stamp: Stamp,
}

/// The files of a write, in the order they are renamed.
pub(super) struct Pending {
    pub(super) entries: Vec<Entry>,
}

impl Pending {
    /// NUL-ended fields: the tag, then four for each entry (its path, its
    /// temp's name, the stamp it was read with, the stamp of its temp).
    pub(super) fn bytes(&self) -> Vec<u8> {
        let mut out = TAG.to_vec();
        out.push(0);
        for e in &self.entries {
            let (read, made) =
                (stamp_text(e.read), stamp_text(Some(e.temp_stamp)));
            let fields = [
                e.target.as_os_str().as_bytes(),
                e.temp.as_bytes(),
                read.as_bytes(),
                made.as_bytes(),
            ];
            for field in fields {
                out.extend_from_slice(field);
                out.push(0);
            }
        }
        out
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut fields = bytes.strip_suffix(&[0])?.split(|&b| b == 0);
        if fields.next()? != TAG {
            return None;
        }
        let fields: Vec<&[u8]> = fields.collect();
        let (chunks, rest) = fields.as_chunks::<4>();
        if !rest.is_empty() {
            return None;
        }
        let entries = chunks.iter().map(Entry::parse);
        Some(Self {
            entries: entries.collect::<Option<_>>()?,
        })
    }
}

impl Entry {
    fn parse(fields: &[&[u8]; 4]) -> Option<Self> {
        let [target, temp, read, temp_stamp] = fields;
        let target = Path::new(OsStr::from_bytes(target));
        // The temp of its target, so a record unlinks and renames only
        // what a write of lsty makes.
        if target.file_name().is_none()
            || !is_orphan_name(temp, base_name(target).as_bytes())
        {
            return None;
        }
        Some(Self {
            target: target.to_owned(),
            temp: OsString::from_vec(temp.to_vec()),
            read: if *read == b"-" {
                None
            } else {
                Some(parse_stamp(read)?)
            },
            temp_stamp: parse_stamp(temp_stamp)?,
        })
    }
}

/// `-` for none, else the five numbers of the stamp.
pub(super) fn stamp_text(stamp: Option<Stamp>) -> String {
    let Some(s) = stamp else {
        return "-".to_owned();
    };
    format!("{}:{}:{}:{}:{}", s.dev, s.ino, s.len, s.secs, s.nanos)
}

pub(super) fn parse_stamp(text: &[u8]) -> Option<Stamp> {
    let text = std::str::from_utf8(text).ok()?;
    let [dev, ino, len, secs, nanos] =
        text.split(':').collect::<Vec<_>>().try_into().ok()?;
    Some(Stamp {
        dev: dev.parse().ok()?,
        ino: ino.parse().ok()?,
        len: len.parse().ok()?,
        secs: secs.parse().ok()?,
        nanos: nanos.parse().ok()?,
    })
}

/// What a finish did to a stopped write.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    /// It renamed the files it had left, which these are.
    Finished(Vec<PathBuf>),
    /// A file changed since the stop: it renamed nothing, and removed the
    /// temps. These are the files that changed.
    Changed(Vec<PathBuf>),
}

/// Whether the record of a stopped write of the todo file `todo` is there.
pub(crate) fn pending_at(todo: &Path) -> errs::Result<bool> {
    let path = pending_path(todo);
    match statat(CWD, &path, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true),
        Err(Errno::NOENT) => Ok(false),
        Err(e) => Err(io_at((Op::Read, todo), (Op::Lstat, &path), e.into())),
    }
}

/// Finishes the write that stopped after its first rename, when every file
/// proves it is safe: a file renamed still has its temp's stamp, a file not
/// yet renamed still has the stamp it was read with and its temp is there
/// with its own. A file that cannot be looked at proves nothing. Anything
/// else removes the temps and renames nothing. Dropped unsaid: a record
/// that cannot be read, for it holds nothing to act on; one that is not
/// whole or not lsty's own, for a torn record dates from before the first
/// rename and a foreign one is not lsty's to act on; one of a write that
/// renamed none of its files, whatever else is gone since; and one of a
/// write that renamed all of them. The caller holds the exclusive lock.
pub(crate) fn finish_pending<H: Hooks + ?Sized>(
    todo: &Path,
    hooks: &H,
) -> errs::Result<Option<Settled>> {
    let path = pending_path(todo);
    let record = fsio::read(&path).ok().and_then(|r| Pending::parse(&r.data));
    let Some(record) = record else {
        remove_path(&path);
        return Ok(None);
    };
    let seen: Vec<_> = record.entries.iter().map(Seen::of).collect();
    let renamed = seen.iter().take_while(|s| s.temp.is_none()).count();
    let dirs: Option<Vec<_>> = seen.iter().map(Seen::dir).collect();
    let stopped = Stopped {
        record: &record,
        seen: &seen,
        renamed,
    };
    let settled = match dirs {
        // The first file's temp is there: nothing was renamed.
        _ if renamed == 0 => None,
        Some(dirs) => stopped.settle(&dirs, hooks)?,
        None => Some(stopped.give_up()),
    };
    remove_path(&path);
    Ok(settled)
}

fn remove_path(path: &Path) {
    // Gone already is as good as removed.
    rustix::fs::unlinkat(CWD, path, AtFlags::empty()).unwrap_or_default();
}

/// What is at an entry's two names; the folder is none when it or a name in
/// it could not be looked at.
struct Seen {
    dir: Option<OwnedFd>,
    /// The stamp of the target, none when absent.
    target: Option<Stamp>,
    /// The stamp of the temp, none when it is gone: it was renamed.
    temp: Option<Stamp>,
}

impl Seen {
    fn of(entry: &Entry) -> Self {
        let unseen = Self {
            dir: None,
            target: None,
            temp: None,
        };
        let Ok(dir) = open_folder(&entry.target) else {
            return unseen;
        };
        let stamp = |name: &OsStr| match statat(
            dir.as_fd(),
            name,
            AtFlags::SYMLINK_NOFOLLOW,
        ) {
            Ok(stat) => Ok(Some(Stamp::of(&stat))),
            Err(Errno::NOENT) => Ok(None),
            Err(e) => Err(e),
        };
        let (Ok(target), Ok(temp)) =
            (stamp(base_name(&entry.target)), stamp(&entry.temp))
        else {
            return unseen;
        };
        Self {
            target,
            temp,
            dir: Some(dir),
        }
    }

    fn dir(&self) -> Option<BorrowedFd<'_>> {
        self.dir.as_ref().map(AsFd::as_fd)
    }
}

/// A stopped write as the finish finds it: what is at each name, and how
/// many files were renamed.
struct Stopped<'a> {
    record: &'a Pending,
    seen: &'a [Seen],
    renamed: usize,
}

impl Stopped<'_> {
    /// Whether `entries[i]` is as the stop left it: the first `renamed`
    /// are renamed and have their temp's stamp, the others are as read and
    /// have their temp.
    fn proves(&self, i: usize) -> bool {
        let (e, s) = (&self.record.entries[i], &self.seen[i]);
        if i < self.renamed {
            s.target == Some(e.temp_stamp)
        } else {
            s.target == e.read && s.temp == Some(e.temp_stamp)
        }
    }

    /// The files that renamed some and not all, in order: finished when
    /// every file proves it, else given up. None when all were renamed.
    fn settle<H: Hooks + ?Sized>(
        &self,
        dirs: &[BorrowedFd<'_>],
        hooks: &H,
    ) -> errs::Result<Option<Settled>> {
        let entries = &self.record.entries;
        if self.renamed == entries.len() {
            return Ok(None);
        }
        if (0..entries.len()).any(|i| !self.proves(i)) {
            return Ok(Some(self.give_up()));
        }
        let mut left = Vec::new();
        for (e, &dir) in entries.iter().zip(dirs).skip(self.renamed) {
            hooks.before_rename(&e.target)?;
            move_into(dir, &e.target, &e.temp)?;
            settle(dir, &e.target, hooks)?;
            left.push(e.target.clone());
        }
        Ok(Some(Settled::Finished(left)))
    }

    /// Removes the temps left, and names what changed.
    fn give_up(&self) -> Settled {
        let mut changed = Vec::new();
        for (i, (e, s)) in
            self.record.entries.iter().zip(self.seen).enumerate()
        {
            if !self.proves(i) {
                changed.push(e.target.clone());
            }
            if let Some(dir) = s.dir() {
                remove_quietly(dir, &e.temp);
            }
        }
        Settled::Changed(changed)
    }
}

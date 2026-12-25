//! The record of a write of several files: what it still had to rename.

use std::{
    ffi::{OsStr, OsString},
    io::{self, Write as _},
    iter,
    os::{
        fd::BorrowedFd,
        unix::ffi::{OsStrExt, OsStringExt},
    },
    path::{Path, PathBuf},
};

use rustix::{
    fs::{AtFlags, Stat, statat},
    io::Errno,
};

use super::{
    Folders, Hooks, Stamp, base_name, base_name_text, folder_of,
    is_orphan_name, move_into, remove_quietly, settle, sync_folder,
};
use crate::{
    errs::{self, Clause, Op, Settle, io_at},
    fsio::read::{read, read_at},
};

/// The first field of the record: what it is and the version of its form.
const TAG: &[u8] = b"lsty-pending 1";

/// What the record's name adds to the todo file's.
pub(super) const SUFFIX: &str = ".lsty-pending";

/// The longest a stamp gets: five numbers of 20 characters, and between
/// them a colon.
const STAMP_LEN: usize = 104;

/// The record of the todo file `todo`: `.<todo>.lsty-pending`.
pub(super) fn pending_name(todo: &Path) -> OsString {
    let base = base_name(todo);
    let mut name = OsString::with_capacity(1 + base.len() + SUFFIX.len());
    name.push(".");
    name.push(base);
    name.push(SUFFIX);
    name
}

fn pending_path(todo: &Path) -> PathBuf {
    folder_of(todo).join(pending_name(todo))
}

/// A file of the write, as the record holds it.
pub(super) struct Entry<'a> {
    pub(super) target: &'a Path,
    pub(super) temp: OsString,
    pub(super) read: Option<Stamp>,
    pub(super) temp_stamp: Stamp,
}

/// The files of a write, in the order they are renamed.
pub(super) struct Pending<'a> {
    pub(super) entries: Vec<Entry<'a>>,
}

impl<'a> Pending<'a> {
    /// NUL-ended fields: the tag, then four for each entry (its path, its
    /// temp's name, the stamp it was read with, the stamp of its temp).
    pub(super) fn bytes(&self) -> Vec<u8> {
        let texts = self.entries.iter().map(|e| {
            e.target.as_os_str().len() + e.temp.len() + 2 * (1 + STAMP_LEN)
        });
        let mut out = Vec::with_capacity(TAG.len() + 1 + texts.sum::<usize>());
        out.extend_from_slice(TAG);
        out.push(0);
        for e in &self.entries {
            for field in [e.target.as_os_str().as_bytes(), e.temp.as_bytes()] {
                out.extend_from_slice(field);
                out.push(0);
            }
            put_stamp(&mut out, e.read);
            put_stamp(&mut out, Some(e.temp_stamp));
        }
        out
    }

    /// The record in `bytes`, when it is whole and names the temp of each
    /// of its files as a write does.
    fn parse(bytes: &'a [u8]) -> Option<Self> {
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

impl<'a> Entry<'a> {
    fn parse(fields: &[&'a [u8]; 4]) -> Option<Self> {
        let [target, temp, read, temp_stamp] = fields;
        let target = Path::new(OsStr::from_bytes(target));
        if !is_orphan_name(temp, base_name(target).as_bytes()) {
            return None;
        }
        Some(Self {
            target,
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

/// Adds the field of `stamp` to `out`: `-` for none, else its five
/// numbers.
pub(super) fn put_stamp(out: &mut Vec<u8>, stamp: Option<Stamp>) {
    match stamp {
        None => out.push(b'-'),
        Some(s) => {
            write!(
                out,
                "{}:{}:{}:{}:{}",
                s.dev, s.ino, s.len, s.secs, s.nanos
            )
            .ok();
        }
    }
    out.push(0);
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

/// What a finish did to a stopped write, and the files it tells of: the
/// ones it renamed when finished; when given up, which renames nothing and
/// removes the temps, the ones that changed since the stop, or with none
/// of those the ones not renamed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Settled(pub(crate) Settle, pub(crate) Vec<PathBuf>);

impl Settled {
    fn of(settle: Settle, files: &[&Seen<'_>]) -> Self {
        let targets = files.iter().map(|s| s.entry.target.to_owned());
        Self(settle, targets.collect())
    }

    /// What it says, with the files by name.
    pub(crate) fn said(&self) -> Clause {
        let names = self.1.iter().map(|f| base_name_text(f)).collect();
        Clause::Pending(names, self.0)
    }
}

/// Finishes the write that stopped after its first rename, when every file
/// proves it is safe: a file renamed still has its temp's stamp, a file not
/// yet renamed still has the stamp it was read with and its temp is there with
/// its own. A file that cannot be looked at proves nothing. Anything else
/// removes the temps and renames nothing. First of all it syncs the folders of
/// the files renamed, for the stop may have come before that: a sync that
/// fails lets no further file be renamed. A look or such a sync that fails for
/// a reason that passes by itself ([`known`]) is the error instead, with
/// nothing changed: the next write looks again. Dropped unsaid: a record that
/// cannot be read, for it holds nothing to act on; one that is not whole or
/// not lsty's own, for a torn record dates from before the first rename and a
/// foreign one is not lsty's to act on; one of a write that renamed none of
/// its files, whatever else is gone since; and one of a write that renamed all
/// of them. `todo` and `others` are the files of the list the caller writes: a
/// record that does not name `todo` is not lsty's own, and one that names a
/// file outside the list is given up, that file and its temp left alone. The
/// record is read and removed in one open folder, so that of another list put
/// at its path since is left.
/// The caller holds the exclusive lock.
pub(crate) fn finish_pending<H: Hooks + ?Sized>(
    todo: &Path,
    others: &[&Path],
    hooks: &H,
) -> errs::Result<Option<Settled>> {
    finish_looking(todo, others, hooks, &|_| Ok(()))
}

/// Runs before each look of a finish at a path: an error stands for that of
/// the look.
pub(super) type Look<'l> = &'l dyn Fn(&Path) -> io::Result<()>;

/// [`finish_pending`], with `look` before each look.
pub(super) fn finish_looking<H: Hooks + ?Sized>(
    todo: &Path,
    others: &[&Path],
    hooks: &H,
    look: Look<'_>,
) -> errs::Result<Option<Settled>> {
    let path = pending_path(todo);
    let list: Vec<&Path> =
        iter::once(todo).chain(others.iter().copied()).collect();
    let mut folders = Folders::default();
    let home = folders.slot(&path)?;
    let read = look_at(look, &path, || read_at(folders.fd(home), &path))?;
    let record = read.as_ref().and_then(|r| Pending::parse(&r.data));
    let record = record.filter(|r| r.entries.iter().any(|e| e.target == todo));
    let seen = match &record {
        Some(record) => record.seen(&mut folders, look)?,
        None => Vec::new(),
    };
    let settled = finish(&seen, &list, hooks)?;
    remove_quietly(folders.fd(home), base_name(&path));
    Ok(settled)
}

/// The temps that the record at `path` names: what finishes the stopped
/// write of its list. A record that proves nothing names none.
pub(super) fn named(path: &Path) -> errs::Result<Vec<OsString>> {
    let read = known(read(path))?;
    let record = read.as_ref().and_then(|r| Pending::parse(&r.data));
    let entries = record.into_iter().flat_map(|r| r.entries);
    Ok(entries.map(|e| e.temp).collect())
}

/// What `find` finds at `at`, as [`known`] tells it, after `look`.
fn look_at<T>(
    look: Look<'_>,
    at: &Path,
    find: impl FnOnce() -> errs::Result<T>,
) -> errs::Result<Option<T>> {
    let looked = look(at).map_err(|e| errs::io(Op::Read, at, e));
    known(looked.and_then(|()| find()))
}

/// What a look found, none when it failed: that proves nothing, and a
/// fault that lasts must not block the list. A failure that passes by
/// itself, a call interrupted or short of a free descriptor or of memory,
/// stays an error.
pub(crate) fn known<T>(found: errs::Result<T>) -> errs::Result<Option<T>> {
    let passes = |e: &errs::Error| {
        let cause = std::error::Error::source(e);
        let cause = cause.and_then(|s| s.downcast_ref::<io::Error>());
        matches!(
            cause.and_then(Errno::from_io_error),
            Some(Errno::INTR | Errno::MFILE | Errno::NFILE | Errno::NOMEM)
        )
    };
    match found {
        Err(e) if passes(&e) => Err(e),
        found => Ok(found.ok()),
    }
}

impl<'a> Pending<'a> {
    /// How each of its files is found, in their order.
    fn seen<'f>(
        &'f self,
        folders: &'f mut Folders<'a>,
        look: Look<'_>,
    ) -> errs::Result<Vec<Seen<'f>>> {
        let slots = self.entries.iter().map(|e| {
            look_at(look, folder_of(e.target), || folders.slot(e.target))
        });
        let slots = slots.collect::<errs::Result<Vec<_>>>()?;
        let seen = self.entries.iter().zip(slots).map(|(e, slot)| {
            Seen::of(e, slot.map(|slot| folders.fd(slot)), look)
        });
        seen.collect()
    }
}

/// Finishes the write of the files `seen`, or gives it up; `list` holds the
/// files of the list written now.
fn finish<H: Hooks + ?Sized>(
    seen: &[Seen<'_>],
    list: &[&Path],
    hooks: &H,
) -> errs::Result<Option<Settled>> {
    // All that follows rests on the files renamed, a retry of the command
    // after a write given up too.
    let synced = sync_renamed(seen, hooks)?;
    let begun = seen.first().is_some_and(|s| s.renamed);
    if !begun || seen.iter().all(Seen::is_over) {
        return Ok(None);
    }
    let left: Vec<_> = seen.iter().filter(|s| !s.renamed).collect();
    // Only what a write of this list makes is renamed or removed.
    let ours = |s: &&Seen<'_>| list.contains(&s.entry.target);
    let safe = |s: &Seen<'_>| s.whole && ours(&s);
    if synced && seen.iter().all(safe) {
        return rename_left(&left, hooks).map(Some);
    }
    for s in seen.iter().filter(ours) {
        if let Some(dir) = s.dir {
            remove_quietly(dir, &s.entry.temp);
        }
    }
    Ok(Some(given_up(seen, &left)))
}

/// Syncs the folder of each file renamed. Tells whether all could be.
fn sync_renamed<H: Hooks + ?Sized>(
    seen: &[Seen<'_>],
    hooks: &H,
) -> errs::Result<bool> {
    let mut synced = true;
    for s in seen.iter().filter(|s| s.renamed) {
        if let Some(dir) = s.dir {
            let at = folder_of(s.entry.target);
            synced &= known(sync_folder(dir, at, hooks))?.is_some();
        }
    }
    Ok(synced)
}

/// Names what changed, else the files `left`.
fn given_up(seen: &[Seen<'_>], left: &[&Seen<'_>]) -> Settled {
    let changed: Vec<_> = seen.iter().filter(|s| s.changed).collect();
    if changed.is_empty() {
        Settled::of(Settle::Failed, left)
    } else {
        Settled::of(Settle::Changed, &changed)
    }
}

/// Renames the files `left`, in order. An error holds the note of the files
/// renamed before it, which no later finish tells of, and leads with those
/// still left.
fn rename_left<H: Hooks + ?Sized>(
    left: &[&Seen<'_>],
    hooks: &H,
) -> errs::Result<Settled> {
    let mut done = 0;
    let step = |done: &mut usize| {
        for s in left {
            let target = s.entry.target;
            hooks.before_rename(target)?;
            // A file without its folder is one changed, never left.
            if let Some(dir) = s.dir {
                move_into(dir, target, &s.entry.temp)?;
                *done += 1;
                settle(dir, target, hooks)?;
            }
        }
        Ok(())
    };
    step(&mut done).map_err(|e: errs::Error| {
        let e = match &left[..done] {
            [] => e,
            renamed => {
                let said = Settled::of(Settle::Finished, renamed).said();
                e.with_note(said.into())
            }
        };
        match &left[done..] {
            [] => e,
            left => e.led_by(Settled::of(Settle::Failed, left).said()),
        }
    })?;
    Ok(Settled::of(Settle::Finished, left))
}

/// How the finish finds a file of the stopped write.
struct Seen<'f> {
    entry: &'f Entry<'f>,
    /// None when it or a name in it could not be looked at: the file then
    /// counts as renamed and as changed.
    dir: Option<BorrowedFd<'f>>,
    /// Its temp is gone and it is not as it was read.
    renamed: bool,
    /// It is as the stop left it: renamed with its temp's stamp, or as it
    /// was read beside its whole temp.
    whole: bool,
    /// It is not, and not only for want of its temp.
    changed: bool,
}

impl<'f> Seen<'f> {
    fn of(
        entry: &'f Entry<'f>,
        dir: Option<BorrowedFd<'f>>,
        look: Look<'_>,
    ) -> errs::Result<Self> {
        let unknown = Self {
            entry,
            dir: None,
            renamed: true,
            whole: false,
            changed: true,
        };
        let Some(open) = dir else {
            return Ok(unknown);
        };
        let stat = |name: &OsStr| {
            let at = folder_of(entry.target).join(name);
            look_at(look, &at, || stat_at(open, entry.target, &at))
        };
        let target = stat(base_name(entry.target))?;
        let (Some(target), Some(temp)) = (target, stat(&entry.temp)?) else {
            return Ok(unknown);
        };
        let as_read = target.as_ref().map(Stamp::of) == entry.read;
        let gone = temp.is_none();
        let new = temp.or(target).as_ref().map(Stamp::of_temp);
        let whole = new == Some(entry.temp_stamp) && gone != as_read;
        Ok(Self {
            entry,
            dir,
            renamed: gone && !as_read,
            whole,
            changed: !(whole || gone && as_read),
        })
    }

    /// Whether it was seen to be renamed.
    fn is_over(&self) -> bool {
        self.renamed && self.dir.is_some()
    }
}

/// What is at `at`, a name in the open folder of `target`; none when nothing
/// is.
fn stat_at(
    open: BorrowedFd<'_>,
    target: &Path,
    at: &Path,
) -> errs::Result<Option<Stat>> {
    match statat(open, base_name(at), AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => Ok(Some(stat)),
        Err(Errno::NOENT) => Ok(None),
        Err(e) => Err(io_at((Op::Write, target), (Op::Lstat, at), e.into())),
    }
}

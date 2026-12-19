use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Write},
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
};

use rustix::{
    fs::{
        AtFlags, CWD, FileType, Mode, OFlags, fchmod, fstat, openat, renameat,
        statat, unlinkat,
    },
    io::Errno,
};

use self::pending::{Entry, Pending, pending_name};
use super::{Hooks, Stamp, base_name, folder_of, read::MAX_LEN};
use crate::{
    errs,
    errs::{Op, io_at},
};

/// The mode of a new file before the umask.
const NEW_FILE_MODE: Mode = Mode::from_bits_truncate(0o666);

/// A resolved path and the mode it was read with; none when it was not
/// there.
#[derive(Clone, Copy)]
pub struct Kept<'a> {
    /// The path.
    pub path: &'a Path,
    /// The permission bits it was read with.
    pub mode: Option<Mode>,
}

/// Replaces `path` with `data` through a synced temp file in the same
/// folder, a rename and a folder sync. `path` is a resolved path: its
/// folder is opened once, and every later step names a file of that
/// folder, never a path. The file keeps `mode`, the permission bits it was
/// read with; none when it was not there, and the file is made with the
/// default. A failure before the rename removes the temp file and leaves
/// the target as it was.
pub fn write<H: Hooks + ?Sized>(
    file: Kept<'_>,
    data: &[u8],
    hooks: &H,
) -> errs::Result<()> {
    write_within(file, data, hooks, MAX_LEN)
}

/// `write`, refusing data over `max` bytes.
fn write_within<H: Hooks + ?Sized>(
    file: Kept<'_>,
    data: &[u8],
    hooks: &H,
    max: u64,
) -> errs::Result<()> {
    let open = open_folder(file.path)?;
    let folder = open.as_fd();
    write_in_within(Target { folder, file }, data, hooks, max)
}

/// A file of [`write_all`]: where it goes, the stamp it was read with (none
/// when it was not there) and its new bytes.
#[derive(Clone, Copy)]
pub(crate) struct Planned<'a> {
    pub(crate) kept: Kept<'a>,
    pub(crate) read: Option<Stamp>,
    pub(crate) data: &'a [u8],
}

/// The folders a write holds open, each once, so a folder renamed between
/// two steps cannot take a later one.
#[derive(Default)]
struct Folders<'a>(Vec<(&'a Path, OwnedFd)>);

impl<'a> Folders<'a> {
    /// The place of the folder of `path`, opened when it is new.
    fn slot(&mut self, path: &'a Path) -> errs::Result<usize> {
        let dir = folder_of(path);
        if let Some(at) = self.0.iter().position(|(d, _)| *d == dir) {
            return Ok(at);
        }
        self.0.push((dir, open_folder(path)?));
        Ok(self.0.len() - 1)
    }

    fn fd(&self, slot: usize) -> BorrowedFd<'_> {
        self.0[slot].1.as_fd()
    }
}

/// Writes each of `files` in order, as `write` does, but opens each folder
/// once and writes every file of it through that handle. Two or more files
/// first write down, in the file `pending` names the folder of, what is
/// still to rename, so a stop after the first rename leaves a record of
/// the rest.
pub(crate) fn write_all<'a, H: Hooks + ?Sized>(
    pending: &'a Path,
    files: &[Planned<'a>],
    hooks: &H,
) -> errs::Result<()> {
    write_all_within(pending, files, hooks, MAX_LEN)
}

/// `write_all`, refusing data over `max` bytes.
fn write_all_within<'a, H: Hooks + ?Sized>(
    pending: &'a Path,
    files: &[Planned<'a>],
    hooks: &H,
    max: u64,
) -> errs::Result<()> {
    let mut folders = Folders::default();
    let slots = files
        .iter()
        .map(|f| folders.slot(f.kept.path))
        .collect::<errs::Result<Vec<_>>>()?;
    if files.len() < 2 {
        for (f, slot) in files.iter().zip(slots) {
            let folder = folders.fd(slot);
            let target = Target {
                folder,
                file: f.kept,
            };
            write_in_within(target, f.data, hooks, max)?;
        }
        return Ok(());
    }
    let record = folders.slot(pending)?;
    Several {
        files,
        folders,
        slots,
        record,
        pending,
        recorded: false,
        hooks,
        max,
    }
    .run()
}

/// A write of two or more files, with its folders open.
struct Several<'a, 'h, H: ?Sized> {
    files: &'h [Planned<'a>],
    folders: Folders<'a>,
    slots: Vec<usize>,
    record: usize,
    pending: &'a Path,
    /// Whether the record's name is the write's own to remove.
    recorded: bool,
    hooks: &'h H,
    max: u64,
}

impl<H: Hooks + ?Sized> Several<'_, '_, H> {
    fn target(&self, i: usize) -> Target<'_> {
        let folder = self.folders.fd(self.slots[i]);
        Target {
            folder,
            file: self.files[i].kept,
        }
    }

    fn run(mut self) -> errs::Result<()> {
        self.stage().inspect_err(|_| self.discard())?;
        self.rename_all()?;
        self.drop_record();
        Ok(())
    }

    /// Writes every temp, then the record of them, and syncs the folders
    /// that hold one of them but the first file's, which its rename syncs.
    fn stage(&mut self) -> errs::Result<()> {
        for f in self.files {
            check_len(f.kept.path, f.data, self.max)?;
        }
        let mut entries = Vec::new();
        for (i, f) in self.files.iter().enumerate() {
            let temp_stamp = write_temp(self.target(i), f.data, self.hooks)?;
            entries.push(Entry {
                target: f.kept.path.to_owned(),
                temp: temp_name(base_name(f.kept.path)),
                read: f.read,
                temp_stamp,
            });
        }
        let record = Target {
            folder: self.folders.fd(self.record),
            file: Kept {
                path: self.pending,
                mode: None,
            },
        };
        let bytes = Pending { entries }.bytes();
        let name = pending_name(self.pending);
        // Anything but a file at the record's name is not lsty's: the
        // write goes on without a record and leaves it. A file there is
        // gone, for the finish before the write removed it.
        let filled = fill_temp(record, &name, &bytes, self.hooks);
        self.recorded = filled.is_ok() || !is_other(record.folder, &name);
        if self.recorded {
            filled?;
        }
        for (n, (dir, fd)) in self.folders.0.iter().enumerate() {
            if n != self.slots[0] {
                sync_folder(fd.as_fd(), dir, self.hooks)?;
            }
        }
        Ok(())
    }

    /// Renames in order. A rename that fails at the first file leaves
    /// nothing behind; after it the record and the later temps stay, for a
    /// finish.
    fn rename_all(&self) -> errs::Result<()> {
        for (i, f) in self.files.iter().enumerate() {
            let (dir, shown) = (self.folders.fd(self.slots[i]), f.kept.path);
            self.hooks.before_rename(shown)?;
            let temp = temp_name(base_name(shown));
            let moved = move_into(dir, shown, &temp);
            if i == 0 && moved.is_err() {
                self.discard();
            }
            moved?;
            settle(dir, shown, self.hooks)?;
        }
        Ok(())
    }

    fn drop_record(&self) {
        if !self.recorded {
            return;
        }
        remove_quietly(
            self.folders.fd(self.record),
            &pending_name(self.pending),
        );
    }

    /// Removes every temp and the record.
    fn discard(&self) {
        for (i, f) in self.files.iter().enumerate() {
            let temp = temp_name(base_name(f.kept.path));
            remove_quietly(self.folders.fd(self.slots[i]), &temp);
        }
        self.drop_record();
    }
}

/// Whether `name` in the folder `dir` is there and not a file.
fn is_other(dir: BorrowedFd<'_>, name: &OsStr) -> bool {
    statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|s| {
        FileType::from_raw_mode(s.st_mode) != FileType::RegularFile
    })
}

fn open_folder(path: &Path) -> errs::Result<OwnedFd> {
    let dir = folder_of(path);
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    openat(CWD, dir, flags, Mode::empty())
        .map_err(|e| io_at((Op::Write, path), (Op::Open, dir), e.into()))
}

/// A file to write: the open folder it is in, the path that stands for it
/// in hooks and errors, and its permission bits, none when it is new.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    /// The open folder.
    pub folder: BorrowedFd<'a>,
    /// The file in it.
    pub file: Kept<'a>,
}

/// `write` for `target`, with the mode its caller read it with. Nothing
/// here follows a path, so a link put at its name since is replaced, not
/// written through.
pub fn write_in<H: Hooks + ?Sized>(
    target: Target<'_>,
    data: &[u8],
    hooks: &H,
) -> errs::Result<()> {
    write_in_within(target, data, hooks, MAX_LEN)
}

fn write_in_within<H: Hooks + ?Sized>(
    target: Target<'_>,
    data: &[u8],
    hooks: &H,
    max: u64,
) -> errs::Result<()> {
    let (dir, shown) = (target.folder, target.file.path);
    check_len(shown, data, max)?;
    write_temp(target, data, hooks)?;
    hooks.before_rename(shown)?;
    let temp = temp_name(base_name(shown));
    move_into(dir, shown, &temp)
        .inspect_err(|_| remove_quietly(dir, &temp))?;
    settle(dir, shown, hooks)
}

/// Refuses `data` over `max` bytes.
fn check_len(shown: &Path, data: &[u8], max: u64) -> errs::Result<()> {
    if data.len() as u64 > max {
        let err = io::ErrorKind::FileTooLarge.into();
        return Err(io_at((Op::Write, shown), (Op::Write, shown), err));
    }
    Ok(())
}

/// Renames `temp` of the folder `dir` over `shown`.
fn move_into(
    dir: BorrowedFd<'_>,
    shown: &Path,
    temp: &OsStr,
) -> errs::Result<()> {
    renameat(dir, temp, dir, base_name(shown)).map_err(|e| {
        let at = folder_of(shown).join(temp);
        errs::io_rename(&at, shown, rename_cause(e.into()))
    })
}

/// The steps after a rename: the folder sync, and the hooks around it.
fn settle<H: Hooks + ?Sized>(
    dir: BorrowedFd<'_>,
    shown: &Path,
    hooks: &H,
) -> errs::Result<()> {
    hooks.after_rename(shown)?;
    sync_folder(dir, folder_of(shown), hooks)?;
    hooks.after_dir_sync(shown)?;
    Ok(())
}

/// Renaming a file over a folder is `file exists`, whatever the system
/// says.
fn rename_cause(err: io::Error) -> io::Error {
    if err.kind() == io::ErrorKind::IsADirectory {
        return io::Error::from(Errno::EXIST);
    }
    err
}

fn sync_folder<H: Hooks + ?Sized>(
    dir: BorrowedFd<'_>,
    at: &Path,
    hooks: &H,
) -> errs::Result<()> {
    let fail = |op| move |e| io_at((Op::Sync, at), (op, at), e);
    let folder = dir.try_clone_to_owned().map_err(fail(Op::Open))?;
    hooks.sync_dir(&File::from(folder)).map_err(fail(Op::Sync))
}

/// `.<file>.lsty-<pid>.tmp`.
fn temp_name(name: &OsStr) -> OsString {
    let mut temp = OsString::from(".");
    temp.push(name);
    temp.push(format!(".lsty-{}.tmp", std::process::id()));
    temp
}

/// The temp file of `path`, in its folder.
#[cfg(test)]
fn temp_path(path: &Path) -> std::path::PathBuf {
    path.with_file_name(temp_name(base_name(path)))
}

fn remove_quietly(dir: BorrowedFd<'_>, temp: &OsStr) {
    // The temp file may already be gone; nothing more can be done.
    unlinkat(dir, temp, AtFlags::empty()).unwrap_or_default();
}

/// Writes the temp file of `target`, synced, and returns its stamp. A
/// failure removes it.
fn write_temp<H: Hooks + ?Sized>(
    target: Target<'_>,
    data: &[u8],
    hooks: &H,
) -> errs::Result<Stamp> {
    let (dir, shown) = (target.folder, target.file.path);
    let name = temp_name(base_name(shown));
    // A temp of this name left by a process that had this one's id.
    match unlinkat(dir, &name, AtFlags::empty()) {
        Err(e) if e != Errno::NOENT => {
            let at = folder_of(shown).join(&name);
            return Err(io_at(
                (Op::Write, shown),
                (Op::Remove, &at),
                e.into(),
            ));
        }
        _ => {}
    }
    fill_temp(target, &name, data, hooks)
        .inspect_err(|_| remove_quietly(dir, &name))
}

/// Makes the file `name` in the folder of `target`, with `data`, synced.
fn fill_temp<H: Hooks + ?Sized>(
    target: Target<'_>,
    name: &OsStr,
    data: &[u8],
    hooks: &H,
) -> errs::Result<Stamp> {
    let shown = target.file.path;
    let temp = &folder_of(shown).join(name);
    let at = |op: Op| move |e| io_at((Op::Write, shown), (op, temp), e);
    let mut file = create_temp(target, name)?;
    file.write_all(data).map_err(at(Op::Write))?;
    hooks.sync_file(&file).map_err(at(Op::Sync))?;
    let stat = fstat(&file).map_err(|e| at(Op::Lstat)(e.into()))?;
    // The file is closed by dropping it. std cannot report a failed close,
    // and the data is already synced, so nothing is lost by not seeing it.
    Ok(Stamp::of(&stat))
}

fn create_temp(target: Target<'_>, temp: &OsStr) -> errs::Result<File> {
    let (dir, shown) = (target.folder, target.file.path);
    let mode = target.file.mode;
    let at = folder_of(shown).join(temp);
    let fail = |op, e: Errno| io_at((Op::Write, shown), (op, &at), e.into());
    let flags = OFlags::WRONLY
        | OFlags::CREATE
        | OFlags::EXCL
        | OFlags::NOFOLLOW
        | OFlags::CLOEXEC;
    let open = mode.unwrap_or(NEW_FILE_MODE);
    let file = File::from(
        openat(dir, temp, flags, open).map_err(|e| fail(Op::Open, e))?,
    );
    if let Some(mode) = mode {
        fchmod(&file, mode).map_err(|e| fail(Op::Chmod, e))?;
    }
    Ok(file)
}

/// Removes the temp files of `path` left by a crash, unless the record of
/// a write of `path` that stopped is there, a file of that name: its
/// temps are what finishes it. Tells whether it is. The caller holds the
/// exclusive lock.
pub(crate) fn clean_orphans(path: &Path) -> errs::Result<bool> {
    let dir = folder_of(path);
    let base = base_name(path).as_bytes();
    let open = |e| io_at((Op::Read, dir), (Op::Open, dir), e);
    let next = |e| io_at((Op::Read, dir), (Op::Readdirent, dir), e);
    let mut orphans = Vec::new();
    for entry in fs::read_dir(dir).map_err(open)? {
        let entry = entry.map_err(next)?;
        let kind = entry.file_type().map_err(next)?;
        if kind.is_dir() {
            continue;
        }
        let name = entry.file_name();
        if kind.is_file() && is_record_name(name.as_bytes(), base) {
            return Ok(true);
        }
        if is_orphan_name(name.as_bytes(), base) {
            orphans.push(entry.path());
        }
    }
    for full in orphans {
        fs::remove_file(&full)
            .map_err(|e| io_at((Op::Remove, &full), (Op::Remove, &full), e))?;
    }
    Ok(false)
}

/// Whether `name` is `.<base>.lsty-pending`.
fn is_record_name(name: &[u8], base: &[u8]) -> bool {
    let rest = name.strip_prefix(b".").and_then(|r| r.strip_prefix(base));
    rest == Some(pending::SUFFIX.as_bytes())
}

/// Whether `name` is `.<base>.lsty-<digits>.tmp`.
fn is_orphan_name(name: &[u8], base: &[u8]) -> bool {
    let Some(rest) = name.strip_prefix(b".") else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(base) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(b".lsty-") else {
        return false;
    };
    let Some(digits) = rest.strip_suffix(b".tmp") else {
        return false;
    };
    !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
}

mod pending;
pub(crate) use pending::{Settled, finish_pending};
#[cfg(test)]
mod pending_tests;
#[cfg(test)]
mod write_tests;

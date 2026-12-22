use std::{
    ffi::{OsStr, OsString},
    fmt::Write as _,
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
use super::{
    Hooks, Stamp, base_name, base_name_text, folder_of, read::MAX_LEN,
};
use crate::{
    errs,
    errs::{Clause, Field, Op, Words, io_at, lossy_path},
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

/// A write of [`write_all`] that failed.
#[derive(Debug)]
pub(crate) struct Halted {
    pub(crate) error: errs::Error,
    /// How many of the files, from the first, hold their new bytes, or
    /// will once the next write has finished this one.
    pub(crate) stands: usize,
}

impl Halted {
    /// `error`, which came before the first rename. There is no `From`, so
    /// that a failure after one says what stands.
    const fn unwritten(error: errs::Error) -> Self {
        Self { error, stands: 0 }
    }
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
) -> Result<(), Halted> {
    write_all_within(pending, files, hooks, MAX_LEN)
}

/// `write_all`, refusing data over `max` bytes.
fn write_all_within<'a, H: Hooks + ?Sized>(
    pending: &'a Path,
    files: &[Planned<'a>],
    hooks: &H,
    max: u64,
) -> Result<(), Halted> {
    let mut folders = Folders::default();
    let slots = files
        .iter()
        .map(|f| folders.slot(f.kept.path))
        .collect::<errs::Result<Vec<_>>>()
        .map_err(Halted::unwritten)?;
    if files.len() < 2 {
        for (f, slot) in files.iter().zip(slots) {
            let folder = folders.fd(slot);
            let target = Target {
                folder,
                file: f.kept,
            };
            replace_within(target, f.data, hooks, max)
                .map_err(Halted::unwritten)?;
            settle(folder, f.kept.path, hooks)
                .map_err(|error| Halted { error, stands: 1 })?;
        }
        return Ok(());
    }
    let record = folders.slot(pending).map_err(Halted::unwritten)?;
    Several {
        files,
        folders,
        slots,
        record,
        pending,
        staged: Pending {
            entries: Vec::with_capacity(files.len()),
        },
        recorded: None,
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
    /// The files whose temps are written.
    staged: Pending<'a>,
    /// The record's name, when it is the write's own to remove.
    recorded: Option<OsString>,
    hooks: &'h H,
    max: u64,
}

impl<'a, H: Hooks + ?Sized> Several<'a, '_, H> {
    fn target(&self, i: usize) -> Target<'_> {
        let folder = self.folders.fd(self.slots[i]);
        Target {
            folder,
            file: self.files[i].kept,
        }
    }

    fn run(mut self) -> Result<(), Halted> {
        self.stage()
            .inspect_err(|_| self.discard())
            .map_err(Halted::unwritten)?;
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
        for (i, f) in self.files.iter().enumerate() {
            let (temp, temp_stamp) =
                write_temp(self.target(i), f.data, self.hooks)?;
            self.staged.entries.push(Entry {
                target: f.kept.path,
                temp,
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
        let bytes = self.staged.bytes();
        let name = pending_name(self.pending);
        // Anything but a file at the record's name is not lsty's: the
        // write goes on without a record and leaves it. A file there is
        // gone, for the finish before the write removed it.
        let filled = fill_temp(record, &name, &bytes, self.hooks);
        if filled.is_ok() || !is_other(record.folder, &name) {
            self.recorded = Some(name);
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
    fn rename_all(&self) -> Result<(), Halted> {
        let mut renamed = 0;
        for (i, entry) in self.staged.entries.iter().enumerate() {
            self.rename_one(i, entry, &mut renamed)
                .map_err(|e| self.stopped(renamed, e))?;
        }
        Ok(())
    }

    /// Renames file `i`, `entry`, counting it in `renamed` as soon as it is.
    fn rename_one(
        &self,
        i: usize,
        entry: &Entry<'a>,
        renamed: &mut usize,
    ) -> errs::Result<()> {
        let (dir, shown) = (self.folders.fd(self.slots[i]), entry.target);
        self.hooks.before_rename(shown)?;
        let moved = move_into(dir, shown, &entry.temp);
        if i == 0 && moved.is_err() {
            self.discard();
        }
        moved?;
        *renamed += 1;
        settle(dir, shown, self.hooks)
    }

    /// `e`, which stopped the write after `renamed` of its files: when
    /// that is some and not all, it says which were written and which not,
    /// with the written ones as a field, and the hint when the record of
    /// the rest is on disk, by which every file will stand.
    fn stopped(&self, renamed: usize, error: errs::Error) -> Halted {
        if renamed == 0 || renamed == self.files.len() {
            return Halted {
                error,
                stands: renamed,
            };
        }
        let (written, left) = self.files.split_at(renamed);
        let names = |files: &[Planned<'_>]| {
            files.iter().map(|f| base_name_text(f.kept.path)).collect()
        };
        let paths = written.iter().map(|f| lossy_path(f.kept.path)).collect();
        let error = error
            .led_by(Clause::Stopped(names(written), names(left)))
            .with_field("written", Field::Strs(paths));
        if self.recorded.is_some() {
            Halted {
                error: error.with_hint(Words::NextWrite),
                stands: self.files.len(),
            }
        } else {
            Halted {
                error,
                stands: renamed,
            }
        }
    }

    fn drop_record(&self) {
        if let Some(name) = &self.recorded {
            remove_quietly(self.folders.fd(self.record), name);
        }
    }

    /// Removes every temp written and the record.
    fn discard(&self) {
        for (entry, &slot) in self.staged.entries.iter().zip(&self.slots) {
            remove_quietly(self.folders.fd(slot), &entry.temp);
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
    replace_within(target, data, hooks, max)?;
    settle(target.folder, target.file.path, hooks)
}

/// The steps of a write up to its rename, which is the last.
fn replace_within<H: Hooks + ?Sized>(
    target: Target<'_>,
    data: &[u8],
    hooks: &H,
    max: u64,
) -> errs::Result<()> {
    let (dir, shown) = (target.folder, target.file.path);
    check_len(shown, data, max)?;
    let (temp, _) = write_temp(target, data, hooks)?;
    hooks.before_rename(shown)?;
    move_into(dir, shown, &temp).inspect_err(|_| remove_quietly(dir, &temp))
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
        io_at(
            (Op::Write, shown),
            (Op::Rename, &at),
            rename_cause(e.into()),
        )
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
    // Room for the longest number, so that this is one allocation.
    let mut temp = OsString::with_capacity(name.len() + 21);
    temp.push(".");
    temp.push(name);
    // Writing to a string cannot fail.
    write!(temp, ".lsty-{}.tmp", std::process::id()).unwrap_or_default();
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

/// Writes the temp file of `target`, synced, and returns its name and
/// stamp. A failure removes it.
fn write_temp<H: Hooks + ?Sized>(
    target: Target<'_>,
    data: &[u8],
    hooks: &H,
) -> errs::Result<(OsString, Stamp)> {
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
    let stamp = fill_temp(target, &name, data, hooks)
        .inspect_err(|_| remove_quietly(dir, &name))?;
    Ok((name, stamp))
}

/// Makes the file `name` in the folder of `target`, with `data`, synced.
fn fill_temp<H: Hooks + ?Sized>(
    target: Target<'_>,
    name: &OsStr,
    data: &[u8],
    hooks: &H,
) -> errs::Result<Stamp> {
    let shown = target.file.path;
    let at = |op| {
        move |e| {
            let temp = folder_of(shown).join(name);
            io_at((Op::Write, shown), (op, &temp), e)
        }
    };
    let mut file = create_temp(target, name)?;
    file.write_all(data).map_err(at(Op::Write))?;
    hooks.sync_file(&file).map_err(at(Op::Sync))?;
    let stat = fstat(&file).map_err(|e| at(Op::Lstat)(e.into()))?;
    // The file is closed by dropping it. std cannot report a failed close,
    // and the data is already synced, so nothing is lost by not seeing it.
    Ok(Stamp::of_temp(&stat))
}

fn create_temp(target: Target<'_>, temp: &OsStr) -> errs::Result<File> {
    let (dir, shown) = (target.folder, target.file.path);
    let mode = target.file.mode;
    let fail = |op, e: Errno| {
        let at = folder_of(shown).join(temp);
        io_at((Op::Write, shown), (op, &at), e.into())
    };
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
/// temps are what finishes it. Tells whether it is. A temp that the record
/// of another list in the folder names is what finishes that one, and stays
/// too. The caller holds the exclusive lock.
pub(crate) fn clean_orphans(path: &Path) -> errs::Result<bool> {
    let dir = folder_of(path);
    let base = base_name(path).as_bytes();
    let open = |e| io_at((Op::Read, dir), (Op::Open, dir), e);
    let next = |e| io_at((Op::Read, dir), (Op::Readdirent, dir), e);
    let (mut orphans, mut records) = (Vec::new(), Vec::new());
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
            orphans.push(name);
        } else if kind.is_file()
            && name.as_bytes().ends_with(pending::SUFFIX.as_bytes())
        {
            records.push(name);
        }
    }
    remove_orphans(dir, orphans, &records)?;
    Ok(false)
}

/// Removes the temps `orphans` of the folder `dir` that none of its
/// `records` names.
fn remove_orphans(
    dir: &Path,
    mut orphans: Vec<OsString>,
    records: &[OsString],
) -> errs::Result<()> {
    // The records are read only when there is a temp to remove, which an
    // ordinary write does not find.
    if orphans.is_empty() {
        return Ok(());
    }
    for record in records {
        let kept = pending::named(&dir.join(record))?;
        orphans.retain(|temp| !kept.contains(temp));
    }
    for temp in orphans {
        let full = dir.join(temp);
        fs::remove_file(&full)
            .map_err(|e| io_at((Op::Remove, &full), (Op::Remove, &full), e))?;
    }
    Ok(())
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
pub(crate) use pending::{Settled, finish_pending, known};
#[cfg(test)]
mod pending_tests;
#[cfg(test)]
mod write_tests;

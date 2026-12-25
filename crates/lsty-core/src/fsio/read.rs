use std::{
    fs::File,
    io::{self, Read},
    os::fd::BorrowedFd,
    path::Path,
};

use rustix::fs::{Mode, OFlags, Stat, fstat, openat, stat};

use super::base_name;
use crate::{
    errs,
    errs::{Op, io_at},
};

/// The whole file named `path`, which is opened from `cwd` when it is
/// relative, or `None` when it does not exist. A failure is worded with the
/// path as given, `open x.toml: permission denied`. For files read for
/// settings.
pub(crate) fn read_in(
    cwd: &Path,
    path: &Path,
) -> errs::Result<Option<Vec<u8>>> {
    let mut file = match File::open(cwd.join(path)) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(errs::io(Op::Open, path, e)),
    };
    let mut data = Vec::new();
    file.read_to_end(&mut data)
        .map_err(|e| errs::io(Op::Read, path, e))?;
    Ok(Some(data))
}

/// The largest file [`read`] takes and [`write`](super::write()) writes:
/// parsed lines keep their offsets in 32 bits.
pub(super) const MAX_LEN: u64 = u32::MAX as u64;

/// The whole file and its permission bits as opened, which a write of it
/// keeps; no bytes and no mode when it does not exist. A file over 4 GiB is
/// an error.
pub fn read(path: &Path) -> errs::Result<Fetched> {
    read_within(path, MAX_LEN)
}

/// A file's bytes and the mode it was read with; none when it was absent.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Fetched {
    /// The whole file.
    pub data: Vec<u8>,
    /// The permission bits, none when it was absent.
    pub mode: Option<Mode>,
    /// The stamp of the file as opened, none when it was absent.
    pub stamp: Option<Stamp>,
}

/// What a file is, short of its bytes: the device and inode, the length and
/// a time that a write of the file changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub(super) dev: i64,
    pub(super) ino: u64,
    pub(super) len: i64,
    pub(super) secs: i64,
    pub(super) nanos: i64,
}

/// `n` as the stamp holds it; one that does not fit becomes -1, which no
/// real device or length is. An inode is held whole.
pub(super) fn fit(n: impl TryInto<i64>) -> i64 {
    n.try_into().unwrap_or(-1)
}

impl Stamp {
    /// The stamp of the file `path`, as [`read`] gives it; none when it
    /// cannot be had, which such a read then tells.
    pub(crate) fn at(path: &Path) -> Option<Self> {
        stat(path).ok().as_ref().map(Self::of)
    }

    /// The stamp of a file that stays at its name, with the time of its
    /// last status change, which no program can set back.
    pub(super) fn of(stat: &Stat) -> Self {
        Self {
            secs: fit(stat.st_ctime),
            nanos: fit(stat.st_ctime_nsec),
            ..Self::of_temp(stat)
        }
    }

    /// The stamp of a temp, with the time of its last write: its rename
    /// keeps that one and changes the other.
    pub(super) fn of_temp(stat: &Stat) -> Self {
        Self {
            dev: fit(stat.st_dev),
            ino: stat.st_ino,
            len: fit(stat.st_size),
            secs: fit(stat.st_mtime),
            nanos: fit(stat.st_mtime_nsec),
        }
    }
}

/// `read`, refusing a file over `max` bytes.
pub(super) fn read_within(path: &Path, max: u64) -> errs::Result<Fetched> {
    whole(File::open(path), path, max)
}

/// `read` of the file of `path` in its folder `dir`, held open.
pub(super) fn read_at(
    dir: BorrowedFd<'_>,
    path: &Path,
) -> errs::Result<Fetched> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC;
    let opened = openat(dir, base_name(path), flags, Mode::empty());
    whole(opened.map(File::from).map_err(Into::into), path, MAX_LEN)
}

/// All of `opened`, the file `path`, when it is no more than `max` bytes.
fn whole(
    opened: io::Result<File>,
    path: &Path,
    max: u64,
) -> errs::Result<Fetched> {
    let file = match opened {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Fetched::default());
        }
        Err(e) => return Err(io_at((Op::Read, path), (Op::Open, path), e)),
    };
    let fail = |e| io_at((Op::Read, path), (Op::Read, path), e);
    let too_large = || fail(io::ErrorKind::FileTooLarge.into());
    let stat = fstat(&file).map_err(|e| fail(e.into()))?;
    // The size is a quick refusal; the bound on the bytes read covers a
    // file that grows and one with no size.
    if u64::try_from(stat.st_size).is_ok_and(|len| len > max) {
        return Err(too_large());
    }
    let mut data = Vec::new();
    file.take(max + 1).read_to_end(&mut data).map_err(fail)?;
    if data.len() as u64 > max {
        return Err(too_large());
    }
    Ok(Fetched {
        data,
        mode: Some(Mode::from_bits_truncate(stat.st_mode & 0o777)),
        stamp: Some(Stamp::of(&stat)),
    })
}

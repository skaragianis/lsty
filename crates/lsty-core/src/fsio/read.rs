use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use rustix::fs::{Mode, Stat, fstat};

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
/// the time of its last change. A rename keeps it, a write of the file
/// changes it.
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
    /// The stamp of the file `stat` describes.
    pub(super) fn of(stat: &Stat) -> Self {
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
    let file = match File::open(path) {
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

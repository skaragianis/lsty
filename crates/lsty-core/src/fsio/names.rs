//! Splitting a path into its folder and its file name.

use std::{ffi::OsStr, path::Path};

use crate::errs::{File, Source, lossy_path};

/// The folder of `path`; a bare file name lives in `.`.
pub(crate) fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(dir) if dir.as_os_str().is_empty() => Path::new("."),
        Some(dir) => dir,
        None => path,
    }
}

/// The file of `source` at `path`, named without its folder.
pub(crate) fn file(source: Source, path: &Path) -> File {
    File {
        source,
        name: base_name_text(path),
    }
}

/// The last component of `path`, or the whole path when it has none.
pub(crate) fn base_name(path: &Path) -> &OsStr {
    path.file_name().unwrap_or(path.as_os_str())
}

/// The base name of `path` as a message names it.
pub(crate) fn base_name_text(path: &Path) -> String {
    lossy_path(base_name(path))
}

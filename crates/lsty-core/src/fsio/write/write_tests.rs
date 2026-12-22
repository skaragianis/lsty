use std::{
    cell::{Cell, RefCell},
    fs::{self, File},
    io,
    os::{
        fd::AsFd,
        unix::fs::{OpenOptionsExt, symlink},
    },
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{
    Halted, Kept, Planned, Target, temp_path, write, write_all_within,
    write_within,
};
use crate::{
    errs::{self, Code, Error},
    fsio::{
        Crash, Hooks, OsHooks, clean_orphans, crash, folder_of, is_crash,
        read, resolve,
        test_util::{chmod, dir, mode, put, temps, text},
        write_all, write_in,
    },
};

/// Hooks that record every call and can fail at one point.
#[derive(Default)]
pub(super) struct Spy {
    pub(super) calls: RefCell<Vec<&'static str>>,
    /// The point to stop at, and how many calls of it go through first.
    crash_at: Option<(&'static str, usize)>,
    fail_sync_file: bool,
    seen_temps: RefCell<Vec<PathBuf>>,
}

impl Spy {
    fn at(&self, point: &'static str) -> io::Result<()> {
        self.calls.borrow_mut().push(point);
        let seen = self.calls.borrow().iter().filter(|&&c| c == point).count();
        if self.crash_at == Some((point, seen - 1)) {
            return Err(crash());
        }
        Ok(())
    }
}

impl Hooks for Spy {
    fn before_rename(&self, target: &Path) -> io::Result<()> {
        if let Some(dir) = target.parent() {
            for name in temps(dir) {
                self.seen_temps.borrow_mut().push(dir.join(name));
            }
        }
        self.at("before rename")
    }
    fn after_rename(&self, _: &Path) -> io::Result<()> {
        self.at("after rename")
    }
    fn after_dir_sync(&self, _: &Path) -> io::Result<()> {
        self.at("after folder sync")
    }
    /// Sets the time of the temp's last write apart from its status time,
    /// as a rename does later, so a stamp shows which of them it holds.
    fn sync_file(&self, temp: &File) -> io::Result<()> {
        temp.set_modified(SystemTime::UNIX_EPOCH)?;
        if self.fail_sync_file {
            self.calls.borrow_mut().push("temp sync");
            return Err(io::Error::other("sync failed"));
        }
        self.at("temp sync")
    }
    fn sync_dir(&self, _: &File) -> io::Result<()> {
        self.at("folder sync")
    }
}

/// A file to write with `data`, as read when it was not there.
pub(super) fn planned<'a>(path: &'a Path, data: &'a [u8]) -> Planned<'a> {
    Planned {
        kept: new_file(path),
        read: None,
        data,
    }
}

/// The files `todo.txt`, `done.txt` and `more.txt` of `d`, `count` of them,
/// each holding `old`.
pub(super) fn old_files(d: &Path, count: usize) -> Vec<PathBuf> {
    let paths: Vec<_> = ["todo.txt", "done.txt", "more.txt"]
        .iter()
        .take(count)
        .map(|n| d.join(n))
        .collect();
    for p in &paths {
        put(p, "old", 0o644);
    }
    paths
}

/// Writes `new` over each of `paths`, as read, through `hooks`.
pub(super) fn write_new<H: Hooks>(
    paths: &[PathBuf],
    hooks: &H,
) -> Result<(), Halted> {
    let files: Vec<_> = paths
        .iter()
        .map(|path| Planned {
            kept: Kept {
                path,
                mode: Some(rustix::fs::Mode::from_bits_truncate(0o644)),
            },
            read: read(path).ok().and_then(|f| f.stamp),
            data: b"new",
        })
        .collect();
    write_all(&paths[0], &files, hooks)
}

pub(super) fn texts(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| text(p)).collect()
}

/// A path to write that was not there before.
fn new_file(path: &Path) -> Kept<'_> {
    Kept { path, mode: None }
}

pub(super) fn crash_at(point: &'static str) -> Spy {
    crash_at_nth(point, 0)
}

/// Stops at the call of `point` that `skip` calls of it precede.
pub(super) fn crash_at_nth(point: &'static str, skip: usize) -> Spy {
    Spy {
        crash_at: Some((point, skip)),
        ..Spy::default()
    }
}

/// The mode a new file gets in this process: `0666` less the umask.
fn new_file_mode(d: &Path) -> u32 {
    let probe = d.join("probe");
    drop(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o666)
            .open(&probe)
            .unwrap(),
    );
    let m = mode(&probe);
    fs::remove_file(&probe).unwrap();
    m
}

/// Whether the process ignores folder permissions (root).
fn ignores_permissions(d: &Path) -> bool {
    let probe = d.join("probe");
    let made = File::create(&probe).is_ok();
    drop(fs::remove_file(&probe));
    made
}

#[test]
fn write_then_read() {
    for data in ["a\r\nb\n", "", "\u{feff}no newline"] {
        let (_tmp, d) = dir();
        let path = d.join("todo.txt");
        write(new_file(&path), data.as_bytes(), &OsHooks).unwrap();
        assert_eq!(read(&path).unwrap().data, data.as_bytes());
    }
}

#[test]
fn a_write_over_the_limit_is_refused_and_leaves_nothing() {
    let (_tmp, d) = dir();
    let path = d.join("todo.txt");
    write_within(new_file(&path), b"0123456789", &OsHooks, 10).unwrap();
    assert_eq!(read(&path).unwrap().data, b"0123456789");
    for count in [1, 2, 3] {
        last_over_the_limit(count);
    }
}

/// A write of `count` files whose last is over the limit writes none.
fn last_over_the_limit(count: usize) {
    let (_tmp, d) = dir();
    let paths = old_files(&d, count);
    let big = &paths[count - 1];
    let files: Vec<_> = paths
        .iter()
        .map(|p| planned(p, if p == big { b"0123456789a" } else { b"new" }))
        .collect();
    let halted = write_all_within(&paths[0], &files, &OsHooks, 10);
    let err = halted.unwrap_err().error;
    assert_eq!(err.code(), Code::Io, "{count}");
    let want = format!("write {}: file too large", big.display());
    assert_eq!(err.message(), want, "{count}");
    assert_eq!(texts(&paths), vec!["old"; count]);
    assert_eq!(temps(&d), Vec::<String>::new(), "{count}");
}

#[test]
fn a_new_file_gets_the_default_mode() {
    let (_tmp, d) = dir();
    let want = new_file_mode(&d);
    write(new_file(&d.join("todo.txt")), b"x", &OsHooks).unwrap();
    assert_eq!(mode(&d.join("todo.txt")), want);
}

#[test]
fn an_existing_file_keeps_its_mode() {
    for m in [0o600, 0o640, 0o444, 0o755] {
        let (_tmp, d) = dir();
        let path = d.join("todo.txt");
        put(&path, "old", m);
        let file = Kept {
            path: &path,
            mode: read(&path).unwrap().mode,
        };
        write(file, b"new", &OsHooks).unwrap();
        assert_eq!(mode(&path), m);
        assert_eq!(text(&path), "new");
        // The mode a caller read goes on when the file is gone by the write.
        fs::remove_file(&path).unwrap();
        let folder = File::open(&d).unwrap();
        write_in(
            Target {
                folder: folder.as_fd(),
                file,
            },
            b"again",
            &OsHooks,
        )
        .unwrap();
        assert_eq!(mode(&path), m);
    }
}

#[test]
fn no_temp_file_is_left() {
    let (_tmp, d) = dir();
    write(new_file(&d.join("todo.txt")), b"x", &OsHooks).unwrap();
    assert_eq!(temps(&d), Vec::<String>::new());
}

const RENAME: [&str; 4] = [
    "before rename",
    "after rename",
    "folder sync",
    "after folder sync",
];

/// A name, how many files, whether the second is in another folder, the
/// steps.
type Row = (&'static str, usize, bool, Vec<&'static str>);

#[test]
fn the_order_of_the_steps() {
    // One file writes no record. Two write every temp and the record
    // first, and sync the folder of a later file before the first rename,
    // since that of the first is synced after it.
    let rows: [Row; 3] = [
        ("one file", 1, false, [&["temp sync"][..], &RENAME].concat()),
        (
            "two files in a folder",
            2,
            false,
            [&["temp sync"; 3][..], &RENAME, &RENAME].concat(),
        ),
        (
            "two files in two folders",
            2,
            true,
            [&["temp sync"; 3][..], &["folder sync"], &RENAME, &RENAME]
                .concat(),
        ),
    ];
    for (name, count, apart, want) in rows {
        let (_tmp, d) = dir();
        if apart {
            fs::create_dir(d.join("sub")).unwrap();
        }
        let more = d.join(if apart { "sub/done.txt" } else { "done.txt" });
        let all = [d.join("todo.txt"), more];
        let spy = Spy::default();
        let files: Vec<_> =
            all[..count].iter().map(|p| planned(p, b"x")).collect();
        write_all(&all[0], &files, &spy).unwrap();
        assert_eq!(*spy.calls.borrow(), want, "{name}");
        assert_eq!(temps(&d), Vec::<String>::new(), "{name}");
    }
}

#[test]
fn a_folder_without_write_permission() {
    let (_tmp, d) = dir();
    let path = d.join("todo.txt");
    put(&path, "old", 0o644);
    chmod(&d, 0o500);
    let root = ignores_permissions(&d);
    let result = write(new_file(&path), b"new", &OsHooks);
    chmod(&d, 0o700);
    if root {
        return;
    }
    let err = result.unwrap_err();
    assert_eq!(err.code(), Code::Io);
    let want = format!(
        "write {}: open {}: permission denied",
        path.display(),
        temp_path(&path).display()
    );
    assert_eq!(err.message(), want);
    assert_eq!(text(&path), "old");
}

#[test]
fn a_write_through_a_symlink() {
    let (_tmp, d) = dir();
    fs::create_dir(d.join("real")).unwrap();
    put(&d.join("real/list.txt"), "old", 0o644);
    symlink("real/list.txt", d.join("link")).unwrap();
    let target = resolve(&d.join("link")).unwrap();
    let spy = Spy::default();
    write(new_file(&target), b"new", &spy).unwrap();
    assert!(fs::symlink_metadata(d.join("link")).unwrap().is_symlink());
    assert_eq!(text(&d.join("real/list.txt")), "new");
    let seen = spy.seen_temps.borrow();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].parent(), Some(d.join("real").as_path()));
    // a folder that is a link, as a linked settings folder is
    symlink("real", d.join("conf")).unwrap();
    write(new_file(&d.join("conf/list.txt")), b"again", &OsHooks).unwrap();
    assert_eq!(text(&d.join("real/list.txt")), "again");
}

#[test]
fn a_write_to_a_dangling_link_creates_the_target() {
    let (_tmp, d) = dir();
    symlink("made.txt", d.join("link")).unwrap();
    let target = resolve(&d.join("link")).unwrap();
    write(new_file(&target), b"data", &OsHooks).unwrap();
    assert!(fs::symlink_metadata(d.join("link")).unwrap().is_symlink());
    assert_eq!(text(&d.join("made.txt")), "data");
}

/// Moves the folder of the target away and puts a link to `other` in its
/// place, just before the first rename.
struct Swap(PathBuf, Cell<bool>);

impl Hooks for Swap {
    fn before_rename(&self, target: &Path) -> io::Result<()> {
        if self.1.replace(true) {
            return Ok(());
        }
        let folder = folder_of(target);
        fs::rename(folder, folder.with_extension("real"))?;
        symlink(&self.0, folder)
    }
}

#[test]
fn a_folder_swapped_for_a_link_before_the_rename_is_not_followed() {
    let (_tmp, d) = dir();
    let (sub, other) = (d.join("sub"), d.join("other"));
    fs::create_dir(&sub).unwrap();
    fs::create_dir(&other).unwrap();
    put(&sub.join("todo.txt"), "old", 0o644);
    put(&other.join("todo.txt"), "keep", 0o644);
    put(&other.join("done.txt"), "keep", 0o644);
    let swap = Swap(other.clone(), Cell::new(false));
    // The second file of the folder goes through the folder opened for the
    // first, not through the link now at its path.
    let (todo, done) = (sub.join("todo.txt"), sub.join("done.txt"));
    let files = [planned(&todo, b"new"), planned(&done, b"more")];
    write_all(&todo, &files, &swap).unwrap();
    assert_eq!(text(&other.join("todo.txt")), "keep");
    assert_eq!(text(&other.join("done.txt")), "keep");
    assert_eq!(text(&d.join("sub.real/todo.txt")), "new");
    assert_eq!(text(&d.join("sub.real/done.txt")), "more");
    assert_eq!(temps(&other), Vec::<String>::new());
    assert_eq!(temps(&d.join("sub.real")), Vec::<String>::new());
}

#[test]
fn a_hard_link_keeps_the_old_content() {
    let (_tmp, d) = dir();
    put(&d.join("todo.txt"), "old", 0o644);
    fs::hard_link(d.join("todo.txt"), d.join("other.txt")).unwrap();
    write(new_file(&d.join("todo.txt")), b"new", &OsHooks).unwrap();
    assert_eq!(text(&d.join("other.txt")), "old");
    assert_eq!(text(&d.join("todo.txt")), "new");
}

#[test]
fn hundred_sequential_writes() {
    let (_tmp, d) = dir();
    let path = d.join("todo.txt");
    let mut content = String::new();
    for i in 0..100 {
        content = format!("{content}line {i}\n");
        write(new_file(&path), content.as_bytes(), &OsHooks).unwrap();
        assert_eq!(read(&path).unwrap().data, content.as_bytes(), "{i}");
    }
}

#[test]
fn a_failed_sync_leaves_the_target_unchanged() {
    for count in [1, 2, 3] {
        for old in [Some("old"), None] {
            failed_sync(count, old);
        }
    }
}

/// A write of `count` files, each holding `old` or not there, whose first
/// temp fails to sync.
fn failed_sync(count: usize, old: Option<&str>) {
    let (_tmp, d) = dir();
    let paths = old_files(&d, count);
    for p in paths.iter().filter(|_| old.is_none()) {
        fs::remove_file(p).unwrap();
    }
    let spy = Spy {
        fail_sync_file: true,
        ..Spy::default()
    };
    let err = write_new(&paths, &spy).unwrap_err().error;
    assert_eq!(err.code(), Code::Io);
    let want = format!(
        "write {}: sync {}: sync failed",
        paths[0].display(),
        temp_path(&paths[0]).display()
    );
    assert_eq!(err.message(), want);
    assert_eq!(temps(&d), Vec::<String>::new());
    for p in &paths {
        let got = read(p).unwrap();
        assert_eq!(got.data, old.unwrap_or_default().as_bytes());
        assert_eq!(p.exists(), old.is_some(), "{old:?}");
    }
}

/// A stale temp file is replaced; a folder at the temp's name, which
/// cannot be removed so, fails the write and is left.
#[test]
fn a_stale_temp_file_is_replaced() {
    for folder in [false, true] {
        let (_tmp, d) = dir();
        let path = d.join("todo.txt");
        let temp = temp_path(&path);
        put(&path, "old", 0o644);
        if folder {
            fs::create_dir(&temp).unwrap();
            let err = write(new_file(&path), b"new", &OsHooks).unwrap_err();
            let want = format!(
                "write {}: remove {}: ",
                path.display(),
                temp.display()
            );
            assert!(err.message().starts_with(&want), "{}", err.message());
            assert_eq!(text(&path), "old");
            assert!(temp.is_dir());
            continue;
        }
        put(&temp, "stale", 0o600);
        write(new_file(&path), b"new", &OsHooks).unwrap();
        assert_eq!(text(&path), "new");
        assert_eq!(temps(&d), Vec::<String>::new());
    }
}

#[test]
fn the_temp_file_is_named_for_the_target_and_process() {
    let want = format!(".todo.txt.lsty-{}.tmp", std::process::id());
    let got = temp_path(Path::new("/x/todo.txt"));
    assert_eq!(got, Path::new("/x").join(want));
}

type Names = &'static [&'static str];

const ORPHAN_ROWS: [(Names, Names); 3] = [
    (
        &[".todo.txt.lsty-123.tmp", ".todo.txt.lsty-9.tmp"],
        &[".todo.txt.lsty-123.tmp", ".todo.txt.lsty-9.tmp"],
    ),
    (
        &[
            ".done.txt.lsty-5.tmp",
            ".todo.txt.lsty-x.tmp",
            "todo.txt.bak",
        ],
        &[],
    ),
    (
        &[
            ".todo.txt.lsty-.tmp",
            ".todo.txt.lsty-1.tmp.bak",
            "todo.txt",
        ],
        &[],
    ),
];

#[test]
fn clean_orphans_removes_only_matching_names() {
    for (files, want) in ORPHAN_ROWS {
        let (_tmp, d) = dir();
        for f in files {
            put(&d.join(f), "", 0o644);
        }
        clean_orphans(&d.join("todo.txt")).unwrap();
        for f in files {
            let gone = want.contains(f);
            assert_eq!(d.join(f).exists(), !gone, "{f}");
        }
    }
}

#[test]
fn clean_orphans_leaves_a_folder_alone() {
    let (_tmp, d) = dir();
    fs::create_dir(d.join(".todo.txt.lsty-1.tmp")).unwrap();
    clean_orphans(&d.join("todo.txt")).unwrap();
    assert!(d.join(".todo.txt.lsty-1.tmp").is_dir());
}

#[test]
fn clean_orphans_in_a_missing_folder_is_an_io_error() {
    let (_tmp, d) = dir();
    let err = clean_orphans(&d.join("gone/todo.txt")).unwrap_err();
    assert_eq!(err.code(), Code::Io);
}

#[test]
fn a_write_inside_a_regular_file_names_the_folder_step() {
    let (_tmp, d) = dir();
    put(&d.join("f"), "", 0o644);
    let path = d.join("f/x");
    let err = write(new_file(&path), b"x", &OsHooks).unwrap_err();
    let want = format!(
        "write {}: open {}: not a directory",
        path.display(),
        d.join("f").display()
    );
    assert_eq!(err.message(), want);
}

#[test]
fn a_write_over_a_folder_names_both_paths_of_the_rename() {
    let (_tmp, d) = dir();
    let path = d.join("sub");
    fs::create_dir(&path).unwrap();
    let err = write(new_file(&path), b"x", &OsHooks).unwrap_err();
    let temp = temp_path(&path);
    let want = format!(
        "write {}: rename {}: file exists",
        path.display(),
        temp.display()
    );
    assert_eq!(err.message(), want);
    assert_eq!(temps(&d), Vec::<String>::new());
}

#[test]
fn clean_orphans_in_a_missing_folder_names_it_once() {
    let (_tmp, d) = dir();
    let gone = d.join("gone");
    let err = clean_orphans(&gone.join("todo.txt")).unwrap_err();
    let want = format!("read {}: no such file or directory", gone.display());
    assert_eq!(err.message(), want);
}

#[test]
fn a_bare_file_name_lives_in_the_current_folder() {
    let rows = [
        ("u.txt", "."),
        ("/u.txt", "/"),
        ("/a/u.txt", "/a"),
        ("a/u.txt", "a"),
    ];
    for (path, want) in rows {
        let got = folder_of(Path::new(path));
        assert_eq!(got, Path::new(want), "{path}");
    }
}

#[test]
fn a_crash_is_told_from_other_errors_and_worded() {
    assert_eq!(Crash.to_string(), "fsio: simulated crash");
    let plain =
        errs::io(errs::Op::Write, Path::new("/x"), io::Error::other("no"));
    assert!(!is_crash(&plain));
    assert!(!is_crash(&Error::new(Code::Io, errs::Refusal::NoFreeId)));
}

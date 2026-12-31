use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};

use lsty_core::{discover::Found, errs::Fail};
use notify::{
    Config, Event, RecommendedWatcher, Watcher as _,
    event::{
        AccessKind, CreateKind, EventKind, ModifyKind, RemoveKind, RenameMode,
    },
};

use crate::{
    model::Model,
    test_util::{alone, deps, found_at, start, workdir},
    watch::{
        FolderWatcher, Notice, Sink, Targets, Watcher, forward, reason,
        watch_folders,
    },
};

/// How long the system's watch gets to report something.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long counts as nothing happening.
const QUIET: Duration = Duration::from_millis(300);

fn sink() -> (Sink, Receiver<Notice>) {
    let (tx, rx) = channel();
    (Arc::new(move |notice| drop(tx.send(notice))), rx)
}

fn watch(found: &Found) -> (Box<dyn Watcher>, Receiver<Notice>) {
    let (sink, rx) = sink();
    let watcher = watch_folders(found, sink).unwrap_or_else(|e| panic!("{e}"));
    (watcher, rx)
}

/// A watcher of the folders of `targets`, each recorded as watched or
/// not, that has not watched them yet.
fn folder_watcher(
    targets: Targets,
    watched: bool,
) -> (FolderWatcher, Receiver<Notice>) {
    let dirs = (targets.dirs.iter())
        .map(|d| (d.clone(), watched))
        .collect();
    let (sink, rx) = sink();
    let handler = move |r| forward(&targets, &sink, r);
    let inner = RecommendedWatcher::new(handler, Config::default())
        .unwrap_or_else(|e| panic!("{e}"));
    (FolderWatcher { inner, dirs }, rx)
}

/// Waits up to `wait` for an event and takes every one that is there.
fn event_within(rx: &Receiver<Notice>, wait: Duration) -> bool {
    if rx.recv_timeout(wait).is_err() {
        return false;
    }
    while rx.try_recv().is_ok() {}
    true
}

/// Waits until nothing has come for [`QUIET`].
fn settle(rx: &Receiver<Notice>) {
    while event_within(rx, QUIET) {}
}

/// Replaces `path` as another process would: a temporary file, renamed.
fn write_atomically(path: &Path, text: &str) {
    let mut staged = path.as_os_str().to_owned();
    staged.push(".tmp");
    fs::write(&staged, text).unwrap_or_else(|e| panic!("{e}"));
    fs::rename(&staged, path).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn an_atomic_write_of_the_todo_file_is_an_event_each_time() {
    let dir = workdir("A\n");
    let found = start(dir.path()).found;
    let (_w, rx) = watch(&found);
    for text in ["B\n", "C\n", "D\n"] {
        settle(&rx);
        write_atomically(&found.todo, text);
        assert!(event_within(&rx, PATIENCE), "after writing {text:?}");
    }
}

#[test]
fn a_file_with_another_name_is_no_event() {
    let dir = workdir("A\n");
    // The watch as a launch starts it, before the files are read.
    let mut launch = start(dir.path());
    launch.watch = Some(Box::new(|found: &Found, sink| {
        Ok(watch_folders(found, sink).unwrap_or_else(|e| panic!("{e}")))
    }));
    let found = launch.found.clone();
    let (sink, rx) = sink();
    let _model = Model::with_sink(launch, deps(dir.path(), alone()), sink)
        .unwrap_or_else(|e| panic!("{}", e.message()));
    // FSEvents can tell of the write made just before the watch.
    if cfg!(target_os = "linux") {
        assert!(!event_within(&rx, QUIET), "the launch's own reading");
    } else {
        settle(&rx);
    }
    write_atomically(&found.todo.with_file_name("notes.txt"), "x\n");
    assert!(!event_within(&rx, QUIET));
}

#[test]
fn writing_the_done_file_is_an_event() {
    let dir = workdir("A\n");
    let found = start(dir.path()).found;
    let (_w, rx) = watch(&found);
    settle(&rx);
    write_atomically(&found.done, "x A\n");
    assert!(event_within(&rx, PATIENCE));
}

#[test]
fn a_symlinked_todo_file_is_watched_where_it_really_is() {
    let dir = workdir("");
    let root = fs::canonicalize(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir(root.join("real")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir(root.join("links")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("real/todo.txt"), "A\n")
        .unwrap_or_else(|e| panic!("{e}"));
    symlink(root.join("real/todo.txt"), root.join("links/todo.txt"))
        .unwrap_or_else(|e| panic!("{e}"));
    let found = found_at(&root, &root.join("links/todo.txt"));
    assert_eq!(found.todo, root.join("real/todo.txt"));
    let (_w, rx) = watch(&found);
    settle(&rx);
    write_atomically(&root.join("real/todo.txt"), "B\n");
    assert!(event_within(&rx, PATIENCE));
}

#[test]
fn a_folder_that_is_made_again_is_watched_after_rewatch() {
    let dir = workdir("");
    let root = fs::canonicalize(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap_or_else(|e| panic!("{e}"));
    let found = found_at(&root, &sub.join("todo.txt"));
    let (mut w, rx) = watch(&found);
    fs::remove_dir_all(&sub).unwrap_or_else(|e| panic!("{e}"));
    assert!(event_within(&rx, PATIENCE), "the folder going away");
    fs::create_dir(&sub).unwrap_or_else(|e| panic!("{e}"));
    w.rewatch().unwrap_or_else(|e| panic!("{e}"));
    settle(&rx);
    write_atomically(&found.todo, "A\n");
    assert!(event_within(&rx, PATIENCE));
}

/// A folder on record as watched is added again only on Linux, where the
/// record is not trusted.
#[test]
fn a_folder_on_record_as_watched_is_added_again_only_on_linux() {
    let linux = cfg!(target_os = "linux");
    let dir = workdir("A\n");
    let found = start(dir.path()).found;
    let (mut w, rx) = folder_watcher(Targets::of(&found), true);
    w.rewatch().unwrap_or_else(|e| panic!("{e}"));
    write_atomically(&found.todo, "B\n");
    let wait = if linux { PATIENCE } else { QUIET };
    assert_eq!(event_within(&rx, wait), linux);
}

#[test]
fn a_folder_that_is_missing_is_no_error() {
    let dir = workdir("");
    let root = fs::canonicalize(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let found = found_at(&root, &root.join("absent/todo.txt"));
    let (mut w, _rx) = watch(&found);
    assert_eq!(w.rewatch(), Ok(()));
}

/// A folder that cannot be watched does not stop the next one from being
/// watched.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_that_fails_does_not_skip_the_next() {
    let dir = workdir("");
    let root = fs::canonicalize(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let (shut, open) = (root.join("shut"), root.join("open"));
    fs::create_dir(&shut).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir(&open).unwrap_or_else(|e| panic!("{e}"));
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000))
        .unwrap_or_else(|e| panic!("{e}"));
    // root watches it anyway
    let refused = fs::read_dir(&shut).is_err();
    let todo = open.join("todo.txt");
    let targets = Targets {
        files: vec![todo.clone()],
        dirs: vec![shut.clone(), open],
    };
    let (mut w, rx) = folder_watcher(targets, false);
    let err = w.rewatch();
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o700))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(err.is_err(), refused, "the shut folder is reported");
    write_atomically(&todo, "B\n");
    assert!(event_within(&rx, PATIENCE), "the open folder is watched");
}

fn event(kind: EventKind, path: &Path) -> Event {
    Event::new(kind).add_path(path.to_path_buf())
}

#[test]
fn only_changes_to_the_files_and_the_loss_of_their_folder_pass() {
    let dir = workdir("");
    let found = start(dir.path()).found;
    let targets = Targets::of(&found);
    let folder = targets.dirs[0].clone();
    let other = folder.join("notes.txt");
    let rename = ModifyKind::Name(RenameMode::To);
    let copy = folder.join("todo.sync-conflict-20241231-235959-ABCDEFG.txt");
    let done_copy =
        folder.join("done (conflicted copy 2024-12-31 235959).txt");
    let alike = folder.join("todo-work.txt");
    let rows: [(EventKind, &Path, bool); 15] = [
        (EventKind::Create(CreateKind::File), &copy, true),
        (EventKind::Remove(RemoveKind::File), &copy, true),
        (EventKind::Create(CreateKind::File), &done_copy, true),
        (EventKind::Create(CreateKind::File), &alike, false),
        (EventKind::Create(CreateKind::File), &found.todo, true),
        (EventKind::Modify(ModifyKind::Any), &found.todo, true),
        (EventKind::Modify(rename), &found.todo, true),
        (EventKind::Remove(RemoveKind::File), &found.done, true),
        (EventKind::Modify(ModifyKind::Any), &found.done, true),
        (EventKind::Access(AccessKind::Any), &found.todo, false),
        (EventKind::Create(CreateKind::File), &other, false),
        (EventKind::Remove(RemoveKind::Folder), &folder, true),
        (EventKind::Modify(rename), &folder, true),
        (EventKind::Modify(ModifyKind::Any), &folder, false),
        (EventKind::Create(CreateKind::File), &folder, false),
    ];
    for (kind, path, want) in rows {
        let got = targets.passes(&event(kind, path));
        assert_eq!(got, want, "{kind:?} on {}", path.display());
    }
}

/// The text of a failure of the system's watch, as an I/O error is
/// worded elsewhere.
#[test]
fn failures_of_the_watch_are_worded_like_io_errors() {
    use notify::Error;
    use rustix::io::Errno;
    let os = |e| Error::io(std::io::Error::from(e));
    let rows: [(Error, &str); 7] = [
        (os(Errno::ACCESS), "permission denied"),
        (os(Errno::MFILE), "too many open files"),
        (os(Errno::NOENT), "no such file or directory"),
        (
            Error::new(notify::ErrorKind::MaxFilesWatch),
            "no space left on device",
        ),
        (Error::path_not_found(), "no such file or directory"),
        (Error::generic("a text"), "a text"),
        (Error::watch_not_found(), "watch not found"),
    ];
    for (err, want) in rows {
        assert_eq!(reason(&err).to_string(), want);
    }
}

#[test]
fn an_overflow_of_the_queue_is_a_change_and_an_error_a_failure() {
    let dir = workdir("");
    let found = start(dir.path()).found;
    let targets = Targets::of(&found);
    let (sink, rx) = sink();
    let overflow =
        Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
    forward(&targets, &sink, Ok(overflow));
    assert_eq!(rx.try_recv(), Ok(Notice::Changed));
    forward(&targets, &sink, Err(notify::Error::generic("boom")));
    let boom = Fail::of(&std::io::Error::other("boom"));
    assert_eq!(rx.try_recv(), Ok(Notice::Failed(boom)));
}

#[test]
fn a_folder_that_cannot_be_watched_says_why() {
    let dir = workdir("");
    let root = fs::canonicalize(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap_or_else(|e| panic!("{e}"));
    fs::set_permissions(&sub, fs::Permissions::from_mode(0o311))
        .unwrap_or_else(|e| panic!("{e}"));
    let found = found_at(&root, &sub.join("todo.txt"));
    let sink: Sink = Arc::new(|_| {});
    let made = watch_folders(&found, sink);
    fs::set_permissions(&sub, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| panic!("{e}"));
    // A user who may read the folder anyway has nothing to fail.
    if let Err(why) = made {
        let want = format!("watch {}: permission denied", sub.display());
        assert_eq!(why.to_string(), want);
    }
}

use std::{
    cell::Cell,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    rc::Rc,
    time::Duration,
};

use lsty_core::{
    config::{Config, Hidden, Warning},
    errs::Invalid,
    list::SortField,
    lock::Cancel,
};

use crate::{
    Notice, Watcher,
    live::{self, DEBOUNCE},
    model::Model,
    msg::{Cmd, Msg},
    test_util::{
        alone, cursor_text, deps, held_lock, keys, load_of, press, reload,
        screen, start, started_from, workdir, workdir_model,
    },
};

const LIST: &str = "A +p\nB +p\nC +p\n";
const NEXT: &str = "A +p\nB +p\nC +p\nD +p\n";
/// Written by another program while the watch starts.
const EARLY: &str = "A +p\nB +p\nC +p\nE +p\n";

/// What a test sees of the watcher the model starts.
#[derive(Default)]
struct Feed {
    rewatched: Cell<usize>,
}

struct Scripted(Rc<Feed>);

impl Watcher for Scripted {
    fn rewatch(&mut self) -> Result<(), lsty_core::errs::Fail> {
        self.0.rewatched.set(self.0.rewatched.get() + 1);
        Ok(())
    }
}

fn watched(dir: &std::path::Path, config: Config) -> (Model, Rc<Feed>) {
    let feed = Rc::new(Feed::default());
    let d = deps(dir, config);
    let mut s = start(dir);
    let shared = Rc::clone(&feed);
    s.watch = Some(Box::new(move |_, _| {
        Ok(Box::new(Scripted(Rc::clone(&shared))))
    }));
    (started_from(s, d), feed)
}

/// The change of a file, as the watch tells it.
fn changed(model: &mut Model) -> Vec<Cmd> {
    model.update(Msg::Notice(Notice::Changed))
}

/// The clock reaching a minute, with the reading it asks for done.
fn minute(model: &mut Model) {
    let msg = load_of(model.update(Msg::Minute)).read();
    model.update(msg);
}

fn debounce() -> Vec<Cmd> {
    vec![Cmd::After {
        delay: DEBOUNCE,
        msg: Msg::Reload,
    }]
}

#[test]
fn a_sync_conflict_copy_is_said_while_it_is_there() {
    let dir = workdir(LIST);
    let copy = dir
        .path()
        .join("todo.sync-conflict-20241231-235959-ABCDEFG.txt");
    let done = dir
        .path()
        .join("done (conflicted copy 2024-12-31 235959).txt");
    // the status line at 80 columns, with the room the rest keeps
    let status = |m: &Model| screen(m, 80, 24).pop().unwrap_or_default();
    let (mut model, _) = watched(dir.path(), alone());
    assert!(!status(&model).contains("conflict"), "{}", status(&model));
    // it appears while the list is shown, and stays through the keys
    fs::write(&copy, "(A) elsewhere\n").unwrap_or_else(|e| panic!("{e}"));
    changed(&mut model);
    reload(&mut model);
    press(&mut model, "j");
    let one = status(&model);
    assert!(one.contains(" sync conflict copy  sort(manual)"), "{one}");
    // a second copy appears with a `:` line open
    keys(&mut model, ":");
    fs::write(&done, "").unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    keys(&mut model, "<Esc>");
    let two = status(&model);
    assert!(
        two.contains(" 2 sync conflict copies  sort(manual)"),
        "{two}"
    );
    // an INSERT shows it too
    keys(&mut model, "oa");
    assert!(
        status(&model).contains("2 sync conflict copies"),
        "{}",
        status(&model)
    );
    keys(&mut model, "<Esc>");
    // they go with the files
    fs::remove_file(&copy).unwrap_or_else(|e| panic!("{e}"));
    fs::remove_file(&done).unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    assert!(!status(&model).contains("conflict"), "{}", status(&model));
    // one already there at launch is said at launch
    fs::write(&copy, "").unwrap_or_else(|e| panic!("{e}"));
    let (model, _) = watched(dir.path(), alone());
    assert!(
        status(&model).contains(" sync conflict copy "),
        "{}",
        status(&model)
    );
}

#[test]
fn three_events_within_the_debounce_start_one_reload() {
    let dir = workdir(LIST);
    let (mut model, feed) = watched(dir.path(), alone());
    assert_eq!(changed(&mut model), debounce());
    assert_eq!(changed(&mut model), Vec::new());
    assert_eq!(changed(&mut model), Vec::new());
    assert_eq!(feed.rewatched.get(), 0);
    assert_eq!(reload(&mut model), Vec::new());
    assert_eq!(feed.rewatched.get(), 1, "the folders are added again");
    // The next event starts a new debounce.
    assert_eq!(changed(&mut model), debounce());
}

#[test]
fn an_event_during_a_reload_owes_one_more() {
    let dir = workdir(LIST);
    let (mut model, _) = watched(dir.path(), alone());
    assert_eq!(changed(&mut model), debounce());
    let load = load_of(model.update(Msg::Reload));
    assert_eq!(changed(&mut model), Vec::new(), "the files are being read");
    assert_eq!(model.update(load.read()), debounce());
    assert_eq!(reload(&mut model), Vec::new());
    assert_eq!(changed(&mut model), debounce());
}

#[test]
fn a_reading_that_began_before_a_change_is_dropped_and_owed() {
    let dir = workdir("A\nB\n");
    let (mut model, _) = watched(dir.path(), alone());
    // The files are read, then the model's own write changes what is
    // shown before the reading arrives.
    let stale = load_of(model.update(Msg::Reload)).read();
    press(&mut model, "x");
    let written = model.snap.todo().to_bytes();
    assert_eq!(written, b"x 2026-09-29 A\nB\n");
    assert_eq!(model.update(stale), debounce());
    assert_eq!(model.snap.todo().to_bytes(), written);
}

fn first_task(model: &Model) -> *const lsty_core::list::Task {
    model.snap.tasks().as_ptr()
}

#[test]
fn an_outside_write_within_the_debounce_of_the_models_own_is_shown() {
    let dir = workdir(LIST);
    let (mut model, _) = watched(dir.path(), alone());
    let path = dir.path().join("todo.txt");
    keys(&mut model, "<C-a>");
    changed(&mut model);
    let load = load_of(model.update(Msg::Reload));
    let outside = "A +p\nOUTSIDE +p\n";
    fs::write(&path, outside).unwrap_or_else(|e| panic!("{e}"));
    model.update(load.read());
    assert_eq!(model.snap.todo().to_bytes(), outside.as_bytes());
}

#[test]
fn a_reload_that_finds_the_same_content_changes_nothing() {
    let dir = workdir(LIST);
    let (mut model, _) = watched(dir.path(), alone());
    let before = first_task(&model);
    // Written again with the same bytes, as `touch` or a save would.
    fs::write(dir.path().join("todo.txt"), LIST)
        .unwrap_or_else(|e| panic!("{e}"));
    changed(&mut model);
    reload(&mut model);
    assert!(std::ptr::eq(first_task(&model), before));
}

#[test]
fn an_own_write_read_back_builds_nothing() {
    let dir = workdir(LIST);
    let (mut model, _) = watched(dir.path(), alone());
    keys(&mut model, "<C-a>");
    let wrote = model.snap.todo().to_bytes();
    assert_ne!(wrote, LIST.as_bytes(), "the key wrote");
    let before = first_task(&model);
    changed(&mut model);
    reload(&mut model);
    assert!(
        std::ptr::eq(first_task(&model), before),
        "nothing was built"
    );
    assert_eq!(model.snap.todo().to_bytes(), wrote);
}

#[test]
fn a_change_to_the_done_file_alone_is_shown() {
    let dir = workdir(LIST);
    let done = dir.path().join("done.txt");
    fs::write(&done, "x old\n").unwrap_or_else(|e| panic!("{e}"));
    let (mut model, _) = watched(dir.path(), alone());
    // One byte more in the done file, then a mark at its start, the todo
    // file as it was.
    for text in ["x old\r\n", "\u{feff}x old\r\n"] {
        fs::write(&done, text).unwrap_or_else(|e| panic!("{e}"));
        changed(&mut model);
        reload(&mut model);
        assert_eq!(model.snap.done().to_bytes(), text.as_bytes());
        assert_eq!(model.snap.todo().to_bytes(), LIST.as_bytes());
    }
}

#[test]
fn a_folder_where_the_todo_file_was_is_told() {
    let dir = workdir(LIST);
    // Resolved: on macOS the temporary folder is behind a link.
    let real = fs::canonicalize(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let path = real.join("todo.txt");
    let (mut model, _) = watched(dir.path(), alone());
    fs::remove_file(&path).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir(&path).unwrap_or_else(|e| panic!("{e}"));
    changed(&mut model);
    reload(&mut model);
    assert_eq!(
        model.message.text(),
        Some(format!("{} is a folder", path.display()).as_str())
    );
    assert!(model.file_exists(), "the list shown stays");
}

#[test]
fn an_empty_todo_file_removed_is_told_and_its_return_too() {
    let dir = workdir("");
    let path = dir.path().join("todo.txt");
    fs::write(&path, "").unwrap_or_else(|e| panic!("{e}"));
    let (mut model, _) = watched(dir.path(), alone());
    assert!(model.file_exists());
    // Gone or there, the todo file reads as no bytes.
    fs::remove_file(&path).unwrap_or_else(|e| panic!("{e}"));
    changed(&mut model);
    reload(&mut model);
    assert!(!model.file_exists());
    assert_eq!(model.notices(), ["todo.txt deleted"]);
    fs::write(&path, "").unwrap_or_else(|e| panic!("{e}"));
    changed(&mut model);
    reload(&mut model);
    assert!(model.file_exists());
    assert_eq!(model.notices(), Vec::<String>::new());
}

/// Every minute reads the files, watched or not, since a watch can miss
/// events; a list that has not changed stays as it is. A watch that fails
/// to start says so. The files are read once the watch has started, so
/// that the first list has what was written until then, and its failure is
/// said before the warnings of the launch.
#[test]
fn every_minute_reads_the_files_watched_or_not() {
    let said = "can't watch todo.txt: no inotify; reloading every minute";
    for watch in [false, true] {
        let dir = workdir(LIST);
        let mut s = start(dir.path());
        let feed = Rc::new(Feed::default());
        let renamed = Invalid::Renamed("wrap".into(), "list_lines");
        s.warnings = vec![Warning::config(renamed)];
        let path = dir.path().join("todo.txt");
        s.watch = Some(Box::new(move |_, _| {
            fs::write(&path, EARLY).unwrap_or_else(|e| panic!("{e}"));
            if watch {
                Ok(Box::new(Scripted(Rc::clone(&feed))))
            } else {
                let why = std::io::Error::other("no inotify");
                Err(lsty_core::errs::Fail::of(&why))
            }
        }));
        let mut model = started_from(s, deps(dir.path(), alone()));
        assert_eq!(model.snap.todo().to_bytes(), EARLY.as_bytes(), "{watch}");
        let launch = "config.toml: wrap is now list_lines";
        let first = if watch { launch } else { said };
        assert_eq!(model.message.text(), Some(first), "{watch}");
        press(&mut model, "j");
        let next = (!watch).then_some(launch);
        assert_eq!(model.message.text(), next, "{watch}");
        let shown = screen(&model, 80, 24);
        minute(&mut model);
        assert_eq!(screen(&model, 80, 24), shown, "{watch}");
        fs::write(dir.path().join("todo.txt"), NEXT)
            .unwrap_or_else(|e| panic!("{e}"));
        minute(&mut model);
        assert_eq!(model.snap.todo().to_bytes(), NEXT.as_bytes(), "{watch}");
    }
}

// A key that reads the files under the lock shows them too, though it
// changes nothing.
#[test]
fn a_busy_lock_is_tried_again_at_the_next_minute_or_key() {
    for by_key in [false, true] {
        let dir = workdir(LIST);
        let config = Config {
            lock_timeout: Duration::from_millis(1),
            ..alone()
        };
        let (mut model, _feed) = watched(dir.path(), config);
        let path = dir.path().join("todo.txt");
        let mut held = held_lock(dir.path());
        fs::write(&path, NEXT).unwrap_or_else(|e| panic!("{e}"));
        changed(&mut model);
        reload(&mut model);
        assert_eq!(
            model.notices(),
            ["todo.txt is busy; showing the last state read"]
        );
        assert_eq!(model.snap.todo().to_bytes(), LIST.as_bytes());
        held.release().unwrap_or_else(|e| panic!("{}", e.message()));
        if by_key {
            keys(&mut model, ":archive<CR>");
        } else {
            minute(&mut model);
        }
        assert_eq!(model.notices(), Vec::<String>::new(), "{by_key}");
        assert_eq!(model.snap.todo().to_bytes(), NEXT.as_bytes(), "{by_key}");
    }
}

/// (keys, edits, task under the cursor, rows the end of the list moves the
/// cursor on the screen)
type Outside = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
    isize,
);

const OUTSIDE_EDITS: [Outside; 19] = [
    ("20j", &[("T02", "T02\nNew")], "T21 dep:b", 0),
    ("20j", &[("T02\n", "")], "T21 dep:b", 0),
    ("20j", &[("T21", "T21 +agent")], "T21 +agent dep:b", 0),
    ("20j", &[("T21 dep:b\n", "")], "T22", 0),
    ("Gk", &[("T29\n", "")], "T30", 1),
    ("G", &[("T30\n", "")], "T29", 0),
    // It is done, and so hidden, at the end of the list.
    ("G", &[("T30", "x 2026-12-03 T30")], "T29", 0),
    // Changed, with a line added after it: the end of the list moves up a row.
    ("G", &[("T30", "T30 b\nN1")], "T30 b", -1),
    // It is unchanged and hidden now, as the new task blocks it.
    ("20j", &[("T01", "New id:b\nT01")], "T22", 0),
    // It is done, and so hidden.
    (
        "20j",
        &[("T21", "T21 +a"), ("T21 +a dep:b", "x 2026-12-03 T21")],
        "T22",
        0,
    ),
    // It changed, above and below it too, and it did not move.
    (
        "20j",
        &[("T20", "T20 a"), ("T21", "T21 b"), ("T22", "T22 c")],
        "T21 b dep:b",
        0,
    ),
    // One above is done, and hidden, and it changed.
    (
        "20j",
        &[("T20", "x 2026-12-03 T20"), ("T21", "T21 b")],
        "T21 b dep:b",
        0,
    ),
    // Two are swapped: no line is the same, and one below has an id.
    ("20j", &[("T21 dep:b\nT22", "T22\nT21 dep:b")], "T22", 0),
    // Replaced one for one, with a line added and one taken out.
    (
        "20j",
        &[("T21", "T21 b"), ("T01\n", ""), ("T30", "T30\nT31")],
        "T21 b dep:b",
        0,
    ),
    // Two changed and one taken out in a run: none is paired, and the row
    // stays, as the run still holds tasks.
    (
        "20j",
        &[("T21 dep:b\nT22\nT23", "T21 b\nT23 c")],
        "T21 b",
        0,
    ),
    // Gone from the file, and a line added where it stood.
    ("20j", &[("T21 dep:b", "New")], "New", 0),
    // One above is done and hidden, it changed, and a line was added after.
    (
        "20j",
        &[("T20\nT21 dep:b", "x 2026-12-03 T20\nT21 b dep:b\nNew")],
        "T21 b dep:b",
        0,
    ),
    // It is taken out, and the line below it changed, with one added.
    (
        "20j",
        &[("T21 dep:b\nT22", "\nT22 more\nNew")],
        "T22 more",
        0,
    ),
    // A line before it was taken out, it changed, and a line was added.
    ("22j", &[("T22\nT23", "\nT23 more\nNew")], "T23 more", 0),
];

/// After an outside edit the cursor stays on its task: the line unchanged,
/// or replaced in place. A task gone or no longer shown sends it to the
/// nearest row still shown, the one below, else the one above.
#[test]
fn an_outside_edit_keeps_the_cursor_on_its_task_or_its_row() {
    let list: Vec<String> = (1..=30).map(|n| format!("T{n:02}\n")).collect();
    let list = list
        .concat()
        .replace("T21", "T21 dep:b")
        .replace("T25", "T25 id:x");
    for (typed, edits, under, shift) in OUTSIDE_EDITS {
        let dir = workdir(&list);
        let config = Config {
            hidden_tasks: vec![Hidden::Blocked, Hidden::Done],
            ..alone()
        };
        let (mut model, _) = watched(dir.path(), config);
        model.update(Msg::Resize(80, 12));
        keys(&mut model, typed);
        let row = model.cursor - model.top;
        let text = edits
            .iter()
            .fold(list.clone(), |t, (from, to)| t.replacen(from, to, 1));
        fs::write(dir.path().join("todo.txt"), text)
            .unwrap_or_else(|e| panic!("{e}"));
        changed(&mut model);
        reload(&mut model);
        let name = format!("{typed} {edits:?}");
        assert_eq!(cursor_text(&model), under, "{name}");
        assert_eq!(
            (model.cursor - model.top).checked_add_signed(-shift),
            Some(row),
            "{name}"
        );
    }
}

/// The cursor follows its task through a sorted list, whichever row the
/// task changed to, and goes to the row below it in the sorted order when
/// the task is gone or hidden.
#[test]
fn an_outside_edit_follows_the_task_through_a_sorted_list() {
    let list = "(C) c\n(A) a\n(B) b\nz\n";
    let rows = [
        ("(B) b", "(B) b +k", "(B) b +k"),
        ("(B) b", "(A) b", "(A) b"),
        ("(A) a\n", "", "(B) b"),
        ("(B) b\n", "", "(C) c"),
        ("(B) b", "x 2026-12-03 b", "(C) c"),
        // The line below the gone one is hidden now: the next shown is z.
        ("(C) c\n(A) a\n(B) b\n", "x 2026-12-03 c\n(A) a\n", "z"),
    ];
    for (from, to, under) in rows {
        let dir = workdir(list);
        let config = Config {
            sort: SortField::Priority,
            hidden_tasks: vec![Hidden::Done],
            ..alone()
        };
        let (mut model, _) = watched(dir.path(), config);
        keys(&mut model, "j");
        assert_eq!(cursor_text(&model), "(B) b");
        fs::write(dir.path().join("todo.txt"), list.replacen(from, to, 1))
            .unwrap_or_else(|e| panic!("{e}"));
        changed(&mut model);
        reload(&mut model);
        assert_eq!(cursor_text(&model), under, "{from:?} to {to:?}");
    }
}

// An undo after another writer changed the file, with no reload between,
// lands on the row below the task it removed, wherever the other writer
// moved that task.
#[test]
fn an_undo_after_an_outside_change_lands_below_the_removed_task() {
    for (list, keys_before, above, drop, want) in [
        (LIST, "oN<CR>", "Z +p\n", 0, "B +p"),
        (NEXT, "oN<CR>", "Z +p\nY +p\n", 0, "B +p"),
        (NEXT, "jjoN<CR>", "", 2, "D +p"),
    ] {
        let (dir, mut model) = workdir_model(list, alone());
        keys(&mut model, keys_before);
        let path = dir.path().join("todo.txt");
        let written = fs::read_to_string(&path).unwrap_or_default();
        let kept =
            written.split_inclusive('\n').skip(drop).collect::<String>();
        fs::write(&path, format!("{above}{kept}"))
            .unwrap_or_else(|e| panic!("{e}"));
        keys(&mut model, "u");
        assert_eq!(cursor_text(&model), want, "{keys_before} {above:?}");
    }
}

/// Gives a folder its mode back when dropped, so it can be deleted.
struct Unlocked<'a>(&'a std::path::Path);

impl Drop for Unlocked<'_> {
    fn drop(&mut self) {
        drop(fs::set_permissions(
            self.0,
            fs::Permissions::from_mode(0o755),
        ));
    }
}

// A reading of an open list and `find` classify the todo file alike: the
// same state, or the same error text, for paths that are awkward to examine.
#[test]
fn a_reading_and_find_agree_on_awkward_paths() {
    use lsty_core::discover::{self, FoundBy, Input};

    let (dir, model) = workdir_model("", alone());
    let root = fs::canonicalize(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let make = |p: &str| fs::create_dir_all(root.join(p));
    make("dir/inner").unwrap_or_else(|e| panic!("{e}"));
    make("locked/sub").unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("file"), "").unwrap_or_else(|e| panic!("{e}"));
    symlink(root.join("nodir/todo.txt"), root.join("dangling"))
        .unwrap_or_else(|e| panic!("{e}"));
    symlink(root.join("dir"), root.join("tofolder"))
        .unwrap_or_else(|e| panic!("{e}"));
    symlink(root.join("loop"), root.join("loop"))
        .unwrap_or_else(|e| panic!("{e}"));
    fs::set_permissions(
        root.join("locked"),
        fs::Permissions::from_mode(0o000),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let _restore = Unlocked(&root.join("locked"));
    let searchable = fs::read_dir(root.join("locked")).is_ok();
    let mut paths =
        vec!["dangling", "tofolder", "loop", "file/x", "gone/todo.txt"];
    if !searchable {
        paths.extend(["locked/todo.txt", "locked/sub/todo.txt"]);
    }
    let clock = model.clock_now().unwrap_or_else(|e| panic!("{e}"));
    for name in paths {
        let path = root.join(name);
        let input = Input {
            explicit: Some(&path),
            vars: &|_| None,
            cwd: &root,
            home: None,
            default_file: None,
            todosh: None,
        };
        let found = discover::find(&input);
        let mut shown = discover::Found {
            todo: path.clone(),
            done: root.join("done.txt"),
            report_file: None,
            found_by: FoundBy::File,
            state: discover::FileState::Exists,
        };
        if let Ok(f) = &found {
            shown.todo.clone_from(&f.todo);
        }
        let read =
            live::fetch(&shown, &model.deps.config, &clock, &Cancel::new());
        match (found, read) {
            (Ok(f), Ok(s)) => assert_eq!(f.state, s.found().state, "{name}"),
            (Err(f), Err(r)) => assert_eq!(f.message(), r.message(), "{name}"),
            (f, r) => panic!("{name}: {:?} / {:?}", f.is_ok(), r.is_ok()),
        }
    }
}

/// A model on 40 tasks with the new-task field open on the last page, its
/// folder, and the view.
fn field_at_the_end() -> (tempfile::TempDir, Model, String, usize) {
    let lines: Vec<String> =
        (1..=40).map(|i| format!("Task{i:02} +p\n")).collect();
    let todo = lines.concat();
    let (dir, mut model) = workdir_model(&todo, alone());
    keys(&mut model, "G4ko");
    assert!(model.edit.is_some());
    let top = model.top;
    (dir, model, todo, top)
}

#[test]
fn a_minute_tick_leaves_the_view_alone_with_a_field_open() {
    let (_dir, mut model, _, top) = field_at_the_end();
    model.update(Msg::Minute);
    assert_eq!(model.top, top);
}

#[test]
fn an_outside_append_leaves_the_view_alone_with_a_field_open() {
    let (dir, mut model, todo, top) = field_at_the_end();
    fs::write(dir.path().join("todo.txt"), format!("{todo}New01 +p\n"))
        .unwrap_or_else(|e| panic!("{e}"));
    changed(&mut model);
    reload(&mut model);
    assert!(model.edit.is_some());
    assert_eq!(model.top, top);
}

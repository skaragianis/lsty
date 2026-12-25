//! A command that saw a write that stopped, and another that settled it
//! before the first had its locks again.
//! The queue of a lock can be read on Linux only.

#![cfg(target_os = "linux")]

use std::{
    fs,
    path::PathBuf,
    result::Result as StdResult,
    thread,
    time::{Duration, Instant},
};

use super::{
    CRASH_BASE, Crash, CrashRow, Crashing, Op, crash_dir, expect_files,
    stopped_in,
};
use crate::{
    discover::{Found, report_file},
    errs::{Msg, Result},
    fsio,
    lock::{
        Mode,
        tests::{LOADED, held_lock, queued},
    },
    ops::{
        Env, LIST_CHANGED, Outcome, append, parse_refs, run,
        test_util::{Dir, said},
    },
};

/// What the other command does in
/// [`a_number_after_a_stopped_write_another_command_settled`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Other {
    /// Finishes the write that stopped.
    Finishes,
    /// Gives it up, the todo file having changed.
    GivesUp,
    /// Finishes it, and a write of its own then stops.
    StopsToo,
    /// Finishes it, and stops before it removes the record.
    Breaks,
    /// Nothing: the record is still there.
    Waits,
}

/// Between the files, the todo file still to rename.
const FIRST: CrashRow = CrashRow {
    todo: "x 2026-09-28 B\nC\nD id:d\n",
    after: ("C\nD id:d\n", Some("x 2026-09-28 B\n")),
    ..CRASH_BASE
};

/// Both files are renamed: nothing is left to do.
const SECOND: CrashRow = CrashRow {
    at: Crash::AfterSecond,
    ..FIRST
};

/// Between the files, the done file still to rename.
const BACK: CrashRow = CrashRow {
    todo: "C\n",
    done: Some("x 2026-09-28 B\nx 2026-09-28 E\n"),
    op: Op::Reopen,
    refs: "done:1",
    after: ("C\nB\n", Some("\nx 2026-09-28 E\n")),
    ..CRASH_BASE
};

/// Stops a write that moves the done task back, as line 1, after its first
/// rename. It takes no lock: the append that waits holds the todo file's.
fn stop_a_restore(found: &Found) {
    let files = [(&found.todo, "B\nC\nD id:d\n"), (&found.done, "")];
    let files = files.map(|(path, text)| fsio::Planned {
        kept: fsio::Kept { path, mode: None },
        read: fsio::read(path).unwrap().stamp,
        data: text.as_bytes(),
    });
    let hooks = Crashing::new(Crash::AfterFirst);
    fsio::write_all(&found.todo, &files, &hooks).unwrap_err();
}

/// The list of `stop`, its done file in a folder of its own, once it
/// stopped.
fn stopped_apart(stop: &CrashRow, edit: Option<&str>) -> Dir {
    let mut dir = crash_dir(stop);
    dir.found.done = dir.dir().join("sub/done.txt");
    fs::create_dir(dir.dir().join("sub")).unwrap();
    if let Some(done) = stop.done {
        fs::write(&dir.found.done, done).unwrap();
    }
    stopped_in(dir, stop, edit)
}

fn record_path(found: &Found) -> PathBuf {
    found.todo.with_file_name(".todo.txt.lsty-pending")
}

/// Appends to `target`, aimed from a reading of the list or not, with the
/// done folder held for reading: the append sees the record of the write
/// that stopped, lets go of its locks to take both files for writing, and
/// waits there until `other` has run.
fn append_around(
    dir: &Dir,
    other: Other,
    aimed: bool,
    target: &str,
) -> Result<Outcome> {
    let read = aimed.then(|| dir.env().load().unwrap());
    let held = held_lock(&dir.found.done, Mode::Shared);
    let (found, config, clock) = (&dir.found, &dir.config, &dir.clock);
    let settle = move || {
        let _held = held;
        let start = Instant::now();
        while queued(found.done.parent().unwrap()) == 0 {
            assert!(start.elapsed() < LOADED, "no second pass");
            thread::sleep(Duration::from_millis(1));
        }
        if other != Other::Waits {
            let hooks = Crashing::new(Crash::AfterFirst);
            let mut env = Env::new(found, config, clock);
            if other == Other::Breaks {
                env.hooks = &hooks;
            }
            let done = run::finish(&env, report_file(found));
            assert_eq!(done.is_err(), other == Other::Breaks);
        }
        if other == Other::StopsToo {
            stop_a_restore(found);
        }
    };
    thread::scope(|s| {
        s.spawn(settle);
        let mut env = dir.env();
        env.aim = read.as_ref();
        append(&env, &parse_refs(target).unwrap(), "z")
    })
}

/// When another command wrote a file since an append saw a stopped write, a
/// number of either file names no line, unless the append is aimed from a
/// reading, and an id does.
#[test]
fn a_number_after_a_stopped_write_another_command_settled() {
    use Other::{Breaks, Finishes, GivesUp, StopsToo, Waits};
    /// The stop, the other command, whether the append is aimed, its
    /// target, and what it says or refuses.
    type Row = (CrashRow, Other, bool, &'static str, Want);
    type Want = StdResult<&'static [&'static str], &'static str>;
    const LOOK: Want = Err(LIST_CHANGED);
    const NOTE: &str = "finished the write that stopped: todo.txt";
    const DONE: &str = "finished the write that stopped: done.txt";
    let rows: [Row; 17] = [
        (FIRST, Finishes, false, "1", LOOK),
        (FIRST, Finishes, false, "done:1", LOOK),
        (FIRST, Finishes, false, "id:d", Ok(&["d D z id:d"])),
        (FIRST, Finishes, true, "2", Ok(&["1 C z"])),
        // Given up, no file was renamed: a number still names its line.
        (FIRST, GivesUp, false, "2", Ok(&["2 D z id:d"])),
        (FIRST, GivesUp, false, "done:1", Err("done:1 is archived")),
        (FIRST, GivesUp, false, "id:d", Ok(&["d D z id:d"])),
        (FIRST, StopsToo, false, "1", LOOK),
        (FIRST, StopsToo, false, "done:1", LOOK),
        (FIRST, StopsToo, false, "id:d", Ok(&[DONE, "d D z id:d"])),
        (FIRST, Breaks, false, "1", LOOK),
        (FIRST, Breaks, false, "id:d", Ok(&["d D z id:d"])),
        (BACK, Breaks, false, "done:1", LOOK),
        (FIRST, Waits, false, "1", LOOK),
        (FIRST, Waits, false, "done:1", Err("done:1 is archived")),
        (FIRST, Waits, false, "id:d", Ok(&[NOTE, "d D z id:d"])),
        (SECOND, Waits, false, "1", Ok(&["1 C z"])),
    ];
    for (stop, other, aimed, target, want) in rows {
        let name = format!("{other:?}, {target}, {want:?}");
        let edit = (other == GivesUp).then_some("C\nD id:d\nE\n");
        let dir = stopped_apart(&stop, edit);
        let got = append_around(&dir, other, aimed, target);
        if let Err(err) = &got {
            let note = err.note().map(Msg::text);
            let settled = (edit.unwrap_or(stop.after.0), stop.after.1);
            let (told, files) = match other {
                StopsToo => (Some(DONE), ("B\nC\nD id:d\n", Some(""))),
                Waits if want == LOOK => (Some(NOTE), settled),
                Finishes | GivesUp | Breaks | Waits => (None, settled),
            };
            assert_eq!(note.as_deref(), told, "{name}");
            expect_files(&dir, files, &name);
            // So the next command is not refused.
            assert!(!record_path(&dir.found).exists(), "{name}");
        }
        let got = got.map(|out| out.messages());
        let got = got.map_err(|err| err.message().to_owned());
        assert_eq!(got, want.map(said).map_err(str::to_owned), "{name}");
    }
}

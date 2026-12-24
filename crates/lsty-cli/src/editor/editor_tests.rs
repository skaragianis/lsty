//! `edit` through the whole command line, with a fake editor.

use std::{
    cell::Cell,
    fs, io,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use lsty_core::{
    errs::{self, Code, Error, Lsty, Result},
    lock::{Cancel, Mode, Want, acquire},
    ops::IdSource,
};

use super::{NAME_TRIES, create_unique, keep_text};
use crate::run_tests::{Fake, Ran, stop};

const FIXTURE: &str = "Call client +work\nBuy milk\n";

fn fake(todo: impl AsRef<[u8]>) -> Fake {
    let fake = Fake::new();
    let tmp = fake.path().join("tmp");
    fake.tty()
        .file("todo.txt", todo)
        .file("tmp/.keep", "")
        .var("TODO_FILE", "todo.txt")
        .var("TMPDIR", tmp)
}

fn typing(fake: Fake, text: &'static str) -> Fake {
    fake.editing(move |path| fs::write(path, text))
}

fn temp_files(fake: &Fake) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(fake.path().join("tmp"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.starts_with("lsty-edit-") && name.ends_with(".txt")
        })
        .collect();
    found.sort();
    found
}

fn edit(fake: &Fake, args: &[&str]) -> Ran {
    let mut line = vec!["edit"];
    line.extend(args);
    line.push("--no-config");
    fake.run(&line)
}

/// The file at the start, the file after, the message.
type Change = (&'static str, &'static str, &'static str);

/// Name, what the editor writes, and the change.
const CHANGES: [(&str, &str, Change); 24] = [
    (
        "changed",
        "Ring client +work\n",
        (
            "Call client +work\nBuy milk\n",
            "Ring client +work\nBuy milk\n",
            "1 Ring client +work\n",
        ),
    ),
    (
        "nothing changed",
        "Call client +work\n",
        (FIXTURE, FIXTURE, "1 unchanged\n"),
    ),
    (
        "nothing changed on a line with a break",
        "A x\u{2028}y \n",
        ("A x\u{2028}y \n", "A x\u{2028}y \n", "1 unchanged\n"),
    ),
    (
        "only the line ends and the white space at the ends differ",
        " A\r\nx\u{2028}y\t\r\n\r\n",
        ("A x\u{2028}y \n", "A x\u{2028}y \n", "1 unchanged\n"),
    ),
    (
        "a break made a space",
        "A x y\n",
        ("A x\u{2028}y\n", "A x y\n", "1 A x y\n"),
    ),
    (
        "a break taken out",
        "A xy\n",
        ("A x\u{85}y\n", "A xy\n", "1 A xy\n"),
    ),
    (
        "a break made a line end",
        "A x\ny\n",
        ("A x\u{2029}y\n", "A x y\n", "1 A x y\n"),
    ),
    (
        "a break in an id",
        "Phone id:ab\u{2028}cd\n",
        (
            "Call id:ab\u{2028}cd\n",
            "Phone id:ab\u{2028}cd\n",
            "1 Phone id:ab\u{fffd}cd\n",
        ),
    ),
    (
        "a break before an id",
        "Phone me\u{2028}id:abcd\n",
        (
            "Call me\u{2028}id:abcd\n",
            "Phone me\u{2028}id:abcd\n",
            "1 Phone me\u{fffd}id:abcd\n",
        ),
    ),
    (
        "a break before a dep",
        "Phone me\u{85}dep:k1\n",
        (
            "Call me\u{85}dep:k1\n",
            "Phone me\u{85}dep:k1\n",
            "1 Phone me\u{fffd}dep:k1\n",
        ),
    ),
    (
        "a break in a project",
        "Phone +pr\u{b}oj\n",
        (
            "Call +pr\u{b}oj\n",
            "Phone +pr\u{b}oj\n",
            "1 Phone +pr\u{240b}oj\n",
        ),
    ),
    (
        "a break after a priority",
        "(A)\rPhone\n",
        ("(A)\rCall\n", "(A)\rPhone\n", "1 (A)\u{240d}Phone\n"),
    ),
    (
        "a break at the end",
        "Phone x\u{2029}\n",
        (
            "Call x\u{2029}\n",
            "Phone x\u{2029}\n",
            "1 Phone x\u{fffd}\n",
        ),
    ),
    (
        "a no-break space at the end",
        "Phone x\u{a0}\n",
        ("Call x\u{a0}\n", "Phone x\u{a0}\n", "1 Phone x\u{a0}\n"),
    ),
    ("emptied", "", (FIXTURE, FIXTURE, "1 unchanged\n")),
    (
        "only white space of any kind left",
        "\u{a0}\u{3000}\u{2028}\n",
        (FIXTURE, FIXTURE, "1 unchanged\n"),
    ),
    (
        "only breaks left on a line with one",
        "\u{2028}\u{b}\u{c}\u{85}\u{3000}\n",
        ("A x\u{2028}y\n", "A x\u{2028}y\n", "1 unchanged\n"),
    ),
    (
        "two lines are joined",
        "Ring\nclient\n",
        (FIXTURE, "Ring client\nBuy milk\n", "1 Ring client\n"),
    ),
    (
        "relative date",
        "Call client due:fri\n",
        (
            FIXTURE,
            "Call client due:2026-10-02\nBuy milk\n",
            "1 Call client due:2026-10-02\n",
        ),
    ),
    (
        "an id on two lines",
        "Ring client id:k\n",
        (
            "Call client id:k\nBuy milk id:k\n",
            "Ring client id:k\nBuy milk id:k\n",
            "1 Ring client id:k\nid:k is on 2 lines of todo.txt\n",
        ),
    ),
    (
        "a twin takes a new id",
        "Ring client id:m\n",
        (
            "Call client id:k\nBuy milk id:k\n",
            "Ring client id:m\nBuy milk id:k\n",
            "1 Ring client id:m\n",
        ),
    ),
    (
        "a date changed",
        "(A) 2026-09-25 Call client +work\n",
        (
            DATED,
            "(A) 2026-09-25 Call client +work\nBuy milk\n",
            "1 (A) 2026-09-25 Call client +work\n",
        ),
    ),
    (
        "a date deleted",
        "(A) Call client +work\n",
        (
            DATED,
            "(A) Call client +work\nBuy milk\n",
            "1 (A) Call client +work\n",
        ),
    ),
    (
        "a date made into text",
        "(A) 2026-09-2x Call client +work\n",
        (
            DATED,
            "(A) 2026-09-2x Call client +work\nBuy milk\n",
            "1 (A) 2026-09-2x Call client +work\n",
        ),
    ),
];

const DATED: &str = "(A) 2026-09-20 Call client +work\nBuy milk\n";

#[test]
fn the_task_takes_what_the_editor_leaves() {
    for (name, typed, (start, want, message)) in CHANGES {
        let loud = typing(fake(start), typed);
        let ran = edit(&loud, &["1"]);
        assert_eq!(ran.code, 0, "{name}: {}", ran.err);
        assert_eq!(loud.todo(), want, "{name}");
        assert_eq!(ran.out, message, "{name}");
        assert_eq!(temp_files(&loud), Vec::<PathBuf>::new(), "{name}");
        // With `TODOTXT_VERBOSE=0` the first line, which reports the change,
        // goes; the note that nothing changed and the warnings stay.
        let fake = typing(fake(start).var("TODOTXT_VERBOSE", "0"), typed);
        let skip = usize::from(!message.ends_with(" unchanged\n"));
        let quiet: String = message.split_inclusive('\n').skip(skip).collect();
        assert_eq!(edit(&fake, &["1"]).out, quiet, "{name}");
    }
}

#[test]
fn a_dumb_terminal_still_edits() {
    let fake = typing(fake(FIXTURE).var("TERM", "dumb"), "Ring client\n");
    let ran = edit(&fake, &["1"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(fake.todo(), "Ring client\nBuy milk\n");
}

#[test]
fn the_editor_sees_the_raw_line_in_a_private_file() {
    let seen = Rc::new(std::cell::RefCell::new(None));
    let spy = Rc::clone(&seen);
    let fake = fake(FIXTURE).editing(move |path| {
        let mode = fs::metadata(path)?.permissions().mode() & 0o777;
        *spy.borrow_mut() = Some((fs::read_to_string(path)?, mode));
        Ok(())
    });
    let ran = edit(&fake, &["1"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        *seen.borrow(),
        Some(("Call client +work\n".to_owned(), 0o600))
    );
    let edited = ran.edited();
    let [path] = edited.as_slice() else {
        panic!("{edited:?}");
    };
    assert_eq!(path.parent().unwrap(), fake.path().join("tmp"));
    let name = path.file_name().unwrap().to_string_lossy();
    assert!(
        name.starts_with("lsty-edit-") && name.ends_with(".txt"),
        "{name}"
    );
}

#[test]
fn the_editor_is_read_from_the_variables_and_split_into_words() {
    let with = |setting: Option<&str>| {
        let mut fake = Fake::new()
            .tty()
            .file("todo.txt", FIXTURE)
            .var("TODO_FILE", "todo.txt");
        if let Some(setting) = setting {
            fake = fake.var("EDITOR", setting);
        }
        let ran = edit(&fake, &["1"]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        let words = ran.editor_words.into_iter().next().unwrap();
        let (_file, rest) = words.split_last().unwrap();
        rest.iter()
            .map(|w| w.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(with(Some("code --wait")), ["code", "--wait"]);
    assert_eq!(with(Some("  nano  ")), ["nano"]);
    assert_eq!(with(Some("")), ["vi"]);
    assert_eq!(with(None), ["vi"]);
}

#[test]
fn without_tmpdir_the_temp_file_is_in_tmp() {
    let fake = Fake::new()
        .tty()
        .file("todo.txt", FIXTURE)
        .var("TODO_FILE", "todo.txt")
        .var("TMPDIR", "");
    let ran = edit(&fake, &["1"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.edited()[0].parent().unwrap(), Path::new("/tmp"));
}

/// Name, the other writer's file (left by a write that stopped when the
/// name says so, and then also written when the name goes on), what the
/// editor writes, the exit code, a part of stderr, the file after. Only a
/// refusal of a line a finish changed says the finish; every one says a
/// write given up.
type Failure = (
    &'static str,
    &'static str,
    &'static str,
    u8,
    &'static str,
    &'static str,
);

const BROKEN: &str = "Call\u{2028}a\nBuy milk\n";

const FAILURES: [Failure; 14] = [
    (
        "changed by another writer",
        "Phone client\nBuy milk\n",
        "Ring client\n",
        3,
        "1 changed while it was being edited",
        "Phone client\nBuy milk\n",
    ),
    (
        "changed by a write that stopped",
        "Phone client\nBuy milk\n",
        "Ring client\n",
        3,
        "finished the write that stopped: todo.txt\nlsty: 1 changed while",
        "Phone client\nBuy milk\n",
    ),
    (
        "changed since a write that stopped, by another writer",
        "Phone client\nBuy milk\n",
        "Ring client\n",
        3,
        "did not finish the write that stopped: todo.txt changed since\nlsty: \
         1 changed while",
        "Phone client\nBuy milk\n",
    ),
    (
        "a stamp after a write that stopped",
        FIXTURE,
        "x 2026-09-29 Call client\n",
        3,
        "a text edit can't change a stamp",
        FIXTURE,
    ),
    (
        "deleted",
        "Buy milk\n",
        "Ring client\n",
        3,
        "changed while it was being edited",
        "Buy milk\n",
    ),
    (
        "stamp",
        "",
        "x 2026-09-29 Call client\n",
        3,
        "a text edit can't change a stamp",
        FIXTURE,
    ),
    (
        "id changed",
        "",
        "Call client +work id:zzzz\n",
        3,
        "an id is never changed",
        FIXTURE,
    ),
    ("invalid value", "", "Call due:never\n", 2, "lsty:", FIXTURE),
    (
        "a unicode space and a tag alone",
        "",
        "\u{a0} +p\n",
        3,
        "1 would be empty",
        FIXTURE,
    ),
    (
        "a priority and a unicode space",
        "",
        "(A) \u{a0}\n",
        3,
        "1 would be empty",
        FIXTURE,
    ),
    (
        "a unicode space between tags",
        "",
        "(A) +p \u{a0} +q\n",
        3,
        "1 would be empty",
        FIXTURE,
    ),
    (
        "a break more than the line had",
        "",
        "Ring\u{2028}a\u{2028}b\n",
        2,
        "a task is one line",
        BROKEN,
    ),
    (
        "a break of another kind",
        "",
        "Ring\u{85}a\n",
        2,
        "a task is one line",
        BROKEN,
    ),
    (
        "a cleared line",
        "\nBuy milk\n",
        "Ring\n",
        3,
        "changed while it was being edited",
        "\nBuy milk\n",
    ),
];

/// What the other writer of the row `name` leaves in `d`: a write that
/// stopped, a write, or both.
fn other_writes(d: &Path, name: &str, other: &str) -> io::Result<()> {
    if name.contains("stopped") {
        stop(d, other);
    }
    if other.is_empty() || name.ends_with("stopped") {
        return Ok(());
    }
    fs::write(d.join("todo.txt"), other)
}

/// The file at the start and after, for the row `name` that says `after`.
fn files(name: &str, after: &'static str) -> (&'static str, &'static str) {
    match name {
        "id changed" => {
            let held = "Call client +work id:k3f9\nBuy milk\n";
            (held, held)
        }
        _ if after == BROKEN => (BROKEN, after),
        _ => (FIXTURE, after),
    }
}

#[test]
fn a_failure_keeps_the_text_and_names_the_file() {
    for (name, other, typed, exit, message, after) in FAILURES {
        let (start, after) = files(name, after);
        let fake = fake(start);
        let d = fake.path();
        let fake = fake.editing(move |path| {
            other_writes(&d, name, other)?;
            fs::write(path, typed)
        });
        let ran = edit(&fake, &["1"]);
        assert_eq!(ran.code, exit, "{name}: {}", ran.err);
        assert_eq!(fake.todo(), after, "{name}");
        let files = temp_files(&fake);
        assert_eq!(files.len(), 1, "{name}");
        let noted = ran.err.contains("the write that stopped");
        let said = (ran.err.contains(message), noted);
        let want = (true, message.contains("stopped"));
        assert_eq!(said, want, "{name}: {}", ran.err);
        let hint = format!("your text is in {}", files[0].display());
        assert!(ran.err.trim_end().ends_with(&hint), "{name}: {}", ran.err);
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), typed, "{name}");
    }
}

/// A line put above while the editor runs, by a write or by the finish of
/// one that stopped.
#[test]
fn an_insert_above_moves_the_edit_with_the_task() {
    for stopped in [false, true] {
        let fake = fake(FIXTURE);
        let d = fake.path();
        let fake = fake.editing(move |path| {
            let above = "New\nCall client +work\nBuy milk\n";
            if stopped {
                stop(&d, above);
            } else {
                fs::write(d.join("todo.txt"), above)?;
            }
            fs::write(path, "Ring client\n")
        });
        let ran = edit(&fake, &["1"]);
        let note = if stopped {
            "finished the write that stopped: todo.txt\n"
        } else {
            ""
        };
        let out = format!("{note}1 Ring client\n");
        assert_eq!((ran.code, ran.out.as_str()), (0, out.as_str()));
        assert_eq!(fake.todo(), "New\nRing client\nBuy milk\n");
        assert_eq!(temp_files(&fake).len(), 0);
    }
}

#[test]
fn an_editor_that_fails_changes_nothing_and_keeps_the_file() {
    let fake =
        fake(FIXTURE).editing(|_| Err(io::Error::other("exit status 1")));
    let ran = edit(&fake, &["1"]);
    assert_eq!(ran.code, 1);
    assert_eq!(fake.todo(), FIXTURE);
    let files = temp_files(&fake);
    assert_eq!(files.len(), 1);
    assert_eq!(
        ran.err,
        format!(
            "lsty: exit status 1\nhint: your text is in {}\n",
            files[0].display()
        )
    );
}

const HELD: &str =
    "Call client id:k3f9 started:2026-09-29T0800Z owner:agent2\n";
const HELD_TYPED: &str =
    "Ring client id:k3f9 started:2026-09-29T0800Z owner:agent2\n";

#[test]
fn a_held_claim_stops_an_agent_before_the_editor_starts() {
    let claimed = (3, "is claimed by agent2");
    for (args, (code, said)) in [
        (&["id:k3f9"][..], claimed),
        // a number is refused only when the call would pass by id
        (&["1"], claimed),
        (&["1", "--takeover"], (2, "agents name tasks by id")),
    ] {
        let fake = typing(fake(HELD), HELD_TYPED);
        let ran = edit(&fake, &[args, &["--owner", "agent1"]].concat());
        assert_eq!(ran.code, code, "{args:?}: {}", ran.err);
        assert!(ran.err.contains(said), "{args:?}: {}", ran.err);
        assert_eq!(ran.edited().len(), 0, "{args:?}");
        assert_eq!(temp_files(&fake).len(), 0, "{args:?}");
        assert_eq!(fake.todo(), HELD);
    }
}

#[test]
fn takeover_lets_the_agent_edit_a_held_task() {
    let taken = typing(fake(HELD), HELD_TYPED);
    let ran = edit(&taken, &["id:k3f9", "--owner", "agent1", "--takeover"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(taken.todo(), HELD_TYPED);
    assert!(ran.out.starts_with("k3f9 Ring client"), "{}", ran.out);
    // and the call that a refused edit of the claim hints keeps the flag
    let fake = typing(fake(HELD), "Ring client id:k3f9\n");
    let ran = edit(&fake, &["id:k3f9", "--owner", "agent1", "--takeover"]);
    let hint = "stop id:k3f9 --takeover;";
    assert!(ran.err.contains(hint), "{}", ran.err);
}

/// Arguments, the exit code and a part of the output.
type Usage = (&'static [&'static str], u8, &'static str);

const USAGE: [Usage; 6] = [
    // the call a hint gives repeats --takeover
    (&["id:o", "--takeover"], 3, "reopen id:o --takeover first"),
    (&["1,2"], 2, "edit takes one"),
    (&["1", "--json"], 2, "edit does not take --json"),
    (&[], 2, "missing argument"),
    (&["1", "2"], 2, "edit takes one"),
    (&["9"], 3, "no task 9"),
];

#[test]
fn bad_calls_never_start_the_editor() {
    for (args, exit, want) in USAGE {
        let fake = fake(FIXTURE).file("done.txt", "x 2026-09-01 Old id:o\n");
        let ran = edit(&fake, args);
        assert_eq!(ran.code, exit, "{args:?}: {}", ran.err);
        let text = format!("{}{}", ran.err, ran.out);
        assert!(text.contains(want), "{args:?}: {text}");
        assert!(ran.edited().is_empty(), "{args:?}");
    }
}

#[test]
fn edit_needs_two_terminals() {
    let fake = Fake::new().file("todo.txt", FIXTURE);
    let ran = fake.run(&["edit", "1", "--human"]);
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (2, "lsty: edit needs a terminal\n")
    );
}

#[test]
fn no_lock_is_held_while_the_editor_runs() {
    let fake = fake(FIXTURE);
    let todo_path = fake.path().join("todo.txt");
    let fake = fake.editing(move |path| {
        let want = [Want {
            file: todo_path.clone(),
            mode: Mode::Exclusive,
        }];
        let mut held =
            acquire(&want, Duration::from_millis(200), &Cancel::new())
                .map_err(io::Error::other)?;
        fs::write(&todo_path, "Call client +work\n(A) Buy milk\n")?;
        held.release().map_err(io::Error::other)?;
        fs::write(path, "Ring client +work\n")
    });
    let ran = edit(&fake, &["1"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(fake.todo(), "Ring client +work\n(A) Buy milk\n");
}

#[test]
fn a_file_that_cannot_be_read_is_kept_in_the_error() {
    let fake = fake(FIXTURE).editing(|path| fs::remove_file(path));
    let ran = edit(&fake, &["1"]);
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.starts_with("lsty: read the edited text: open "),
        "{}",
        ran.err
    );
    assert!(ran.err.contains("hint: your text is in "), "{}", ran.err);
}

#[test]
fn a_temp_file_that_stays_does_not_fail_a_saved_edit() {
    let fake = fake(FIXTURE);
    let tmp = fake.path().join("tmp");
    let locked = tmp.clone();
    let fake = fake.editing(move |path| {
        fs::write(path, "Ring client +work\n")?;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500))
    });
    let ran = edit(&fake, &["1"]);
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(fake.todo(), "Ring client +work\nBuy milk\n");
}

#[test]
fn keeping_the_text_extends_a_hint() {
    let path = Path::new("/tmp/x.txt");
    let plain = keep_text(
        Error::new(
            Code::EditConflict,
            errs::Fail::of(&io::Error::other("changed")),
        ),
        path,
    );
    assert_eq!(
        plain.hint(&Lsty::CLI).as_deref(),
        Some("your text is in /tmp/x.txt")
    );
    // a command in the hint still starts as the call does
    let hinted = keep_text(
        Error::new(Code::WrongState, errs::Fail::of(&io::Error::other("no")))
            .with_hint(errs::Words::Addm),
        path,
    );
    assert_eq!(
        hinted
            .hint(&Lsty::cli(vec!["--file".into(), "a.txt".into()], false))
            .as_deref(),
        Some(
            "use lsty --file a.txt addm for several tasks; your text is \
             in /tmp/x.txt"
        )
    );
}

#[test]
fn a_line_that_is_not_text_is_saved_as_it_was_and_shown_drawn() {
    let fake = fake(b"Call caf\xe9\nBuy\n");
    let fake = fake.editing(|path| {
        assert_eq!(fs::read(path)?, b"Call caf\xe9\n");
        fs::write(path, b"Ring caf\xe9\n")
    });
    let ran = edit(&fake, &["1"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        fs::read(fake.path().join("todo.txt")).unwrap(),
        b"Ring caf\xe9\nBuy\n"
    );
    assert_eq!(ran.out, "1 Ring caf\u{fffd}\n");
}

/// Ids that come one after the other, and the number of them asked for;
/// a source asked for more than it holds fails, so that a loop that does
/// not end shows as a failure.
struct Names(&'static [&'static str], Cell<usize>);

impl IdSource for Names {
    fn next(&self, _: usize) -> Result<String> {
        let at = self.1.get();
        self.1.set(at + 1);
        let name = self.0.get(at);
        name.map(|s| (*s).to_owned()).ok_or_else(|| {
            Error::new(
                Code::Io,
                errs::Fail::of(&io::Error::other("asked too often")),
            )
        })
    }
}

#[test]
fn a_temp_name_that_is_taken_is_drawn_again() {
    let fake = fake("");
    let dir = fake.path().join("tmp");
    fs::write(dir.join("lsty-edit-one.txt"), "mine").unwrap();
    fs::write(dir.join("lsty-edit-two.txt"), "mine").unwrap();
    let names = Names(&["one", "two", "three"], Cell::new(0));
    let (path, _file) = create_unique(&dir, &names).unwrap();
    assert_eq!(path, dir.join("lsty-edit-three.txt"));
    assert_eq!(names.1.get(), 3);
    assert_eq!(fs::read(dir.join("lsty-edit-two.txt")).unwrap(), b"mine");
}

#[test]
fn a_temp_name_is_drawn_again_only_so_often() {
    let fake = fake("");
    let dir = fake.path().join("tmp");
    fs::write(dir.join("lsty-edit-one.txt"), "mine").unwrap();
    let names = Names(&["one"; NAME_TRIES], Cell::new(0));
    let err = create_unique(&dir, &names).unwrap_err();
    assert_eq!(names.1.get(), NAME_TRIES);
    assert_eq!(err.code(), Code::Io);
    assert!(
        err.message().contains("lsty-edit-one.txt"),
        "{}",
        err.message()
    );
}

#[test]
fn a_temp_file_that_cannot_be_made_fails_at_once() {
    let fake = fake("");
    let names = Names(&["one"], Cell::new(0));
    let err = create_unique(&fake.path().join("none"), &names).unwrap_err();
    assert_eq!(names.1.get(), 1);
    assert_eq!(err.code(), Code::Io);
}

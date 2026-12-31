//! Identity and `--expect` through the whole command line.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    time::Duration,
};

use lsty_core::{
    errs::lossy,
    lock::{Cancel, Mode, Want, acquire},
    todotxt::Line,
};

use super::{
    commands::{COMMANDS, Command},
    output::Json,
    parse::Opt,
    run_tests::{Fake, Ran},
};

const LIST: &str = "Call client +work\nAdd CLI ls id:k3f9\nWrite docs\n\
    After dep:k3f9 id:b\nHeld id:h started:2026-09-29T0800Z owner:agent2\n\
    C dep:d id:c\nD dep:c id:d started:2026-09-29T0800Z owner:agent1\n\
    Twin id:z\nTwin id:z\n";

const FILES: [(&str, &str); 8] = [
    ("todo.txt", LIST),
    (
        "done.txt",
        "x 2026-09-01 Old id:o\nx 2026-09-29 pri:A\nx 2026-09-01 Gone\n\
         x 2026-09-01 Twin done id:z\n",
    ),
    ("my list/todo.txt", "Other\nSub task id:s1\nBad id:_a\n"),
    ("two.txt", "A id:a1\nB id:b2\n"),
    ("turned.txt", "a\u{202e}b\n"),
    ("two.done.txt", "x 2026-09-01 Old id:o\n"),
    ("a\tb\\.txt", "Sub task id:s1\n"),
    ("a\n", "Sub task id:s1\n"),
];

fn fake() -> Fake {
    let fake = Fake::new().var("TODO_FILE", "todo.txt");
    (FILES.iter()).fold(fake, |fake, (name, text)| fake.file(name, text))
}

/// A command line, and the exit code and output it earns.
type Refused = (&'static [&'static str], u8, &'static str);

/// What `next` says of an agent's own claim on a cycle.
const NEXT: &str = "7 D dep:c id:d started:2026-09-29T0800Z owner:agent1\n\
    d resumed: D\n\
    d is blocked by id:c (C) (dependency cycle); \
    use lsty undep id:d on id:c first\n";

/// Refused command lines and what each earns; the command a hint gives
/// runs as printed.
const REFUSED: &[Refused] = &[
    (
        &["prepend", "id:h", "x"],
        3,
        "lsty: h: a text edit can't change a stamp\n\
         hint: pick another task with lsty next; pass --takeover only when told to\n",
    ),
    // the retry keeps the options, so pasting it is not refused as claimed
    (
        &["do", "id:d", "--takeover", "--owner", "agent2"],
        3,
        "lsty: task d is blocked by id:c (C) (dependency cycle)\n\
         hint: use lsty --owner agent2 do id:d --takeover --ignore-blocked\n",
    ),
    (
        &["--human", "do", "id:h,id:b", "--takeover", "--archive"],
        3,
        "lsty: task b is blocked by 2 (Add CLI ls)\n\
         hint: finish what it waits for first, or use lsty --human do id:h \
         id:b --takeover --archive --ignore-blocked\n",
    ),
    // a task of the call that do would not take is not left to a do of it
    (
        &["prepend", "id:k3f9,id:h", "x "],
        3,
        "lsty: k3f9: a text edit can't change a stamp\n\
         hint: start it first: lsty start id:k3f9\n",
    ),
    (
        &["--human", "prepend", "id:b,id:d", "x "],
        3,
        "lsty: b: a text edit can't change a stamp\n\
         hint: finish what it waits for first\n",
    ),
    // a start of the two is not taken: it finishes no prerequisite
    (
        &["append", "id:k3f9,id:b", "owner:bob"],
        3,
        "lsty: k3f9: a text edit can't change a claim\n\
         hint: use lsty start id:k3f9\n",
    ),
    // nor a delete of the task another holds, when its last word goes
    (
        &["del", "id:h", "Held"],
        3,
        "lsty: h would be empty\n\
         hint: pick another task with lsty next; pass --takeover only when \
         told to\n",
    ),
    // another owner of its own claim asks for nothing
    (
        &["append", "id:d", "owner:bob"],
        3,
        "lsty: d: a text edit can't change a claim\n",
    ),
    (
        &["append", "id:h", "owner:bob"],
        3,
        "lsty: h: a text edit can't change a claim\n\
         hint: pick another task with lsty next; pass --takeover only when \
         told to\n",
    ),
    // nor a priority of a task on a loop
    (
        &["tag", "id:c", "pri:A"],
        3,
        "lsty: c: a priority isn't set by tag\n\
         hint: use lsty undep id:c on id:d first\n",
    ),
    // a text edit that would mark a task done hints what do hints there
    (
        &["--human", "prepend", "4", "x"],
        3,
        "lsty: 4: a text edit can't change a stamp\n\
         hint: finish what it waits for first\n",
    ),
    // the whole call is named only when nothing waits outside it
    (
        &["--human", "prepend", "4,1", "x"],
        3,
        "lsty: 1: a text edit can't change a stamp\n\
         hint: use lsty --human do 1\n",
    ),
    // a priority goes with each task named: the refused one, once
    (
        &["--human", "append", "1,1", "pri:b"],
        3,
        "lsty: 1: a priority isn't set by tag\n\
         hint: use lsty --human pri 1 B\n",
    ),
    (
        &["--human", "append", "2,id:k3f9", "pri:b"],
        3,
        "lsty: 2: a priority isn't set by tag\n\
         hint: use lsty --human pri 2 B\n",
    ),
    (
        &["append", "id:k3f9,id:k3f9", "pri:b"],
        3,
        "lsty: k3f9: a priority isn't set by tag\n\
         hint: use lsty pri id:k3f9 B\n",
    ),
    // twins are two tasks: the refused one is named
    (
        &["--human", "append", "8,9", "pri:b"],
        3,
        "lsty: 8: a priority isn't set by tag\n\
         hint: use lsty --human pri 8 B\n",
    ),
    (
        &["prepend", "id:k3f9", "x"],
        3,
        "lsty: k3f9: a text edit can't change a stamp\n\
         hint: start it first: lsty start id:k3f9\n",
    ),
    // on a cycle, nothing it waits for can be finished first
    (
        &["--human", "prepend", "6", "x"],
        3,
        "lsty: 6: a text edit can't change a stamp\n\
         hint: use lsty --human do 6 --ignore-blocked\n",
    ),
    (
        &["prepend", "id:d", "x"],
        3,
        "lsty: d: a text edit can't change a stamp\n\
         hint: use lsty do id:d --ignore-blocked\n",
    ),
    (
        &["prepend", "id:c", "x"],
        3,
        "lsty: c: a text edit can't change a stamp\n\
         hint: use lsty undep id:c on id:d first\n",
    ),
    (
        &["do", "id:c"],
        3,
        "lsty: task c is blocked by id:d (D) (dependency cycle)\n\
         hint: use lsty undep id:c on id:d first\n",
    ),
    (
        &["pri", "3", "A"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 3 --expect 'Write docs'\n",
    ),
    // a number typed `02` is named by its id too
    (
        &["do", "02"],
        3,
        "lsty: k3f9 is not started\n\
         hint: start it first: lsty start id:k3f9\n",
    ),
    (
        &["tag", "02", "pri:B"],
        3,
        "lsty: k3f9: a priority isn't set by tag\n\
         hint: use lsty pri id:k3f9 B\n",
    ),
    // the number is the last thing told: two priorities for one task first
    (
        &["pri", "2", "A", "2", "B"],
        2,
        "lsty: k3f9 is given two different priorities\n",
    ),
    (
        &["pri", "id:k3f9", "A", "2", "B", "4", "C", "2", "D"],
        2,
        "lsty: k3f9 is given two different priorities\n",
    ),
    (
        // a number given twice is named once
        &["pri", "2", "B", "4", "C", "2", "B"],
        2,
        "lsty: agents name tasks by id\nhint: use id:k3f9 for 2, id:b for 4\n",
    ),
    (
        &["pri", "2", "A", "--expect", "Add CLI ls"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id:k3f9 \u{2014} lsty pri id:k3f9 A\n",
    ),
    // a guard that does not hold is told as that, the first in the call
    (
        &["pri", "2", "A", "--expect", "Write docs"],
        3,
        "lsty: task 2 is \"Add CLI ls\", expected \"Write docs\"\n",
    ),
    (
        &[
            "--file", "two.txt", "pri", "1,2", "A", "--expect", "A",
            "--expect", "A",
        ],
        3,
        "lsty: task 2 is \"B\", expected \"A\"\n",
    ),
    (
        &[
            "--file", "two.txt", "reopen", "1,done:1", "--expect", "A",
            "--expect", "New",
        ],
        3,
        "lsty: task done:1 is \"Old\", expected \"New\"\n",
    ),
    (
        &[
            "--file", "two.txt", "reopen", "done:1,1", "--expect", "New",
            "--expect", "A",
        ],
        3,
        "lsty: task done:1 is \"Old\", expected \"New\"\n",
    ),
    (
        &[
            "--file", "two.txt", "restore", "1,done:1", "--expect", "A",
            "--expect", "New",
        ],
        3,
        "lsty: task done:1 is \"Old\", expected \"New\"\n",
    ),
    (
        &[
            "--file", "two.txt", "restore", "done:1,1", "--expect", "New",
            "--expect", "A",
        ],
        3,
        "lsty: task done:1 is \"Old\", expected \"New\"\n",
    ),
    (
        &[
            "--file", "two.txt", "del", "1,done:1", "--expect", "A",
            "--expect", "New",
        ],
        3,
        "lsty: task done:1 is \"Old\", expected \"New\"\n",
    ),
    (
        &[
            "--file", "two.txt", "del", "done:1,1", "--expect", "New",
            "--expect", "A",
        ],
        3,
        "lsty: task done:1 is \"Old\", expected \"New\"\n",
    ),
    (
        &["del", "2,done:1", "--expect", "Add", "--expect", "New"],
        3,
        "lsty: task 2 is \"Add CLI ls\", expected \"Add\"\n",
    ),
    (
        &[
            "--file",
            "two.txt",
            "pri",
            "9",
            "A",
            "--expect",
            "Write docs",
        ],
        3,
        "lsty: task 9 does not exist, expected \"Write docs\"\n",
    ),
    (
        &["--file", "two.txt", "pri", "9", "A"],
        2,
        "lsty: agents name tasks by id\n",
    ),
    (
        &["append", "2", "it's done", "=1"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id:k3f9 \u{2014} lsty append id:k3f9 'it'\\''s done' '=1'\n",
    ),
    (
        &["--file", "my list/todo.txt", "append", "2", "x"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id:s1 \u{2014} lsty --file 'my list/todo.txt' append id:s1 x\n",
    ),
    (
        &["--file", "my list/todo.txt", "pri", "1", "A"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty --file 'my list/todo.txt' id 1 --expect 'Other'\n",
    ),
    (
        &["--owner", "agent2", "--no-config", "append", "2", "x"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id:k3f9 \u{2014} lsty --no-config --owner agent2 append id:k3f9 x\n",
    ),
    (
        &["add", "--after", "2", "Next"],
        2,
        "lsty: agents name tasks by id\nhint: use id:k3f9 for 2\n",
    ),
    (
        // the line a number of del cannot reach first
        &["del", "done:2,3", "--expect", "", "--expect", "Write docs"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 3 --expect 'Write docs'\n",
    ),
    (
        &["pri", "2,3", "A"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 3 --expect 'Write docs'\n",
    ),
    (
        &["--owner", "agent2", "del", "3"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty --owner agent2 id 3 --expect 'Write docs'\n",
    ),
    (
        &["reopen", "done:1"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty reopen done:1 --expect 'Old'\n",
    ),
    (
        &["restore", "done:1"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty restore done:1 --expect 'Old'\n",
    ),
    // the number is told last: this line's id finds it, and it is archived
    (
        // each takes the command's own verb: the first is named
        &["restore", "done:1,done:3"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty restore done:1 --expect 'Old'\n",
    ),
    (
        &["del", "done:1"],
        3,
        "lsty: o is archived\nhint: use lsty reopen id:o first\n",
    ),
    (
        &["del", "1", "--expect", "Call client"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 1 --expect 'Call client'\n",
    ),
    (
        &["pri", "done:1", "A"],
        3,
        "lsty: o is archived\nhint: use lsty reopen id:o first\n",
    ),
    (
        &["restore", "done:1"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty restore done:1 --expect 'Old'\n",
    ),
    (
        &["reopen", "1", "--expect", "Call client"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 1 --expect 'Call client'\n",
    ),
    (
        &["id", "1"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 1 --expect 'Call client'\n",
    ),
    (
        &["id", "1,2", "--expect", "Call client"],
        2,
        "lsty: 1 --expect for 2 NR references\n\
         hint: usage: lsty id REFS [ID]\n",
    ),
    (
        &["--file", "my list/todo.txt", "do", "id:s1"],
        3,
        "lsty: s1 is not started\n\
         hint: start it first: lsty --file 'my list/todo.txt' start id:s1\n",
    ),
    // another character than the task's, though both are drawn as one
    (
        &["--file", "turned.txt", "id", "1", "--expect", "a\u{202d}b"],
        3,
        "lsty: task 1 is \"a\\u202eb\", expected \"a\\u202db\"\n",
    ),
    // no raw character is printed, nor a picture in its place
    (
        &["--file", "a\tb\\.txt", "do", "id:s1"],
        3,
        "lsty: s1 is not started\n\
         hint: start it first: lsty --file \"$(printf 'a\\011b\\134.txt')\" \
         start id:s1\n",
    ),
    (
        &["append", "2", "a\tb"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id:k3f9 \u{2014} lsty append id:k3f9 \
         \"$(printf 'a\\011b')\"\n",
    ),
    // a newline no shell reads back: no command is given
    (
        &["--file", "a\n", "do", "id:s1"],
        3,
        "lsty: s1 is not started\n\
         hint: start it first: lsty \u{2026} start id:s1\n",
    ),
    (
        &["append", "2", "a\n"],
        2,
        "lsty: agents name tasks by id\nhint: use id:k3f9\n",
    ),
    (
        &["do", "id:b"],
        3,
        "lsty: task b is blocked by id:k3f9 (Add CLI ls)\n\
         hint: finish what it waits for first\n",
    ),
    // not started and blocked, though the call allows it: still blocked
    (
        &["do", "id:b", "--ignore-blocked"],
        3,
        "lsty: task b is blocked by id:k3f9 (Add CLI ls)\n\
         hint: finish what it waits for first\n",
    ),
    // a guarded number of a line a delete does not take is archived
    (
        &["del", "done:1", "--expect", "Old"],
        3,
        "lsty: done:1 is archived\n\
         hint: use lsty reopen done:1 --expect 'Old' first\n",
    ),
    (
        &["del", "done:1", "x", "--expect", "Old"],
        3,
        "lsty: done:1 is archived\n\
         hint: use lsty reopen done:1 --expect 'Old' first\n",
    ),
    // an id among the numbers takes no guard, found or not
    (
        &["del", "id:k3f9,id:nope,done:1", "--expect", "Old"],
        3,
        "lsty: no task id:nope\n",
    ),
    // by id it is no number: archived, as for anyone
    (
        &["del", "id:o"],
        3,
        "lsty: o is archived\nhint: use lsty reopen id:o first\n",
    ),
    (
        &["del", "id:o,done:2", "--expect", ""],
        3,
        "lsty: o is archived\nhint: use lsty reopen id:o first\n",
    ),
    // of two lines, the hint is for the one a delete does not take
    (
        &["del", "done:2,done:1", "--expect", "", "--expect", "Old"],
        3,
        "lsty: done:1 is archived\n\
         hint: use lsty reopen done:1 --expect 'Old' first\n",
    ),
    // a line reopening would empty is deleted, never reopened first
    (
        &["del", "done:2", "pri", "--expect", ""],
        3,
        "lsty: done:2 is archived\nhint: use lsty del done:2 --expect ''\n",
    ),
    (
        &["--human", "del", "done:2", "pri"],
        3,
        "lsty: done:2 is archived\nhint: use lsty --human del done:2\n",
    ),
    (
        &["--human", "tag", "done:2", "x:y"],
        3,
        "lsty: done:2 is archived\nhint: use lsty --human del done:2\n",
    ),
    (
        &["reopen", "done:2"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty del done:2 --expect ''\n",
    ),
    (
        &["restore", "done:2"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty del done:2 --expect ''\n",
    ),
    // an archived line with an id has it checked in place, its own or shared
    (
        &["id", "done:1"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id done:1 --expect 'Old'\n",
    ),
    (
        &["id", "done:4"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id done:4 --expect 'Twin done'\n",
    ),
    // a shared id names no one line, nor one lsty may not write
    (
        &["do", "id:z"],
        3,
        "lsty: id:z is on 2 lines\n\
         hint: use lsty id 8 --expect 'Twin' to give one a new id\n",
    ),
    (
        &[
            "--human",
            "--file",
            "my list/todo.txt",
            "dep",
            "1",
            "on",
            "3",
        ],
        2,
        "lsty: id _a is not a valid id\n\
         hint: use lsty --file 'my list/todo.txt' --human id 3 --expect 'Bad' \
         to give it a new id\n",
    ),
    // an archived line with no id is reopened before it takes one
    (
        &["id", "done:3", "--expect", "Gone"],
        3,
        "lsty: done:3 is archived\n\
         hint: use lsty reopen done:3 --expect 'Gone' first\n",
    ),
    (
        &["id", "done:3"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty reopen done:3 --expect 'Gone'\n",
    ),
    // a refusal of the line's options does not give them back
    (
        &["--owner", "a", "--human", "add", "x"],
        2,
        "lsty: --owner and --human cannot be used together\n\
         hint: usage: lsty add TEXT\u{2026}\n",
    ),
    (
        &["--owner", "a", "--human", "--json", "add", "x"],
        2,
        concat!(
            r#"{"version":3,"file":null,"done_file":null,"#,
            r#""today":"2026-09-29","error":{"code":"usage","exit":2,"#,
            r#""message":"--owner and --human cannot be used together","#,
            "\"hint\":\"usage: lsty add TEXT\u{2026}\"}}\n",
        ),
    ),
    (
        &["--file", "a.txt", "--file", "b.txt", "add", "x"],
        2,
        "lsty: option --file given twice\n\
         hint: usage: lsty add TEXT\u{2026}\n",
    ),
    (
        &["--file", "a.txt", "--sort", "due"],
        2,
        "lsty: tui does not take --sort\nhint: usage: lsty tui [FILE]\n",
    ),
    // JSON escapes a raw character, so its hint holds the word as it is
    (
        &["--file", "a\tb\\.txt", "--json", "bogus"],
        2,
        concat!(
            r#"{"version":3,"file":null,"done_file":null,"#,
            r#""today":"2026-09-29","error":{"code":"unknown_command","#,
            r#""exit":2,"message":"unknown command \"bogus\"","#,
            r#""hint":"run \"lsty --file 'a\tb'\\\\'.txt' help\" for the "#,
            r#"commands","command":"bogus"}}"#,
            "\n",
        ),
    ),
    // not refused: its own claim on a cycle says how to go on
    (&["next"], 0, NEXT),
    (&["next", "--start"], 0, NEXT),
];

/// The number is told after a run that writes nothing, which takes no lock
/// a reader holds up.
#[test]
fn a_refused_number_waits_for_no_reader() {
    let fake = fake().var("LSTY_OWNER", "agent1");
    let want = [Want {
        file: fake.path().join("todo.txt"),
        mode: Mode::Shared,
    }];
    let mut held =
        acquire(&want, Duration::from_millis(200), &Cancel::new()).unwrap();
    let ran = fake.run(&["pri", "2", "A", "--no-config"]);
    held.release().unwrap();
    assert!(ran.err.contains("agents name tasks by id"), "{}", ran.err);
    // a list that cannot be read has no id to hint
    fs::set_permissions(&want[0].file, fs::Permissions::from_mode(0o000))
        .unwrap();
    if fs::read(&want[0].file).is_ok() {
        return; // root reads it anyway
    }
    let ran = fake.run(&["pri", "2", "A", "--no-config"]);
    assert_eq!(ran.err, "lsty: agents name tasks by id\n");
}

#[test]
fn a_refusal_hints_a_call_that_runs() {
    for (args, code, err) in REFUSED {
        // the owner comes from the line when the line names one
        let owner = (!args.contains(&"--owner")).then_some("agent1");
        let fake = owner.map_or_else(fake, |o| fake().var("LSTY_OWNER", o));
        let ran = fake.run(args);
        let said = ran.err.clone() + &ran.out;
        assert_eq!((ran.code, said.as_str()), (*code, *err), "{args:?}");
        for (name, text) in FILES {
            let now = fs::read_to_string(fake.path().join(name)).unwrap();
            assert_eq!(now, text, "{args:?}: {name}");
        }
        runs_as_printed(&fake, &ran, args);
    }
}

/// Calls, and the hint each earns, none for one that runs.
type Chain = &'static [(&'static str, &'static str)];

/// The calls of an agent whose start waits for a task no id finds: each is
/// the call hinted last, or that start again.
const CHAINS: &[(&str, Chain)] = &[
    (
        "A id:a+b dep:w\nB id:w dep:a+b\n",
        &[
            (
                "start id:w",
                "use lsty id 1 --expect 'A' to give it a new id",
            ),
            ("id 1 --expect 'A'", ""),
            ("start id:w", "use lsty undep id:w on id:NEW first"),
            ("undep id:w on id:NEW", ""),
            ("start id:w", ""),
        ],
    ),
    (
        "A id:a dep:w\nB id:w dep:a\nC id:a\n",
        &[
            (
                "start id:w",
                "use lsty id 1 --expect 'A' to give one a new id",
            ),
            ("id 1 --expect 'A'", ""),
            ("start id:w", "use lsty undep id:w on id:NEW first"),
            ("undep id:w on id:NEW", ""),
            ("start id:w", ""),
        ],
    ),
    // text that a shell and JSON each write in their own way, after an
    // option that is quoted too
    (
        "say \"it's\" a\\b ä id:k\nB id:k\n",
        &[
            (
                r"--owner 'o'\''x' start id:k",
                r#"use lsty --owner 'o'\''x' id 1 --expect 'say "it'\''s" a'\\'b ä' to give one a new id"#,
            ),
            (r#"id 1 --expect 'say "it'\''s" a'\\'b ä'"#, ""),
            ("start id:NEW", ""),
        ],
    ),
    // off a cycle the message names the blocker, `1 (A)`
    (
        "A id:a+b\nB id:w dep:a+b\n",
        &[
            ("start id:w", "finish what it waits for first"),
            ("start 1", "use id: — lsty id 1 --expect 'A'"),
            ("id 1 --expect 'A'", ""),
            ("start id:w", "finish what it waits for first"),
            ("start id:NEW", ""),
            ("do id:NEW", ""),
            ("start id:w", ""),
        ],
    ),
    // the id that `a/k` draws is named in vain, on no loop
    (
        "A id:a/k\nR dep:nazm\n",
        &[
            ("start 1 --expect 'A'", "use id: — lsty id 1 --expect 'A'"),
            ("id 1 --expect 'A'", ""),
        ],
    ),
];

#[test]
fn an_agent_gets_from_a_blocked_start_to_a_start() {
    for (list, steps) in CHAINS {
        let fake = Fake::new()
            .file("todo.txt", list)
            .var("TODO_FILE", "todo.txt")
            .var("LSTY_OWNER", "agent1");
        let mut new = String::new();
        for (call, hint) in *steps {
            let words = shell_words(&call.replace("NEW", &new));
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let ran = fake.run(&words);
            let hinted =
                ran.err.lines().find_map(|l| l.strip_prefix("hint: "));
            let want = hint.replace("NEW", &new);
            assert_eq!(hinted.unwrap_or_default(), want, "{list}{call}");
            assert_eq!(ran.code == 0, hint.is_empty(), "{list}{call}");
            if !hint.is_empty() {
                let json = fake.run(&[&words[..], &["--json"]].concat()).out;
                let hint = Json::string(&want);
                let field = format!("\"hint\":{}", hint.as_str());
                assert!(json.contains(&field), "{list}{call}: {json}");
            }
            let given = ran.out.split_once("is now id:");
            if let Some((id, _)) = given.and_then(|(_, r)| r.split_once(' ')) {
                id.clone_into(&mut new);
            }
        }
    }
}

/// A list and its done file, a call, and what it says each time it runs,
/// the command said last having run in between.
type Back<'a> = (&'a str, &'a str, &'a str, &'a [&'a str]);

/// Calls on closed tasks, or beside them, where the step to give depends on
/// the list.
const BACKS: &[Back<'_>] = &[
    // the id of the task would name its old record, on a loop
    (
        "A\nT id:t dep:t\n",
        "x 2026-09-01 T id:t dep:t\n",
        "--human do --archive 2",
        &[
            "use lsty --human id done:1 --expect 'T' to give one a new id",
            "use lsty --human do 2 --archive --ignore-blocked\n",
        ],
    ),
    // which stays where it is, or waits for no task that waits for it
    (
        "A\nT id:t dep:t\n",
        "x 2026-09-01 T id:t dep:t\n",
        "--human do 2",
        &["use lsty --human do 2 --ignore-blocked\n"],
    ),
    (
        "T id:t dep:u\nU id:u\n",
        "x 2026-09-01 T id:t dep:u\n",
        "--human do --archive 1",
        &["or use lsty --human do 1 --archive --ignore-blocked\n"],
    ),
    // the last of the tasks it waits for leads back, two tasks on
    (
        "T id:t dep:z\nZ id:z\nW id:w\nU id:u dep:v\nV id:v dep:t\n",
        "x 2026-09-01 T id:t dep:w dep:u\n",
        "--human do --archive 1",
        &["use lsty --human id done:1 --expect 'T' to give one a new id"],
    ),
    // the half of an interrupted move is written over
    (
        "A\nT id:t dep:t\n",
        "x 2026-09-29 T id:t dep:t\n",
        "--human do --archive 2",
        &["use lsty --human do 2 --archive --ignore-blocked\n"],
    ),
    // the old records of both would be on a loop, of one they are not
    (
        "T id:t dep:z\nU id:u\nZ id:z\n",
        "x 2026-09-01 T id:t dep:u\nx 2026-09-01 U id:u dep:t\n",
        "--human do --archive 1,2",
        &["or use lsty --human do 1 --archive --ignore-blocked\n"],
    ),
    (
        "T id:t dep:z\nU id:u\nZ id:z\n",
        "x 2026-09-01 T id:t dep:u\nx 2026-09-01 U id:u dep:t\n",
        "--human do 1,2",
        &["or use lsty --human do 1 2 --ignore-blocked\n"],
    ),
    (
        "T id:t dep:z\nU id:u\nZ id:z\n",
        "x 2026-09-01 T id:t\nx 2026-09-01 U id:u\n",
        "--human do --archive 1,2",
        &["or use lsty --human do 1 2 --archive --ignore-blocked\n"],
    ),
    // the links lead to the first twin, whichever is named first
    (
        "T id:t dep:t\nV id:t dep:z\nZ id:z\n",
        "x 2026-09-01 T id:t dep:t\n",
        "--human do --archive 2,1",
        &["use lsty --human id done:1 --expect 'T' to give one a new id"],
    ),
    (
        "T id:t dep:z\nV id:t\nZ id:z\n",
        "x 2026-09-01 T id:t dep:z\n",
        "--human do --archive 1,2",
        &["or use lsty --human do 1 2 --archive --ignore-blocked\n"],
    ),
    // the archived task takes the id the way back needs
    (
        "G id:c\n",
        "x 2026-09-01 A id:a\nx 2026-09-02 C id:c wontdo:true\n",
        "--human do --archive 1 done:2",
        &["done:2 is already won't do; use lsty --human id done:2 first"],
    ),
    // a reopen would close a loop, which the step before it opens
    (
        "x 2026-09-01 T id:t dep:p\nP id:p dep:t\n",
        "",
        "--human pri 1 A",
        &[
            "1 is done\nhint: use lsty --human undep 1 on 2 first",
            "1 is done\nhint: use lsty --human reopen 1 first",
            "1 prioritized (A)",
        ],
    ),
    // which would leave a twin of its half too: that is told first
    (
        "x 2026-09-01 T id:t dep:p\nP id:p dep:t\n",
        "x 2026-09-01 T id:t dep:p\nx 2026-09-01 B id:t\n",
        "--human pri 1 A",
        &[
            "use lsty --human id done:2 --expect 'B' to give one a new id",
            "use lsty --human undep 1 on 2 first",
            "use lsty --human reopen 1 first",
            "1 prioritized (A)",
        ],
    ),
    // each task by the name the call has for it
    (
        "x 2026-09-01 T id:t dep:p\nP id:p dep:t\n",
        "",
        "--owner bot start id:t",
        &[
            "use lsty --owner bot undep id:t on id:p first",
            "use lsty --owner bot reopen id:t first",
            "t started",
        ],
    ),
    (
        "P id:p dep:t\nx 2026-09-01 T id:t dep:p\n",
        "",
        "--human pri id:t A",
        &["t is done\nhint: use lsty --human undep id:t on 1 first"],
    ),
    // by the link the todo file holds, however long the loop
    (
        "P id:p dep:q\nQ id:q dep:w\n",
        "x 2026-09-01 W id:w dep:p\n",
        "--human pri done:1 A",
        &[
            "archived\nhint: use lsty --human undep 2 on done:1 first",
            "archived\nhint: use lsty --human reopen done:1 first",
        ],
    ),
    // of two that wait for it, the first; by the last branch of a list too
    (
        "P id:p dep:w dep:q\nQ id:q dep:w\n",
        "x 2026-09-01 W id:w dep:p\n",
        "--human pri done:1 A",
        &["use lsty --human undep 1 on done:1 first"],
    ),
    (
        "x 2026-09-01 T id:t dep:a\nA id:a dep:b dep:c\nB id:b\nC id:c dep:t\n",
        "",
        "--human pri 1 A",
        &["use lsty --human undep 1 on 2 first"],
    ),
    // the task that waits is on a loop already, which `undep` opens too
    (
        "P id:p dep:w dep:q\nQ id:q dep:p\n",
        "x 2026-09-01 W id:w dep:p\n",
        "--human pri done:1 A",
        &[
            "use lsty --human undep 1 on 2 done:1 first",
            "use lsty --human reopen done:1 first",
        ],
    ),
    // the half an interrupted move left is the one that opens
    (
        "T id:t dep:a\nx 2026-09-01 A id:a dep:t\n",
        "x 2026-09-01 A id:a dep:t\n",
        "--human start done:1",
        &[
            "use lsty --human undep 2 on 1 first",
            "use lsty --human reopen done:1 first",
        ],
    ),
    (
        "x 2026-09-01 T id:t dep:p\nP id:p dep:t\n",
        "x 2026-09-01 T id:t dep:p\n",
        "--human pri 1 A",
        &["1 is done\nhint: use lsty --human undep 1 on 2 first"],
    ),
    (
        "T id:t dep:t\n",
        "x 2026-09-01 T id:t dep:t\n",
        "--human pri done:1 A",
        &["use lsty --human reopen done:1 first"],
    ),
    (
        "T id:t dep:t\nK\n",
        "x 2026-09-01 T id:t dep:t\n",
        "--human wontdo done:1 2",
        &[
            "use lsty --human reopen done:1 first\n2 won't",
            "1 already gone",
        ],
    ),
    // an agent's number is given the id that finds the task, not a reopen
    // that would close a loop, and no step where no id does
    (
        "P id:p dep:t\n",
        "x 2026-09-01 T id:t dep:p\n",
        "--owner bot undep id:p on done:1",
        &["agents name tasks by id\nhint: use id:t for done:1\n"],
    ),
    (
        "P id:p dep:t\nx 2026-09-01 T id:t dep:p\n",
        "x 2026-09-01 T id:t dep:p\n",
        "--owner bot undep id:p on done:1",
        &["agents name tasks by id\n"],
    ),
    (
        "P id:p dep:t\nx 2026-09-01 T id:t dep:p\n",
        "x 2026-09-01 T id:t dep:p\n",
        "--owner bot restore done:1",
        &["agents name tasks by id\n"],
    ),
    (
        "P id:p dep:t\n",
        "x 2026-09-01 N\nx 2026-09-01 T id:t dep:p\n",
        "--owner bot reopen done:1 done:2",
        &["agents name tasks by id\nhint: use id:t for done:2\n"],
    ),
    // no loop goes through a task that stays closed
    (
        "x 2026-09-01 T id:t dep:p\nx 2026-09-01 P id:p dep:q\nQ id:q dep:t\n",
        "",
        "--human pri 1 A",
        &["use lsty --human reopen 1 first", "1 prioritized (A)"],
    ),
    // the todo file holds no link to cut
    (
        "",
        "x 2026-09-01 S id:s dep:s\n",
        "--human pri done:1 A",
        &["done:1 is archived\n"],
    ),
    (
        "x 2026-09-01 S id:s dep:s\n",
        "",
        "--human pri 1 A",
        &[
            "use lsty --human undep 1 on 1 first",
            "use lsty --human reopen 1 first",
        ],
    ),
    // tasks that would close a loop together are opened one at a time
    (
        "x 2026-09-01 A id:a dep:b\nx 2026-09-01 B id:b dep:a\n",
        "",
        "--human start 1,2",
        &[
            "1 is done\nhint: use lsty --human reopen 1 first",
            "2 is done\nhint: use lsty --human undep 2 on 1 first",
            "2 is done\nhint: use lsty --human reopen 1 2 first",
        ],
    ),
    // and so are those an open task ties together
    (
        "x 2026-09-01 A id:a dep:o\nO id:o dep:b\n\
         x 2026-09-01 B id:b dep:a\n",
        "",
        "--human pri 1,3 A",
        &[
            "1 is done\nhint: use lsty --human reopen 1 first",
            "3 is done\nhint: use lsty --human undep 3 on 1 first",
            "3 is done\nhint: use lsty --human reopen 1 3 first",
        ],
    ),
    // links that all point one way close none
    (
        "x 2026-09-01 A id:a dep:b dep:o\nx 2026-09-01 B id:b dep:o\nO id:o\n",
        "",
        "--human pri 1,2 A",
        &[
            "1 is done\nhint: use lsty --human reopen 1 2 first",
            "2 prioritized (A)",
        ],
    ),
    // nor do those between the open tasks of the call
    (
        "x 2026-09-01 A id:a\nB dep:c\nC id:c dep:e\nD dep:c\nE id:e\n",
        "",
        "--human start 1,2,3,4",
        &["use lsty --human reopen 1 2 3 4 first"],
    ),
    // nor do records of one id, where there are no links; with links, which
    // one an id finds hangs on the order they are opened in
    (
        "x 2026-09-03 T id:t\n",
        "x 2026-09-01 T id:t\nx 2026-09-02 T id:t\n",
        "--human start done:1,done:2",
        &["use lsty --human reopen done:1 done:2 first"],
    ),
    (
        "K\n",
        "x 2026-09-01 A id:t\nx 2026-09-02 B id:t dep:t\n",
        "--human pri done:2,done:1 A",
        &[
            "use lsty --human id done:2 first",
            "use lsty --human reopen done:2 done:1 first",
        ],
    ),
    // a half need not wait for what its archived line waits for: the links
    // are those of the half
    (
        "x 2026-09-01 A id:a dep:p\nP id:p dep:a\n",
        "x 2026-09-01 A id:a\n",
        "--human pri done:1 A",
        &[
            "use lsty --human undep 1 on 2 first",
            "use lsty --human reopen done:1 first",
        ],
    ),
    (
        "x 2026-09-01 A id:a\nx 2026-09-01 P id:p dep:c\n\
         x 2026-09-01 C id:c dep:z\nZ id:z\n",
        "x 2026-09-01 A id:a dep:p\n",
        "--human pri done:1,2,3 A",
        &["use lsty --human reopen done:1 2 3 first"],
    ),
    // which waits for none where the archived line does
    (
        "x 2026-09-01 A id:a\nP id:p dep:b\nx 2026-09-01 B id:b dep:p\nK\n",
        "x 2026-09-01 A id:a dep:p\n",
        "--human wontdo done:1 3 4",
        &["use lsty --human reopen done:1 first\n3 is already done; \
           use lsty --human undep 3 on 2 first"],
    ),
    // nor is an archived line of another day, asked before the half
    (
        "P id:p dep:u\nx 2026-09-01 D id:u dep:p\n",
        "x 2026-09-02 E id:u\n",
        "--human wontdo done:1 2",
        &["use lsty --human reopen done:1 first\n2 is already done; \
           use lsty --human undep 2 on 1 first"],
    ),
    (
        "P id:p dep:u\nx 2026-09-01 D id:u dep:p\n",
        "x 2026-09-02 E id:u dep:p\n",
        "--human wontdo done:1 2",
        &[
            "use lsty --human reopen done:1 first\n2 is already done; \
             use lsty --human undep 2 on 1 first",
            "2 is already done; use lsty --human reopen 2 first",
            "2 won't do: D",
        ],
    ),
    // of tasks passed over, the first keeps its step
    (
        "x 2026-09-01 T id:t dep:p\nP id:p dep:t\nK\n",
        "",
        "--human wontdo 1,3",
        &["1 is already done; use lsty --human undep 1 on 2 first\n3 won't"],
    ),
    // one an open task waits for beside it is not proven to be on none
    (
        "x 2026-09-01 T id:t dep:p\nP id:p dep:t dep:q\nQ id:q dep:u\n\
         x 2026-09-01 U id:u dep:p\nK\n",
        "",
        "--human wontdo 1,4,5",
        &["use lsty --human undep 1 on 2 first\n4 is already done\n5 won't"],
    ),
    // one passed over is no part of the loop asked of the next
    (
        "x 2026-09-01 T id:t dep:y\nY id:y\nx 2026-09-01 U id:u dep:z\n\
         Z id:z dep:t\nK\n",
        "",
        "--human wontdo 1,3,5",
        &["use lsty --human reopen 1 first\n\
           3 is already done; use lsty --human reopen 3 first\n5 won't"],
    ),
    // the numbers are those of the list the write left, once it adds a line
    // above; one it archives leaves its line blank
    (
        "R id:r due:2026-12-25 rec:1d\nP id:p dep:b\n\
         x 2026-09-01 B id:b wontdo:true dep:p\n",
        "",
        "--human do 1,3",
        &["3 is already won't do; use lsty --human undep 4 on 3 first"],
    ),
    (
        "R due:2026-12-25 rec:1d\nx 2026-09-01 A id:a\n\
         x 2026-09-01 B id:b wontdo:true\n",
        "",
        "--human do 1,3",
        &["3 is already won't do; use lsty --human reopen 4 first"],
    ),
    (
        "R due:2026-12-25 rec:1d\nP id:p dep:b\n\
         x 2026-09-01 B id:b wontdo:true dep:p\n",
        "",
        "--human do --archive 1,3",
        &["3 is already won't do; use lsty --human undep 4 on 3 first"],
    ),
    // an id stays the name, and so does a number that did not move
    (
        "R due:2026-12-25 rec:1d\nP id:p dep:b\n\
         x 2026-09-01 B id:b wontdo:true dep:p\n",
        "",
        "--human do 1,id:b",
        &["use lsty --human undep id:b on 3 first"],
    ),
    (
        "R\nx 2026-09-01 B id:b wontdo:true\n",
        "",
        "--human do 1,02",
        &["02 is already won't do; use lsty --human reopen 02 first"],
    ),
    // no step to a new id that would close a loop: `a/k` draws `nazm`, and
    // `a` draws `bzzn`
    (
        "A id:a/k dep:r\nR id:r dep:nazm\n",
        "",
        "--owner bot id 1 --expect A",
        &["1 \u{2192} id:r \u{2192} 1 would be a dependency cycle\n"],
    ),
    (
        "A id:a/k dep:nazm\n",
        "x 2026-09-01 B id:a/k\n",
        "--owner bot start 1 --expect A",
        &["agents name tasks by id\n"],
    ),
    (
        "",
        "x 2026-09-01 A id:a/k dep:nazm\n",
        "--owner bot reopen done:1 --expect A",
        &["done:1 reopened as 1\n"],
    ),
    // but of the next line of its file with that id, which draws another
    (
        "B id:b\nA id:a dep:b dep:bzzn\nC id:a\n",
        "",
        "--human do --archive 2",
        &[
            "blocked by 1 (B)\n\
             hint: use lsty --human id 3 --expect 'C' to give one a new id",
            "or use lsty --human do 2 --archive --ignore-blocked\n",
        ],
    ),
    (
        "",
        "x 2026-09-01 A id:a dep:bzzn\nx 2026-09-01 B id:a\n",
        "--owner bot del done:1 --expect A",
        &[
            "use lsty --owner bot id done:2 --expect 'B' first",
            "use lsty --owner bot reopen done:1 --expect 'A' first",
        ],
    ),
    (
        "K\n",
        "x 2026-09-01 A id:a dep:bzzn\nx 2026-09-01 B id:a\n",
        "--human wontdo done:1 1",
        &["done:1 is already done; use lsty --human id done:2 first\n1 won't"],
    ),
    (
        "",
        "x 2026-09-01 A id:a dep:bzzn\nx 2026-09-01 B id:a\n",
        "--owner bot reopen done:1,done:2 --expect A --expect B",
        &["use lsty --owner bot id 2 --expect 'B' to give one a new id"],
    ),
    (
        "A id:a dep:w dep:bzzn\nW id:w dep:a\nC id:a\n",
        "",
        "--owner bot start id:w",
        &[
            "use lsty --owner bot id 3 --expect 'C' to give one a new id",
            "use lsty --owner bot undep id:w on id:a first",
            "w started",
        ],
    ),
    (
        "A dep:bzzn id:a\nB id:a\n",
        "",
        "--owner bot start 1 --expect A",
        &[
            "use id: \u{2014} lsty --owner bot id 2 --expect 'B'",
            "use id:a \u{2014} lsty --owner bot start id:a",
        ],
    ),
    // the first of several, named as the call names it
    (
        "A id:a/k\nB id:b/k\n",
        "",
        "--owner bot start 01,2 --expect A --expect B",
        &["use id: \u{2014} lsty --owner bot id 01 --expect 'A'"],
    ),
    // asked before the others use up what a call may walk
    (
        "A id:a/k dep:nazm\nB id:b/k dep:z\nB id:c/k dep:z\nB id:d/k dep:z\n\
         B id:e/k dep:z\nB id:f/k dep:z\nB id:g/k dep:z\nB id:h/k dep:z\n\
         B id:i/k dep:z\nB id:j/k dep:z\nB id:k/k dep:z\nB id:l/k dep:z\n\
         B id:m/k dep:z\nB id:n/k dep:z\nB id:o/k dep:z\nB id:p/k dep:z\n\
         C id:a/k\n",
        "",
        "--owner bot id 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16",
        &["use id: \u{2014} lsty --owner bot id 17 --expect 'C'"],
    ),
    // which a step that gives no new id does not close
    (
        "",
        "x 2026-09-01 A id:a/k dep:nazm\nx 2026-09-01 B id:b\n\
         x 2026-09-01 C id:b\n",
        "--human pri done:1,done:2 A",
        &["use lsty --human reopen done:1 first\n"],
    ),
    // of two lines of one id the other draws none that is known
    (
        "A dep:bzzn id:a\nB id:a\n",
        "",
        "--human start id:a",
        &[
            "id:a is on 2 lines\n\
             hint: use lsty --human id 2 --expect 'B' to give one a new id",
            "a started",
        ],
    ),
    (
        "x 2026-09-01 A id:b\n",
        "x 2026-09-01 A id:b\nx 2026-09-01 C id:b\n",
        "--human start 1",
        &[
            "use lsty --human id done:2 --expect 'C' to give one a new id",
            "use lsty --human reopen 1 first",
            "1 started",
        ],
    ),
    // an agent's call names a line of the todo file by number to `id` alone
    (
        "x 2026-09-01 C id:a/k\n",
        "x 2026-09-02 A\nx 2026-09-02 B\n",
        "--owner bot id 1,done:1,done:2 --expect C --expect A --expect B",
        &["use lsty --owner bot reopen done:1 done:2 --expect 'A' --expect"],
    ),
    // a line with nothing to say does not hide the step of another
    (
        "A\nB id:a/k dep:nazm\n",
        "",
        "--owner bot id 1,2",
        &["id: — lsty --owner bot id 1 --expect 'A'"],
    ),
    (
        "B id:a/k dep:nazm\nA\n",
        "",
        "--owner bot start 1,2",
        &["id: — lsty --owner bot id 2 --expect 'A'"],
    ),
    // of many such lines two are asked, but `id` finds the step of a line
    // it does not take behind any number of them
    (
        "B id:a/k dep:nazm\nB id:a/l dep:gtyq\nA\n",
        "",
        "--owner bot start 1,2,3",
        &["agents name tasks by id\n"],
    ),
    (
        "B id:a/k dep:nazm\nB id:a/l dep:gtyq\nA\n",
        "",
        "--owner bot id 1,2,3",
        &["id: — lsty --owner bot id 3 --expect 'A'"],
    ),
    (
        "B id:a/k dep:nazm\nB id:a/l dep:gtyq\nB id:a/m dep:4692\n\
         B id:a/n dep:wxwk\nB id:a/o dep:cr8b\n",
        "x 2026-09-01 A\n",
        "--owner bot id 1,2,3,4,5,done:1",
        &["id: — lsty --owner bot reopen done:1 --expect 'A'"],
    ),
    // the first line the command does not take, before or behind one it does
    (
        "A\n",
        "x 2026-09-01 B\n",
        "--owner bot id 1,done:1",
        &["id: — lsty --owner bot reopen done:1 --expect 'B'"],
    ),
    (
        "A\n",
        "x 2026-09-01 B\n",
        "--owner bot start done:1,1",
        &["id: — lsty --owner bot reopen done:1 --expect 'B'"],
    ),
];

#[test]
fn the_way_back_from_a_closed_task_runs() {
    for (todo, done, call, says) in BACKS {
        let fake = Fake::new()
            .file("todo.txt", todo)
            .file("done.txt", done)
            .var("TODO_FILE", "todo.txt");
        let args: Vec<&str> = call.split(' ').collect();
        for want in *says {
            let ran = fake.run(&args);
            let said = ran.err.clone() + &ran.out;
            // one with its line end is the last said: no hint follows it
            let last = !want.ends_with('\n') || said.ends_with(want);
            assert!(said.contains(want) && last, "{call}: {said}");
            let runs = want.matches("lsty ").count();
            assert_eq!(runs_as_printed(&fake, &ran, &args), runs, "{said}");
            for step in said.lines().filter_map(call_in) {
                let step: Vec<&str> =
                    step.iter().map(String::as_str).collect();
                assert_eq!(fake.run(&step).code, 0, "{call}: {step:?}");
            }
        }
    }
}

/// The words a message may give after a call.
const TAILS: &[&str] =
    &[" first", " to give one a new id", " to give it a new id"];

/// Of a message, the call after `lsty ` that a person can run as printed;
/// `None` where `lsty` starts words, not a call.
fn call_in(said: &str) -> Option<Vec<String>> {
    let (before, call) = said.split_once("lsty ")?;
    let prose = ["usage: ", "pick another task with "];
    let elided = call.starts_with('\u{2026}');
    if elided || prose.iter().any(|p| before.ends_with(p)) {
        return None;
    }
    let call = TAILS
        .iter()
        .fold(call, |c, t| c.strip_suffix(t).unwrap_or(c));
    Some(shell_words(call))
}

/// The options a hint's command repeats, when its command takes them.
const REPEATED: &[(&str, Opt)] = &[
    ("--takeover", Opt::Takeover),
    ("--archive", Opt::Archive),
    ("--no-archive", Opt::NoArchive),
];

/// Each call `ran` prints (its hint, a `use lsty …` of its output) runs
/// on `fake` as it was, to exit 0. Each repeats the options of `case` its
/// command takes, and no message tells a call that gave `--takeover` to pass
/// it only when told to.
fn runs_as_printed(fake: &Fake, ran: &Ran, case: &[&str]) -> usize {
    let hints = ran.err.lines().filter_map(|l| l.strip_prefix("hint: "));
    let uses = ran.out.lines().filter(|l| l.contains("use lsty "));
    let saved = files(&fake.path());
    let said = ran.err.clone() + &ran.out;
    let told = said.contains("pass --takeover only");
    assert!(!(told && case.contains(&"--takeover")), "{case:?}: {said}");
    let mut run = 0;
    for words in hints.chain(uses).filter_map(call_in) {
        put_back(&fake.path(), &saved);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let command = words
            .iter()
            .find_map(|w| COMMANDS.iter().find(|c| c.name == *w));
        let opts = command.expect("a printed call runs a command").opts;
        for (flag, opt) in REPEATED {
            let repeated = case.contains(flag) && opts.contains(opt);
            let given = words.contains(flag);
            assert_eq!(given, repeated, "{flag}: {case:?} -> {words:?}");
        }
        let again = fake.run(&words);
        run += 1;
        let said = again.err + &again.out;
        assert_eq!(again.code, 0, "{case:?} -> {words:?}: {said}");
    }
    put_back(&fake.path(), &saved);
    run
}

/// Every file under `dir` and its bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
    found
}

/// Puts `saved` back under `dir`, as `files` read it.
fn put_back(dir: &Path, saved: &[(PathBuf, Vec<u8>)]) {
    for (path, _) in files(dir) {
        if !saved.iter().any(|(p, _)| *p == path) {
            fs::remove_file(path).unwrap();
        }
    }
    for (path, bytes) in saved {
        fs::write(path, bytes).unwrap();
    }
}

/// The words a shell reads from `line`: quotes, backslashes and `printf`.
fn shell_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted) = (vec![], String::new(), false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            '\\' if !quoted => word.extend(chars.next()),
            '"' if !quoted => {
                let call = chars.as_str().strip_prefix("$(printf '");
                let (text, rest) =
                    call.and_then(|c| c.split_once("')\"")).expect(line);
                word += &printf(text);
                chars = rest.chars();
            }
            ' ' if !quoted => words.push(std::mem::take(&mut word)),
            c => word.push(c),
        }
    }
    assert!(!quoted, "{line}: a quote is left open");
    words.push(word);
    words
}

/// What `printf` prints for `format`, whose escapes are three octal digits.
fn printf(format: &str) -> String {
    let mut parts = format.split('\\');
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let (octal, text) = part.split_at(3);
        out.push(u8::from_str_radix(octal, 8).unwrap());
        out.extend(text.bytes());
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn an_agent_may_guard_each_number_of_id() {
    let fake = fake().var("LSTY_OWNER", "agent1");
    let ran = fake.run(&[
        "id",
        "1,3",
        "--expect",
        "Call client",
        "--expect",
        "Write docs",
        "--no-config",
    ]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.out.lines().count(), 2);
}

#[test]
fn guards_pair_with_the_numbers_and_skip_ids() {
    let fake = fake();
    let ran = fake.human(&[
        "pri", "1", "A", "id:k3f9", "B", "3", "C", "--expect", "Call",
        "--expect", "docs",
    ]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        fake.todo(),
        LIST.replacen("Call", "(A) Call", 1)
            .replacen("Add", "(B) Add", 1)
            .replacen("Write", "(C) Write", 1)
    );
}

#[test]
fn the_json_mismatch_carries_the_task_and_both_texts() {
    let fake = fake();
    let ran = fake.run(&[
        "id",
        "1",
        "--owner",
        "agent1",
        "--expect",
        "Call",
        "--json",
        "--no-config",
    ]);
    assert_eq!(ran.code, 3);
    assert!(ran.out.contains(
        "\"hint\":null,\"nr\":1,\"source\":\"todo\",\"id\":null,\
         \"actual\":\"Call client\",\"expected\":\"Call\"}"
    ));
}

#[test]
fn an_identity_error_comes_before_the_files_are_looked_for() {
    let fake = Fake::new();
    let ran = fake.run(&["pri", "1", "A", "--json", "--no-config"]);
    assert_eq!(ran.code, 2);
    assert!(ran.out.contains("\"file\":null,\"done_file\":null"));
    assert!(ran.out.contains("\"code\":\"no_identity\""));
}

#[test]
fn a_read_may_be_guarded_and_never_needs_an_identity() {
    let fake = fake();
    let ok = fake.run(&["show", "3", "--expect", "docs", "--no-config"]);
    assert_eq!(ok.code, 0, "{}", ok.err);
    let bad = fake.run(&["show", "3", "--expect", "nope", "--no-config"]);
    assert_eq!(bad.code, 3);
    assert_eq!(
        bad.err,
        "lsty: task 3 is \"Write docs\", expected \"nope\"\n"
    );
    let twice = fake.run(&["show", "3", "--expect", "a", "--expect", "b"]);
    assert_eq!(twice.code, 2);
}

/// A reference no task can have: line 0 and a number beyond any file.
const NO_LINE: &[(&str, &str)] = &[("0", "0"), ("99999999999", "99999999999")];

#[test]
fn a_guard_on_a_line_that_cannot_exist_has_the_task_shape() {
    for (arg, nr) in NO_LINE {
        let fake = fake();
        let ran = fake.human(&["pri", arg, "A", "--expect", "x", "--json"]);
        assert_eq!(ran.code, 3, "{arg}");
        let want = format!(
            "\"message\":\"task {arg} does not exist, expected \\\"x\\\"\",\
             \"hint\":null,\"nr\":{nr},\"source\":\"todo\",\"id\":null,\
             \"actual\":null,\"expected\":\"x\"}}}}"
        );
        assert!(ran.out.contains(&want), "{}", ran.out);
    }
}

/// Every kind of line a write command can meet: open with and without an
/// id, blocked, on a cycle (started by this agent and not), done, done with
/// nothing to reopen, won't do with nothing to reopen, claimed by another
/// agent, started by this one; two lines with one id, which a done line
/// has too, and two done.txt lines with one id; a cycle through an id lsty
/// may not write, and one through an id on two lines.
const SWEPT: &str = "Open\nWith id id:a\nB dep:a id:b\nC dep:d id:c\n\
    D dep:c id:d started:2026-09-29T0800Z owner:agent1\n\
    x 2026-09-20 Done\nx 2026-09-20 pri:A\n\
    x 2026-09-20 wontdo:true\n\
    Held id:e started:2026-09-29T0800Z owner:agent2\n\
    Mine id:f started:2026-09-29T0800Z owner:agent1\n\
    Twin id:z\nTwin id:z\n\
    P id:a+b dep:w\nQ id:w dep:a+b\n\
    R id:v dep:y\nS id:y dep:v\nS two id:y\n";
const SWEPT_DONE: &str = "x 2026-09-01 Old\nx 2026-09-01 pri:A\n\
    x 2026-09-01 Kept id:o\nx 2026-09-01 Twin done id:z\n\
    x 2026-09-01 Pair id:u\nx 2026-09-01 Pair two id:u\n";

/// The words each synopsis placeholder but a reference stands for, in
/// turn.
const ARGUMENTS: &[(&str, &[&str])] = &[
    ("TEXT…", &["y", "x now", "owner:bob", "started:2026-10-01"]),
    ("TERM…", &["x"]),
    ("PRIORITY", &["A"]),
    ("PRIORITY…", &["A"]),
    ("DATE", &["2026-10-01"]),
    ("TAG…", &["k:v", "owner:bob", "started:2026-10-01"]),
    ("ID", &["nw"]),
    ("N", &["1"]),
    ("POS", &["1"]),
    ("on", &["on"]),
];

/// The argument lists of `synopsis` for `named`: each optional part left
/// out and given, up to the first `|`.
fn calls(synopsis: &str, named: &str) -> Vec<Vec<String>> {
    let synopsis = synopsis.split(" | ").next().unwrap_or_default();
    let (mut forms, mut group) = (vec![vec![]], None);
    let mut after_on = false;
    for word in synopsis.split(' ') {
        let bare = word.trim_matches(['[', ']']);
        let found = ARGUMENTS.iter().find(|(p, _)| *p == bare);
        let args = match (after_on, found) {
            (true, _) => vec!["id:a"],
            (false, Some((_, args))) => args.to_vec(),
            (false, None) if bare.starts_with("REF") => vec![named],
            (false, None) => panic!("{bare}: no argument stands for it"),
        };
        after_on = bare == "on";
        if word.starts_with('[') {
            group = Some(vec![vec![]]);
        }
        let grow = |forms: &[Vec<String>]| -> Vec<Vec<String>> {
            let each =
                args.iter().flat_map(|a| forms.iter().map(move |f| (f, a)));
            let grown = |(f, a): (&Vec<String>, &&str)| {
                [&f[..], &[(*a).to_owned()]].concat()
            };
            each.map(grown).collect()
        };
        match &mut group {
            Some(group) => *group = grow(group),
            None => forms = grow(&forms),
        }
        if let Some(group) = group.take_if(|_| word.ends_with(']')) {
            let given = forms.iter().flat_map(|f| {
                group.iter().map(move |g| [f.clone(), g.clone()].concat())
            });
            let given: Vec<_> = given.collect();
            forms.extend(given);
        }
    }
    forms
}

/// A reference the sweep names, the guard it takes, and whether it names
/// a line on a cycle.
type Swept = (String, Vec<String>, bool);

/// Every line of the sweep's lists by number, unguarded and guarded, and
/// every id, unguarded.
fn swept() -> Vec<Swept> {
    let lines = SWEPT.lines().map(|l| (String::new(), l));
    let done = SWEPT_DONE.lines().map(|l| ("done:".to_owned(), l));
    let numbered = lines
        .enumerate()
        .chain(done.enumerate())
        .map(|(i, (file, l))| (format!("{file}{}", i + 1), l));
    let ids = SWEPT.lines().chain(SWEPT_DONE.lines()).filter_map(|l| {
        let id = l.split(' ').find_map(|w| w.strip_prefix("id:"))?;
        Some((format!("id:{id}"), l))
    });
    let tag = |l: &str, key: &str| {
        l.split(' ')
            .find_map(|w| w.strip_prefix(key))
            .map(str::to_owned)
    };
    // it waits for a task that waits for it
    let on_cycle = |line: &str| {
        let (id, dep) = (tag(line, "id:"), tag(line, "dep:"));
        dep.is_some()
            && SWEPT
                .lines()
                .any(|l| tag(l, "id:") == dep && tag(l, "dep:") == id)
    };
    let mut named: Vec<Swept> = Vec::new();
    for (reference, line) in numbered.chain(ids) {
        if named.iter().any(|(r, _, _)| *r == reference) {
            continue;
        }
        let cycle = on_cycle(line);
        named.push((reference.clone(), vec![], cycle));
        if !reference.starts_with("id:") {
            let text = lossy(&Line::parse(line.as_bytes()).text());
            let guard = vec!["--expect".to_owned(), text];
            named.push((reference, guard, cycle));
        }
    }
    named
}

/// One call of the sweep.
struct Case {
    args: Vec<String>,
    /// Its task is on a dependency cycle.
    cycle: bool,
    /// An agent names a task by its number with no guard.
    unnamed: bool,
}

impl Case {
    /// The same call by a person.
    fn by_a_person(&self) -> Self {
        Self {
            args: [&self.args[..], &["--human".to_owned()]].concat(),
            cycle: self.cycle,
            unnamed: false,
        }
    }
}

/// `command` in each form on one swept line, by an agent, and by a person
/// where nothing is guarded.
fn cases_of(
    command: &Command,
    (reference, guard, cycle): &Swept,
) -> Vec<Case> {
    let (name, synopsis) = command.synopsis.split_once(' ').unwrap();
    let taken = REPEATED.iter().filter(|(_, o)| command.opts.contains(o));
    let flags: Vec<Vec<String>> = [vec![]]
        .into_iter()
        .chain(taken.map(|(flag, _)| vec![(*flag).to_owned()]))
        .collect();
    let bare = guard.is_empty() && !reference.starts_with("id:");
    let forms = calls(synopsis, reference);
    let lines = forms.iter().flat_map(|f| {
        let line = [&[name.to_owned()], &f[..], guard].concat();
        flags.iter().map(move |flag| [&line[..], flag].concat())
    });
    let by_agent = lines.map(|line| Case {
        unnamed: bare && line.contains(reference),
        args: [line, vec!["--no-config".to_owned()]].concat(),
        cycle: *cycle,
    });
    let both = by_agent.flat_map(|agent| {
        let person = guard.is_empty().then(|| agent.by_a_person());
        [Some(agent), person].into_iter().flatten()
    });
    both.collect()
}

/// Every write on tasks, in each form, on each line.
fn sweep() -> Vec<Case> {
    // and the call that says how to go on with a claim
    let next = [
        &["next", "--no-config"][..],
        &["next", "--start", "--no-config"],
    ];
    let mut cases: Vec<Case> = next
        .iter()
        .map(|words| Case {
            args: words.iter().map(|w| (*w).to_owned()).collect(),
            cycle: false,
            unnamed: false,
        })
        .collect();
    for command in COMMANDS.iter().filter(|c| c.writes && c.tasks) {
        // each line alone, and beside one of another's claim on no task
        let beside = swept().into_iter().flat_map(|(r, guard, cycle)| {
            let two = format!("{r},id:f");
            let two = (r != "id:f").then(|| (two, guard.clone(), cycle));
            [(r, guard, cycle)].into_iter().chain(two)
        });
        cases.extend(beside.flat_map(|line| cases_of(command, &line)));
    }
    cases
}

/// Runs a case on the swept list and every call it prints; how many ran.
fn holds(case: &Case) -> usize {
    let fake = Fake::new()
        .file("todo.txt", SWEPT)
        .file("done.txt", SWEPT_DONE)
        .var("TODO_FILE", "todo.txt")
        .var("LSTY_OWNER", "agent1");
    let args: Vec<&str> = case.args.iter().map(String::as_str).collect();
    let saved = case.unnamed.then(|| files(&fake.path()));
    let ran = fake.run(&args);
    // an agent's unguarded number writes nothing
    if let Some(saved) = saved {
        assert_ne!(ran.code, 0, "{args:?}: {}", ran.out);
        assert_eq!(files(&fake.path()), saved, "{args:?}");
    }
    // on a cycle nothing it waits for can be finished first
    let said = ran.err.clone() + &ran.out;
    let finish = said.contains("finish what it waits for");
    assert!(!(finish && case.cycle), "{args:?}: {said}");
    runs_as_printed(&fake, &ran, &args)
}

/// Runs each case of the sweep that is `part` of `PARTS`.
fn sweep_part(part: usize) {
    let cases: Vec<_> = sweep()
        .into_iter()
        .skip(part)
        .step_by(PARTS.len())
        .collect();
    let printed: usize = cases.iter().map(holds).sum();
    let combinations = cases.len();
    eprintln!("{combinations} combinations, {printed} printed calls run");
}

/// The parts of the sweep, each short enough for the limit of a test, and
/// the test of each.
macro_rules! parts {
    ($($name:ident)*) => {
        const PARTS: &[&str] = &[$(stringify!($name)),*];
        $(
            #[test]
            fn $name() {
                let name = stringify!($name);
                sweep_part(PARTS.iter().position(|p| *p == name).unwrap());
            }
        )*
    };
}

parts! {
    every_printed_call_runs_0
    every_printed_call_runs_1
    every_printed_call_runs_2
    every_printed_call_runs_3
    every_printed_call_runs_4
    every_printed_call_runs_5
    every_printed_call_runs_6
    every_printed_call_runs_7
    every_printed_call_runs_8
    every_printed_call_runs_9
    every_printed_call_runs_10
    every_printed_call_runs_11
    every_printed_call_runs_12
    every_printed_call_runs_13
    every_printed_call_runs_14
    every_printed_call_runs_15
}

/// A pipe takes 4096 bytes whole, so that two calls that share one do not
/// cut into each other's refusal: up to that size it is one write, and a
/// longer one goes out in pieces of it.
#[test]
fn a_refusal_a_pipe_takes_whole_is_one_write() {
    for (stream, args) in
        [(1, &["do", "id:z"][..]), (0, &["do", "id:z", "--json"])]
    {
        let writes = |long: usize| {
            let text = format!("{} id:z\nB id:z\n", "w".repeat(long));
            let ran = Fake::new().file("todo.txt", text).human(args);
            assert_eq!(ran.code, 3);
            ran.writes[stream].clone()
        };
        let around = writes(1).iter().sum::<usize>() - 1;
        assert_eq!(writes(1), [around + 1]);
        assert_eq!(writes(4096 - around), [4096]);
        assert_eq!(writes(4097 - around), [4096, 1]);
        assert_eq!(writes(3 * 4096 - around), [4096; 3]);
        // one that is not written ends as any output that is not
        let full = Fake::new().file("todo.txt", "A\n").full();
        assert_eq!(full.human(args).code, 1);
    }
}

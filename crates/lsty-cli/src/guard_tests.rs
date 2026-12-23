//! Identity and `--expect` through the whole command line.

use std::fs;

use super::run_tests::Fake;

const LIST: &str = "Call client +work\nAdd CLI ls id:k3f9\nWrite docs\n";

const FILES: [(&str, &str); 5] = [
    ("todo.txt", LIST),
    ("done.txt", "x 2026-09-01 Old id:o\n"),
    ("my list/todo.txt", "Other\nSub task id:s1\n"),
    ("two.txt", "A id:a1\nB id:b2\n"),
    ("two.done.txt", "x 2026-09-01 Old id:o\n"),
];

fn fake() -> Fake {
    let fake = Fake::new().var("TODO_FILE", "todo.txt");
    (FILES.iter()).fold(fake, |fake, (name, text)| fake.file(name, text))
}

/// A command line, and the exit code and output it earns.
type Refused = (&'static [&'static str], u8, &'static str);

/// Refused command lines and what each earns; the command a hint gives
/// runs as printed.
const REFUSED: &[Refused] = &[
    (
        &["pri", "3", "A"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 3 --expect 'Write docs'\n",
    ),
    (
        &["pri", "id:k3f9", "A", "2", "B"],
        2,
        "lsty: agents name tasks by id\nhint: use id:k3f9 for 2\n",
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
        &["pri", "9", "A", "--expect", "Write docs"],
        3,
        "lsty: task 9 does not exist, expected \"Write docs\"\n",
    ),
    (&["pri", "9", "A"], 2, "lsty: agents name tasks by id\n"),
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
        &["del", "1", "--expect", "Call client"],
        2,
        "lsty: agents name tasks by id\n\
         hint: use id: \u{2014} lsty id 1 --expect 'Call client'\n",
    ),
    (
        &["pri", "done:1", "A"],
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
];

#[test]
fn a_refusal_hints_a_call_that_runs() {
    for (args, code, err) in REFUSED {
        // the owner comes from the line when the line names one
        let owner = (!args.contains(&"--owner")).then_some("agent1");
        let fake = owner.map_or_else(fake, |o| fake().var("LSTY_OWNER", o));
        let ran = fake.run(args);
        let said = ran.err + &ran.out;
        assert_eq!((ran.code, said.as_str()), (*code, *err), "{args:?}");
        for (name, text) in FILES {
            let now = fs::read_to_string(fake.path().join(name)).unwrap();
            assert_eq!(now, text, "{args:?}: {name}");
        }
        // a command the hint gives runs as printed, on the same list
        let hint = err.split_once("hint: ").map_or("", |(_, h)| h);
        let hint = Some(hint).filter(|h| !h.starts_with("usage: "));
        let Some((_, call)) = hint.and_then(|h| h.split_once("lsty ")) else {
            continue;
        };
        let words = shell_words(call.trim_end());
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let ran = fake.run(&words);
        assert_eq!(ran.code, 0, "{args:?}: {words:?}: {}", ran.err);
    }
}

/// The words a shell reads from `line`: quotes and backslashes only.
fn shell_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted) = (vec![], String::new(), false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            '\\' if !quoted => word.extend(chars.next()),
            ' ' if !quoted => words.push(std::mem::take(&mut word)),
            c => word.push(c),
        }
    }
    words.push(word);
    words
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
        "(A) Call client +work\n(B) Add CLI ls id:k3f9\n(C) Write docs\n"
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

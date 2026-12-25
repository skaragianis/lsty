use super::{
    run::run,
    staged::Path,
    test_util::{Dir, folder, parts},
    tx::Tx,
};
use crate::errs::{Code, Lsty, Nr, Result, Source};

fn set_text(dir: &Dir, raw: &str) -> Result<()> {
    run(&dir.env(), "text", false, |tx: &mut Tx| {
        let task = tx
            .snapshot()
            .at(Source::Todo, Nr::new(1).expect("nr"))
            .expect("task")
            .task_id();
        tx.set(task, raw, Path::Text);
        let line = tx.line_ref(task).expect("line");
        tx.push_primary(line);
        Ok(())
    })
    .map(drop)
}

const ID_MSG: &str = "1: an id is never changed";
const REOPEN: &str = "use lsty reopen 1";
const REOPEN_FIRST: &str = "use lsty reopen 1 first";
const DONE_MSG: &str = "1 is done";
const WORD: &str =
    "the text would start with a stamp-like word; reword it first";
const STAMP_MSG: &str = "1: a text edit can't change a stamp";

/// Name, the file, the text set, the hint and the message of the refusal;
/// the message is empty when the edit is accepted.
type StampRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const STAMPS: &[StampRow] = &[
    (
        "done mark added",
        "Buy\n",
        "x 2026-09-29 Buy",
        "use lsty do 1",
        STAMP_MSG,
    ),
    ("own word kept", "x\n", "x foo", WORD, STAMP_MSG),
    ("own word cut free", "foo x bar\n", "x bar", WORD, STAMP_MSG),
    (
        "own word under a priority",
        "(A) x foo\n",
        "x foo",
        WORD,
        STAMP_MSG,
    ),
    (
        "done mark typed before a date the text held",
        "buy 2026-01-01\n",
        "x 2026-01-01 buy",
        "use lsty do 1",
        STAMP_MSG,
    ),
    (
        "done mark typed before an equal word",
        "fix x y\n",
        "x fix x y",
        "use lsty do 1",
        STAMP_MSG,
    ),
    (
        "done mark removed",
        "x 2026-09-28 Fix\n",
        "Fix",
        REOPEN,
        STAMP_MSG,
    ),
    (
        "completion date changed",
        "x 2026-09-28 Fix\n",
        "x 2026-09-20 Fix",
        "the completion date is stamped",
        STAMP_MSG,
    ),
    (
        "creation date changed",
        "2026-09-20 Buy\n",
        "2026-09-21 Buy",
        "the creation date is stamped",
        STAMP_MSG,
    ),
    (
        "creation date removed",
        "2026-09-20 Buy\n",
        "Buy",
        "the creation date is stamped",
        STAMP_MSG,
    ),
    (
        "creation date added",
        "Buy\n",
        "2026-09-20 Buy",
        "the creation date is stamped",
        STAMP_MSG,
    ),
    ("id changed", "Buy id:k3f9\n", "Buy id:zzzz", "", ID_MSG),
    ("id removed", "Buy id:k3f9\n", "Buy", "", ID_MSG),
    (
        "twin changed",
        "Buy id:k\nBuy id:k\n",
        "Buy id:zzzz",
        "",
        "",
    ),
    ("twin removed", "Buy id:k\nBuy id:k\n", "Buy", "", ""),
    (
        "priority and text changed, id kept",
        "(A) Buy id:k3f9\n",
        "(B) Buy milk id:k3f9",
        "",
        "",
    ),
    (
        "pri tag other letter",
        "x 2026-09-28 Fix pri:B\n",
        "x 2026-09-28 Fix pri:A",
        REOPEN_FIRST,
        DONE_MSG,
    ),
    (
        "pri tag removed",
        "x 2026-09-28 Fix pri:B\n",
        "x 2026-09-28 Fix",
        REOPEN_FIRST,
        DONE_MSG,
    ),
    (
        "text changed, pri tag kept",
        "x 2026-09-28 Fix pri:B\n",
        "x 2026-09-28 Mend pri:B",
        "",
        "",
    ),
    (
        "a pri tag of the same value is kept",
        "Buy pri:A\n",
        "Buy milk pri:A",
        "",
        "",
    ),
    // only a delete may empty a task
    (
        "blank refused",
        "Buy\n",
        "",
        "use lsty del 1",
        "1 would be empty",
    ),
];

#[test]
fn text_edits() {
    for (name, todo, set, hint, msg) in STAMPS {
        let dir = folder(todo, None);
        let result = set_text(&dir, set);
        if msg.is_empty() {
            result.expect(name);
            let first = todo.lines().next().unwrap_or_default();
            assert_eq!(dir.todo(), todo.replacen(first, set, 1), "{name}");
            continue;
        }
        let err = result.unwrap_err();
        assert_eq!(parts(&err), (Code::WrongState, *msg, *hint), "{name}");
        assert_eq!(dir.todo(), *todo, "{name}: file");
    }
}

#[test]
fn a_stamp_error_names_the_task_and_its_state() {
    let dir = folder("Buy\n", None);
    let err = set_text(&dir, "x 2026-09-29 Buy").unwrap_err();
    assert_eq!(err.text("state"), Some("todo"));
    assert_eq!(err.task().map(|r| r.nr.get()), Some(1));
    let dir = folder("x 2026-09-28 Fix pri:B\n", None);
    let err = set_text(&dir, "x 2026-09-28 Fix").unwrap_err();
    assert_eq!(err.text("state"), Some("done"));
}

#[test]
fn the_action_path_is_not_checked() {
    let dir = folder("Buy\n", None);
    run(&dir.env(), "do", false, |tx| {
        let task = tx
            .snapshot()
            .at(Source::Todo, Nr::new(1).expect("nr"))
            .expect("task")
            .task_id();
        tx.set(task, "x 2026-09-29 Buy", Path::Action);
        Ok(())
    })
    .unwrap();
    assert_eq!(dir.todo(), "x 2026-09-29 Buy\n");
}

#[test]
fn a_new_line_on_the_text_path_must_not_be_done() {
    let rows = [
        ("x 2026-09-29 Call", Some("a new line can't start as done")),
        ("Call", None),
    ];
    for (raw, refused) in rows {
        let dir = folder("Buy\n", None);
        let result = run(&dir.env(), "add", false, |tx| {
            tx.insert(Source::Todo, 1, raw.as_bytes(), Path::Text);
            Ok(())
        });
        match refused {
            Some(message) => {
                let err = result.unwrap_err();
                assert_eq!(err.code(), Code::WrongState, "{raw}");
                assert_eq!(err.message(), message, "{raw}");
                assert_eq!(
                    err.hint(&Lsty::CLI).as_deref(),
                    Some("add it open, then use lsty do")
                );
            }
            None => assert!(result.is_ok(), "{raw}"),
        }
    }
}

#[test]
fn the_stamp_word_refusal() {
    let dir = folder("Buy\n", None);
    let err = run(&dir.env(), "x", false, |tx| {
        let task = tx
            .snapshot()
            .at(Source::Todo, Nr::new(1).expect("nr"))
            .expect("task")
            .task_id();
        Err(tx.stamp_word_refusal(task))
    })
    .unwrap_err();
    assert_eq!(
        parts(&err),
        (
            Code::WrongState,
            STAMP_MSG,
            "the text would start with a stamp-like word; reword it first"
        )
    );
}

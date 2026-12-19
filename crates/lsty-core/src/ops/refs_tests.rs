use super::{
    landing::Landing,
    refs::{Target, no_task, parse_one},
};
use crate::{
    errs::{Code, Field, Source},
    list::test_util::snapshot,
};

#[test]
fn reads_a_number_and_a_done_number() {
    let todo = parse_one("open", "012").unwrap();
    assert_eq!(todo, Target::todo(12).written("012"));
    let done = parse_one("open", "done:3").unwrap();
    assert_eq!(done, Target::at(Source::Done, 3));
    // A reference its key writes the same way keeps no copy of its text.
    for written in ["12", "done:3", "0", "id:k3f9"] {
        let target = parse_one("open", written).unwrap();
        assert_eq!(
            (target.given(), target.reference()),
            (None, written.into())
        );
    }
    // Landed, it keeps its text on its line, and is its number elsewhere.
    let todo = parse_one("open", "02").unwrap();
    let read = snapshot(&["A", "B"], &[]);
    for (now, said) in [(&["A", "B"], "02"), (&["B", "C"], "1")] {
        let landing = Landing::of(&read, &snapshot(now, &[]));
        let landed = todo.land(&landing).unwrap();
        assert_eq!(landed.target().reference(), said);
    }
}

/// The argument and the code and message it fails with.
const BAD: &[(&str, Code, &str)] = &[
    ("x", Code::Usage, "\"x\" is not a reference"),
    ("", Code::Usage, "missing argument"),
    (",", Code::Usage, "missing argument"),
    ("a\x1bb", Code::Usage, "\"a\\x1bb\" is not a reference"),
    ("done:", Code::Usage, "\"done:\" is not a reference"),
    ("-1", Code::Usage, "\"-1\" is not a reference"),
    ("1,x", Code::Usage, "\"x\" is not a reference"),
    ("1,2", Code::Usage, "open takes one reference"),
    (
        "99999999999999999999",
        Code::Usage,
        "\"99999999999999999999\" is not a reference",
    ),
];

#[test]
fn refuses_anything_else() {
    for (arg, code, message) in BAD {
        let err = parse_one("open", arg).unwrap_err();
        assert_eq!((err.code(), err.message()), (*code, *message), "{arg:?}");
    }
}

#[test]
fn no_task_names_the_reference_it_was_given() {
    let by_id = parse_one("open", "id:abc").unwrap();
    let err = no_task(&by_id);
    assert_eq!(err.to_string(), "no task id:abc");
    assert_eq!(err.text("id"), Some("abc"));
    let line = no_task(&parse_one("open", "done:7").unwrap());
    assert_eq!(line.field("nr"), Some(&Field::Int(7)));
}

use crate::{
    errs::{Code, Error, Field, Name, Nr, Of, Source},
    ops::{
        AddParams, Outcome, Toggle, add,
        test_util::{Dir, folder, parts, typed},
    },
};

const E: &str = "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01";

/// Name, file, the line number, the typed line, the file after and the
/// refusal or the messages that must be among those said.
type Row = (
    &'static str,
    &'static str,
    u32,
    &'static str,
    &'static str,
    Result<&'static [&'static str], (Code, &'static str)>,
);

const ROWS: &[Row] = &[
    (
        "text in front",
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01\n",
        1,
        "(A) 2026-09-20 Re-Call client +work id:c1 due:2026-10-01",
        "(A) 2026-09-20 Re-Call client +work id:c1 due:2026-10-01\n",
        Ok(&[]),
    ),
    (
        "trailing spaces are dropped",
        "Buy\n",
        1,
        "Buy milk  ",
        "Buy milk\n",
        Ok(&[]),
    ),
    (
        "done marker",
        "Buy milk\n",
        1,
        "x Buy milk",
        "Buy milk\n",
        Err((Code::WrongState, "use lsty do 1")),
    ),
    (
        "a creation date typed onto a line without one",
        "Buy milk\n",
        1,
        "2026-01-01 Buy milk",
        "2026-01-01 Buy milk\n",
        Ok(&[]),
    ),
    (
        "a creation date changed",
        "2026-09-20 Buy milk\n",
        1,
        "2026-09-21 Buy milk",
        "2026-09-21 Buy milk\n",
        Ok(&[]),
    ),
    (
        "a creation date deleted",
        "2026-09-20 Buy milk\n",
        1,
        "Buy milk",
        "Buy milk\n",
        Ok(&[]),
    ),
    (
        "a date made into text is read as text",
        "2026-09-20 Buy milk\n",
        1,
        "2026-09-2x Buy milk",
        "2026-09-2x Buy milk\n",
        Ok(&[]),
    ),
    (
        "a completion date deleted leaves the creation date read as it",
        "x 2026-10-14 2026-10-01 Buy\n",
        1,
        "x 2026-10-01 Buy",
        "x 2026-10-01 Buy\n",
        Ok(&[]),
    ),
    (
        "a done task without any date",
        "x 2026-10-14 2026-10-01 Buy\n",
        1,
        "x Buy",
        "x Buy\n",
        Ok(&[]),
    ),
    (
        "a completion date changed",
        "x 2026-10-14 Buy\n",
        1,
        "x 2026-10-15 Buy",
        "x 2026-10-15 Buy\n",
        Ok(&[]),
    ),
    (
        "dates edited on a task with a recurrence and a claim",
        "2026-09-20 Buy rec:+1w owner:ann started:2026-10-01T0700Z\n",
        1,
        "2026-09-21 Buy rec:+1w owner:ann started:2026-10-01T0700Z",
        "2026-09-21 Buy rec:+1w owner:ann started:2026-10-01T0700Z\n",
        Ok(&[]),
    ),
    (
        "second id",
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01\n",
        1,
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01 id:zz",
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01\n",
        Err((Code::WrongState, "")),
    ),
    (
        "id taken",
        "Buy\nCall id:c1\n",
        1,
        "Buy id:c1",
        "Buy\nCall id:c1\n",
        Err((Code::IdTaken, "")),
    ),
    (
        "own id",
        "Buy\n",
        1,
        "Buy id:mine",
        "Buy id:mine\n",
        Ok(&[]),
    ),
    (
        "fuzzy date",
        "Buy\n",
        1,
        "Buy due:fri",
        "Buy due:2026-10-02\n",
        Ok(&[]),
    ),
    (
        "bad date",
        "Buy\n",
        1,
        "Buy due:soon",
        "Buy due:soon\n",
        Ok(&["1 has due:soon, which is not a date"]),
    ),
    (
        "bad t date",
        "Buy\n",
        1,
        "Buy t:later",
        "Buy t:later\n",
        Ok(&["1 has t:later, which is not a date"]),
    ),
    (
        "a bad date already there is left alone",
        "Buy due:soon\n",
        1,
        "Buy milk due:soon",
        "Buy milk due:soon\n",
        Ok(&[]),
    ),
    (
        "bad recurrence",
        "Buy\n",
        1,
        "Buy rec:often",
        "Buy rec:often\n",
        Ok(&["1 has rec:often, which is not valid"]),
    ),
    (
        "second due",
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01\n",
        1,
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01 due:fri",
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01 \
         due:2026-10-02\n",
        Ok(&["1 already has due:2026-10-01; the first one counts"]),
    ),
    (
        "cycle: of loops as short, one of open tasks",
        "A id:a dep:d dep:c\nx 2026-12-01 D id:d dep:b\nC id:c dep:b\nB id:b\n",
        4,
        "B id:b dep:a",
        "A id:a dep:d dep:c\nx 2026-12-01 D id:d dep:b\nC id:c dep:b\nB id:b\n",
        Err((Code::Cycle, "4 → 1 → 3 → 4 would be a dependency cycle")),
    ),
    (
        "cycle through a done task",
        "x 2026-09-28 A id:a dep:b\nB id:b\n",
        2,
        "B id:b dep:a",
        "x 2026-09-28 A id:a dep:b\nB id:b\n",
        Err((Code::Cycle, "2 → 1 → 2 would be a dependency cycle")),
    ),
    (
        "a task on a cycle, its dep: kept",
        "A id:a dep:b\nB id:b dep:a\n",
        1,
        "A more id:a dep:b",
        "A id:a dep:b\nB id:b dep:a\n",
        Err((Code::Cycle, "1 → 2 → 1 is a dependency cycle")),
    ),
    (
        "a task on a cycle, its dep: taken off",
        "A id:a dep:b\nB id:b dep:a\n",
        1,
        "A more id:a",
        "A more id:a\nB id:b dep:a\n",
        Ok(&[]),
    ),
    (
        "nothing left",
        "Buy milk\n",
        1,
        "",
        "Buy milk\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "a priority the line had, cut free of a copy",
        "(A) foo (A) +a\n",
        1,
        "(A) +a",
        "(A) foo (A) +a\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "a priority cut with the text, a tag typed",
        "(A) foo\n",
        1,
        "+a",
        "(A) foo\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "own word, then only a space",
        "x\n",
        1,
        "x ",
        "x\n",
        Err((
            Code::WrongState,
            "the text would start with a stamp-like word; reword it first",
        )),
    ),
    (
        "own word then a stamp tag",
        "x\n",
        1,
        "x started:2026-09-29T0900Z",
        "x\n",
        Err((
            Code::WrongState,
            "the text would start with a stamp-like word; reword it first",
        )),
    ),
    (
        "own word then a date",
        "x\n",
        1,
        "x 2026-01-01",
        "x\n",
        Err((
            Code::WrongState,
            "the text would start with a stamp-like word; reword it first",
        )),
    ),
    (
        "own priority word then text",
        "(B)\n",
        1,
        "(B) more",
        "(B)\n",
        Err((
            Code::WrongState,
            "the text would start with a stamp-like word; reword it first",
        )),
    ),
    (
        "own date word then text",
        "2026-12-01\n",
        1,
        "2026-12-01 foo",
        "2026-12-01\n",
        Err((
            Code::WrongState,
            "the text would start with a stamp-like word; reword it first",
        )),
    ),
    (
        "own done mark and date then text",
        "x 2026-01-01\n",
        1,
        "x 2026-01-01 more",
        "x 2026-01-01\n",
        Err((
            Code::WrongState,
            "the text would start with a stamp-like word; reword it first",
        )),
    ),
    (
        "a priority typed before an equal word",
        "(B)\n",
        1,
        "(B) (B)",
        "(B) (B)\n",
        Ok(&[]),
    ),
    (
        "a done mark typed before tags alone",
        "foo\n",
        1,
        "x +a",
        "foo\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "priority alone over a priority line",
        "(A) foo\n",
        1,
        "(A) ",
        "(A) foo\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "a tag alone over a tagged line",
        "foo +a\n",
        1,
        "+a",
        "foo +a\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "nothing left after the dates",
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01\n",
        1,
        "(A) 2026-09-20 ",
        "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "a lone space after the date",
        "2026-09-20 Buy\n",
        1,
        "2026-09-20  ",
        "2026-09-20 Buy\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "only tags left",
        "Buy +home\n",
        1,
        " +home",
        "Buy +home\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "an owner alone over a line of tags, the owner ended by a human",
        "+home started:2026-09-20T0800Z owner:agent2\n",
        1,
        "owner:agent2",
        "+home started:2026-09-20T0800Z owner:agent2\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "a line of tags alone stays editable",
        "+home\n",
        1,
        "+home @shop",
        "+home @shop\n",
        Ok(&[]),
    ),
    (
        "claim",
        "Buy\n",
        1,
        "Buy started:2026-09-29T0900Z owner:agent1",
        "Buy started:2026-09-29T0900Z owner:agent1\n",
        Ok(&[]),
    ),
    (
        "on a cycle the edit would close, and blocked",
        "A id:a\nB dep:a\n",
        2,
        "B id:x dep:a dep:x started:2026-09-29T0900Z",
        "A id:a\nB dep:a\n",
        Err((Code::Cycle, "2 → 2 would be a dependency cycle")),
    ),
    (
        "started removed takes owner",
        "A started:2026-09-29T0800Z owner:agent1\n",
        1,
        "A",
        "A\n",
        Ok(&["1 was claimed by agent1"]),
    ),
    (
        "started removed from a done line, whose owner held off a date word",
        "x owner:agent1 started:2026-09-29T0800Z 2026-01-01 A\n",
        1,
        "x owner:agent1 2026-01-01 A",
        "x owner:agent1 started:2026-09-29T0800Z 2026-01-01 A\n",
        Err((
            Code::WrongState,
            "the text would start with a stamp-like word; reword it first",
        )),
    ),
    (
        "nothing left after the owner strip",
        "A started:2026-09-29T0800Z owner:agent1\n",
        1,
        "owner:agent1",
        "A started:2026-09-29T0800Z owner:agent1\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "done priority",
        "x 2026-09-28 Fix pri:B\n",
        1,
        "x 2026-09-28 Fix pri:A",
        "x 2026-09-28 Fix pri:B\n",
        Err((Code::WrongState, "")),
    ),
    (
        "a dep naming no task",
        "Buy\n",
        1,
        "Buy dep:nope",
        "Buy\n",
        Err((Code::NoTask, "")),
    ),
    (
        "a dep that was there is kept",
        "Buy dep:nope\n",
        1,
        "Buy milk dep:nope",
        "Buy milk dep:nope\n",
        Ok(&[]),
    ),
    (
        "a pri tag",
        "Buy\n",
        1,
        "Buy pri:A",
        "Buy\n",
        Err((Code::WrongState, "use lsty pri 1 A")),
    ),
    (
        "a line break",
        "Buy\n",
        1,
        "Buy\nmilk",
        "Buy\n",
        Err((Code::InvalidValue, "")),
    ),
    (
        "a break the line has stays",
        "Call me\u{2028}id:abcd\n",
        1,
        "Ring me\u{2028}id:abcd",
        "Ring me\u{2028}id:abcd\n",
        Ok(&[]),
    ),
    (
        "a carriage return at the end is not written",
        "x a\rb\n",
        1,
        "x ab\r",
        "x ab\n",
        Ok(&[]),
    ),
    (
        "a break the line has is no text on its own",
        "Call a\u{2028}b\n",
        1,
        "\u{2028}",
        "Call a\u{2028}b\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "a unicode space and a tag are a tag alone",
        "Call\n",
        1,
        "\u{a0} +p",
        "Call\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "tags alone over a unicode space",
        "\u{a0}\n",
        1,
        "\u{a0} +p",
        "\u{a0}\n",
        Err((Code::WrongState, "use dd to delete")),
    ),
    (
        "a space in front keeps a priority-like word text",
        " (A)\n",
        1,
        " (A) +q",
        " (A) +q\n",
        Ok(&[]),
    ),
    (
        "a priority-like word typed after a space is text",
        "+p\n",
        1,
        " (A) +p",
        " (A) +p\n",
        Ok(&[]),
    ),
];

/// A refused write gives no line an id to be found by: every task it
/// refers to has, on its line of `file`, the id it is read by, or none.
fn refs_read(name: &str, err: &Error, file: &str) {
    for field in ["blockers", "path"] {
        let Some(Field::Refs(refs)) = err.field(field) else {
            continue;
        };
        for r in refs {
            assert_eq!(r.source, Source::Todo, "{name} {r:?}");
            let line = file.lines().nth(r.nr.index());
            let line = line.unwrap_or_else(|| panic!("{name}: {r:?} past"));
            let line = crate::todotxt::Line::parse(line.as_bytes());
            let id = line.tags().id.map(String::from_utf8_lossy);
            assert_eq!(id.as_deref(), r.id.as_deref(), "{name} {r:?}");
        }
    }
}

fn check(dir: &Dir, row: &Row, got: crate::errs::Result<Outcome>) {
    let (name, _, _, _, file, want) = row;
    match (got, want) {
        (Ok(outcome), Ok(said)) => {
            let messages: Vec<String> = outcome
                .messages()
                .iter()
                .map(|m| String::from_utf8_lossy(m).into_owned())
                .collect();
            for line in *said {
                assert!(
                    messages.iter().any(|m| m == line),
                    "{name}: {messages:?} lack {line:?}"
                );
            }
        }
        (Err(err), Err((code, hint))) => {
            let (got, _, got_hint) = parts(&err);
            assert_eq!(got, *code, "{name}: {}", err.message());
            // a loop is named: its hint is held by the other writes
            let looped = got == Code::Cycle;
            let told = if looped { err.message() } else { got_hint };
            assert!(hint.is_empty() || told == *hint, "{name}: {told}");
            if *hint == "use dd to delete" {
                assert_eq!(err.message(), "empty task", "{name}");
            }
            refs_read(name, &err, file);
        }
        (Ok(_), Err((code, _))) => panic!("{name}: wanted {code:?}"),
        (Err(err), Ok(_)) => panic!("{name}: {}", err.message()),
    }
    assert_eq!(dir.todo(), *file, "{name}");
}

#[test]
fn a_typed_line_is_written_with_warnings() {
    for row in ROWS {
        let (_, todo, nr, draft, _, _) = row;
        let dir = folder(todo, None);
        let at = Nr::new(*nr).unwrap();
        let got = typed(&dir, at, draft.as_bytes(), &[]);
        check(&dir, row, got);
    }
}

#[test]
fn an_edit_keeps_the_record_for_undo() {
    let dir = folder(format!("{E}\n"), None);
    let at = Nr::new(1).unwrap();
    let draft = format!("{E} more");
    let out = typed(&dir, at, draft.as_bytes(), &[]).unwrap();
    assert!(out.undo().is_some());
}

#[test]
fn a_quoted_word_spelled_like_a_typed_tag_does_not_hold_it() {
    let (out, warns) = soft("x due:tomorrow", "`y due:tomorrow z`");
    assert_eq!(out, "x due:2026-09-30");
    assert_eq!(warns, None);
}

#[test]
fn a_new_task_with_a_bad_date_is_refused_otherwise() {
    let dir = folder("", None);
    let params = AddParams {
        texts: vec!["Buy due:soon".to_owned()],
        date: Toggle::Off,
        ..AddParams::default()
    };
    assert_eq!(
        add(&dir.env(), &params).unwrap_err().code(),
        Code::InvalidValue
    );
}

fn day() -> crate::dates::Date {
    crate::dates::Date::new(2026, 9, 29).unwrap()
}

/// The text after the fuzzy dates are written out, and the warning.
fn soft(text: &str, old: &str) -> (String, Option<String>) {
    let old = crate::todotxt::Line::parse(old);
    let (out, warning) = super::soft_tags(text.as_bytes(), &old, day());
    (String::from_utf8(out).unwrap(), warning.map(said))
}

/// What `of` says after the name of its task.
fn said(of: Of) -> String {
    let name = Name::new(String::new(), Source::Todo, None);
    String::from_utf8(name.of(of).cli()).unwrap()
}

#[test]
fn typed_dates_are_written_out_and_bad_ones_are_kept_with_a_warning() {
    type Row = (
        &'static str,
        &'static str,
        &'static str,
        Option<&'static str>,
    );
    let rows: [Row; 15] = [
        ("x due:tomorrow", "x", "x due:2026-09-30", None),
        ("x t:+3d y", "x", "x t:2026-10-02 y", None),
        (
            "x due:zzz",
            "x",
            "x due:zzz",
            Some(" has due:zzz, which is not a date"),
        ),
        (
            "due:tomorrow due:zzz x",
            "x",
            "due:2026-09-30 due:zzz x",
            Some(" has due:zzz, which is not a date"),
        ),
        ("x due:tomorrow", "x due:tomorrow", "x due:tomorrow", None),
        ("x due:zzz", "x due:zzz", "x due:zzz", None),
        ("x foo:tomorrow", "x", "x foo:tomorrow", None),
        (
            "x t:zzz",
            "x",
            "x t:zzz",
            Some(" has t:zzz, which is not a date"),
        ),
        (
            "x rec:zz",
            "x",
            "x rec:zz",
            Some(" has rec:zz, which is not valid"),
        ),
        (
            "x due:zzz t:+1d t:yy",
            "x",
            "x due:zzz t:2026-09-30 t:yy",
            Some(" has due:zzz, t:yy, which are not dates"),
        ),
        (
            "x rec:zz due:zzz",
            "x",
            "x rec:zz due:zzz",
            Some(" has rec:zz, due:zzz, which are not valid"),
        ),
        ("x rec:+1w", "x", "x rec:+1w", None),
        ("x rec:1d", "x", "x rec:1d", None),
        ("x pri:zzz", "x", "x pri:zzz", None),
        ("x foo:zzz", "x", "x foo:zzz", None),
    ];
    for (text, old, want, warning) in rows {
        let (out, got) = soft(text, old);
        assert_eq!(out, want, "{text}");
        assert_eq!(got.as_deref(), warning, "{text}");
    }
}

/// The typed text, the line before, and the warning.
type Repeat = (&'static str, &'static str, Option<&'static str>);

const REPEATS: &[Repeat] = &[
    (
        "a due:1 due:2",
        "a",
        Some(" already has due:1; the first one counts"),
    ),
    ("a due:1", "a", None),
    (
        "a due:2 due:1",
        "a due:1 due:2",
        Some(" already has due:1; due:2 comes first and counts"),
    ),
    (
        "a due:1 due:2",
        "a due:1",
        Some(" already has due:1; the first one counts"),
    ),
    ("a due:1 due:2", "a due:1 due:2", None),
    (
        "a due:2 due:1",
        "a due:1 due:2 due:1",
        Some(" already has due:1; due:2 comes first and counts"),
    ),
    (
        "a due:1 due:2 due:3",
        "a due:1 due:2",
        Some(" already has due:1; the first one counts"),
    ),
    ("a foo:1 foo:2", "a", None),
    ("a foo:1 foo:3", "a foo:1 foo:2", None),
    (
        "a due:1 due:3",
        "a due:1 due:2",
        Some(" already has due:1; the first one counts"),
    ),
    (
        "a due:1 due:4 due:3",
        "a due:1 due:2 due:3",
        Some(" already has due:1; the first one counts"),
    ),
    (
        "a due:1 due:1",
        "a due:1 due:2",
        Some(" already has due:1; the first one counts"),
    ),
    (
        "a due:1 due:2 due:2",
        "a due:1 due:3 due:2",
        Some(" already has due:1; the first one counts"),
    ),
    (
        "a due:1 due:1 t:1",
        "a t:1 due:1",
        Some(" already has due:1; the first one counts"),
    ),
    ("a due:1 due:3 due:2", "a due:1 due:2 due:3", None),
    ("a due:1 due:2 due:3", "a due:1 due:3 due:2", None),
    ("a due:1 due:3", "a due:1 due:2 due:3", None),
    (
        "a class:b due:1 due:2 due:2",
        "a due:1 due:2",
        Some(" already has due:1; the first one counts"),
    ),
    ("a due:2", "a due:1 due:2", None),
    ("a due:2 due:3", "a due:1 due:2 due:3", None),
    (
        "a due:1 due:3 t:1 t:3",
        "a due:1 due:2 t:1 t:2",
        Some(" already has due:1, t:1; the first one counts"),
    ),
    (
        "a pri:A t:1 t:2",
        "a",
        Some(" already has t:1; the first one counts"),
    ),
    (
        "a owner:a1 owner:a2",
        "a owner:a1",
        Some(" already has owner:a1; the first one counts"),
    ),
    (
        "a owner:bob owner:a1",
        "a owner:a1",
        Some(" already has owner:a1; owner:bob comes first and counts"),
    ),
    (
        "a x:0 owner:bob due:1 owner:a1 due:2 x:1",
        "a owner:a1 due:1 x:1",
        Some(" already has owner:a1, due:1; owner:bob comes first and counts"),
    ),
    (
        "a started:1 ended:1 started:2 ended:2",
        "a",
        Some(" already has started:1, ended:1; the first one counts"),
    ),
    (
        "a wontdo:false wontdo:true",
        "a",
        Some(" already has wontdo:false; the first one counts"),
    ),
    // The list keys count every value; a time is no key.
    (
        "a dep:x dep:y dep:x file:p file:q 10:30 10:45 2:1 2:3",
        "a",
        None,
    ),
    (
        "a class:b due:1 dep:x class:c dep:x due:2 Class:d 1:2 1:3",
        "a",
        Some(" already has due:1; the first one counts"),
    ),
];

#[test]
fn a_key_typed_twice_is_warned_about_once_for_the_first_value() {
    for &(typed, old, want) in REPEATS {
        let old = crate::todotxt::Line::parse(old);
        let got = crate::ops::rules::repeated_keys(
            &old,
            &crate::todotxt::Line::parse(typed),
        );
        let got = (!got.is_empty()).then(|| said(Of::FirstCounts(got)));
        assert_eq!(got.as_deref(), want, "{typed}");
    }
}

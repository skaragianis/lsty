use super::{
    Actor, AddParams, IdChoice, Outcome, Place, Seen, Target, Toggle, add,
    test_util::{Sequence, folder, parts, said, snapshot, strings},
};
use crate::{
    discover::FileState,
    errs::{Code, Error, Field, Lsty, Source},
    todotxt::{Id, Priority},
};

/// What a case changes in the setup.
#[derive(Clone, Copy)]
struct Setup {
    agent: &'static str,
    include_creation: Option<bool>,
    default_priority: Option<char>,
}

fn run_with(
    todo: &str,
    setup: Setup,
    params: &AddParams,
) -> (String, Result<Outcome, Error>) {
    let mut dir = folder(todo, Some("x 2026-09-01 Old\n"));
    if let Some(on) = setup.include_creation {
        dir.config.include_creation = on;
    }
    dir.config.default_priority =
        setup.default_priority.and_then(|c| Priority::new(c as u8));
    let ids = Sequence::letters();
    let mut env = dir.env();
    env.ids = &ids;
    env.actor = Actor::named(setup.agent).expect("actor");
    let result = add(&env, params);
    (dir.todo(), result)
}

fn texts(texts: &[&str]) -> AddParams {
    AddParams {
        texts: strings(texts),
        ..AddParams::default()
    }
}

fn after(target: Target, texts_: &[&str]) -> AddParams {
    AddParams {
        place: Place::After(target),
        ..texts(texts_)
    }
}

fn before(nr: i64, texts_: &[&str]) -> AddParams {
    AddParams {
        place: Place::Before(Target::todo(nr)),
        ..texts(texts_)
    }
}

fn chosen(id: &str, t: &[&str]) -> AddParams {
    AddParams {
        id: IdChoice::Chosen(Id::new(id).expect("an id")),
        ..texts(t)
    }
}

fn random(t: &[&str]) -> AddParams {
    AddParams {
        id: IdChoice::Random,
        ..texts(t)
    }
}

fn with_date(date: bool, t: &[&str]) -> AddParams {
    AddParams {
        date: if date { Toggle::On } else { Toggle::Off },
        ..texts(t)
    }
}

fn with_pri(pri: Option<Priority>, t: &[&str]) -> AddParams {
    AddParams { pri, ..texts(t) }
}

fn top(t: &[&str]) -> AddParams {
    AddParams {
        place: Place::Top,
        ..texts(t)
    }
}

/// Todo file, setup, params, file after, messages, renumbered.
type Row = (
    &'static str,
    Setup,
    fn() -> AddParams,
    &'static str,
    &'static [&'static str],
    bool,
);

const NONE: Setup = Setup {
    agent: "",
    include_creation: None,
    default_priority: None,
};
const AGENT: Setup = Setup {
    agent: "agent1",
    ..NONE
};
const PRI_C: Setup = Setup {
    default_priority: Some('C'),
    ..NONE
};
const NO_CREATION: Setup = Setup {
    include_creation: Some(false),
    ..NONE
};

macro_rules! row {
    (
        $todo:expr, $setup:expr, $p:expr, $want:expr, $msgs:expr, $renum:expr
    ) => {
        (
            $todo,
            $setup,
            (|| $p) as fn() -> AddParams,
            $want,
            &$msgs,
            $renum,
        )
    };
}

#[rustfmt::skip]
const ADDED: &[Row] = &[
    row!(
        "A\n",
        NONE,
        texts(&["Buy milk"]),
        "A\n2026-09-29 Buy milk id:aaaa\n",
        ["2 added as id:aaaa: Buy milk"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["(a) Call client +work"]),
        "(A) 2026-09-29 Call client +work id:aaaa\n",
        ["1 added as id:aaaa: Call client"],
        false
    ),
    row!(
        "",
        NONE,
        with_date(false, &["Buy"]),
        "Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        NO_CREATION,
        with_date(true, &["Buy"]),
        "2026-09-29 Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        PRI_C,
        texts(&["Buy"]),
        "(C) 2026-09-29 Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        PRI_C,
        texts(&["(A) Buy"]),
        "(A) 2026-09-29 Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        PRI_C,
        with_pri(Priority::new(b'B'), &["Buy"]),
        "(B) 2026-09-29 Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        NONE,
        with_pri(Priority::new(b'B'), &["(B) Buy"]),
        "(B) 2026-09-29 Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["xylophone lesson"]),
        "2026-09-29 xylophone lesson id:aaaa\n",
        ["1 added as id:aaaa: xylophone lesson"],
        false
    ),
    row!(
        "",
        NONE,
        with_date(false, &["Dentist 2026-01-01"]),
        "Dentist 2026-01-01 id:aaaa\n",
        ["1 added as id:aaaa: Dentist 2026-01-01"],
        false
    ),
    row!(
        "",
        NONE,
        with_date(false, &["2026-02-30 Dentist"]),
        "2026-02-30 Dentist id:aaaa\n",
        ["1 added as id:aaaa: 2026-02-30 Dentist"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["2026-01-01 Dentist"]),
        "2026-01-01 Dentist id:aaaa\n",
        ["1 added as id:aaaa: Dentist"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["(A) 2026-01-01 Dentist"]),
        "(A) 2026-01-01 Dentist id:aaaa\n",
        ["1 added as id:aaaa: Dentist"],
        false
    ),
    row!(
        "",
        NONE,
        with_date(false, &["2026-01-01 Dentist"]),
        "2026-01-01 Dentist id:aaaa\n",
        ["1 added as id:aaaa: Dentist"],
        false
    ),
    row!(
        "",
        NONE,
        with_date(false, &["(A) 2026-01-01 Dentist"]),
        "(A) 2026-01-01 Dentist id:aaaa\n",
        ["1 added as id:aaaa: Dentist"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["Dentist 2026-01-01"]),
        "2026-09-29 Dentist 2026-01-01 id:aaaa\n",
        ["1 added as id:aaaa: Dentist 2026-01-01"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["Pay rent due:fri t:+2d"]),
        "2026-09-29 Pay rent due:2026-10-02 t:2026-10-01 id:aaaa\n",
        ["1 added as id:aaaa: Pay rent"],
        false
    ),
    row!(
        "",
        AGENT,
        texts(&["Buy"]),
        "2026-09-29 Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        NONE,
        random(&["Buy"]),
        "2026-09-29 Buy id:aaaa\n",
        ["1 added as id:aaaa: Buy"],
        false
    ),
    row!(
        "",
        NONE,
        chosen("parser", &["Write parser"]),
        "2026-09-29 Write parser id:parser\n",
        ["1 added as id:parser: Write parser"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["Write parser id:parser +spec01"]),
        "2026-09-29 Write parser id:parser +spec01\n",
        ["1 added as id:parser: Write parser"],
        false
    ),
    row!(
        "",
        NONE,
        chosen("parser", &["Write id:parser"]),
        "2026-09-29 Write id:parser\n",
        ["1 added as id:parser: Write"],
        false
    ), // same id typed and chosen
    row!(
        "",
        NONE,
        texts(&["X started:2026-09-29T0900Z owner:agent1"]),
        "2026-09-29 X started:2026-09-29T0900Z owner:agent1 id:aaaa\n",
        ["1 added as id:aaaa: X"],
        false
    ),
    row!(
        "A id:zz\n",
        NONE,
        texts(&["B dep:zz"]),
        "A id:zz\n2026-09-29 B dep:zz id:aaaa\n",
        ["2 added as id:aaaa: B"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["B due:fri due:soon"]),
        "2026-09-29 B due:2026-10-02 due:soon id:aaaa\n",
        [
            "1 added as id:aaaa: B",
            "1 already has due:2026-10-02; the first one counts"
        ],
        false
    ), // single-valued key twice
    row!(
        "",
        NONE,
        texts(&["B rec:1w rec:1x"]),
        "2026-09-29 B rec:1w rec:1x id:aaaa\n",
        [
            "1 added as id:aaaa: B",
            "1 already has rec:1w; the first one counts"
        ],
        false
    ), // later rec as typed
    row!(
        "",
        NONE,
        texts(&["Meet 10:30 or 10:45 class:a class:b"]),
        "2026-09-29 Meet 10:30 or 10:45 class:a class:b id:aaaa\n",
        [
            "1 added as id:aaaa: Meet 10:30 or 10:45",
            "1 already has class:a; the first one counts"
        ],
        false
    ), // a time is text; an unknown key twice
    row!(
        "A\nB\n",
        NONE,
        top(&["N"]),
        "2026-09-29 N id:aaaa\nA\nB\n",
        ["1 added as id:aaaa: N"],
        true
    ),
    row!(
        "A\nB\nC\n",
        NONE,
        after(Target::todo(1), &["N"]),
        "A\n2026-09-29 N id:aaaa\nB\nC\n",
        ["2 added as id:aaaa: N"],
        true
    ),
    row!(
        "A\nB\n",
        NONE,
        after(Target::todo(2), &["N"]),
        "A\nB\n2026-09-29 N id:aaaa\n",
        ["3 added as id:aaaa: N"],
        false
    ),
    row!(
        "A\nB\n",
        NONE,
        before(1, &["N"]),
        "2026-09-29 N id:aaaa\nA\nB\n",
        ["1 added as id:aaaa: N"],
        true
    ),
    row!(
        "A\nB\n",
        NONE,
        before(2, &["N"]),
        "A\n2026-09-29 N id:aaaa\nB\n",
        ["2 added as id:aaaa: N"],
        true
    ),
    row!(
        "A\n\n\n",
        NONE,
        texts(&["N"]),
        "A\n\n\n2026-09-29 N id:aaaa\n",
        ["4 added as id:aaaa: N"],
        false
    ),
    row!(
        "A\nB",
        NONE,
        texts(&["N"]),
        "A\nB\n2026-09-29 N id:aaaa\n",
        ["3 added as id:aaaa: N"],
        false
    ), // an add ends the file with a newline
    row!(
        "",
        NONE,
        texts(&["L1", "L2"]),
        "2026-09-29 L1 id:aaaa\n2026-09-29 L2 id:bbbb\n",
        ["1 added as id:aaaa: L1", "2 added as id:bbbb: L2"],
        false
    ),
    row!(
        "",
        NONE,
        random(&["L1", "L2"]),
        "2026-09-29 L1 id:aaaa\n2026-09-29 L2 id:bbbb\n",
        ["1 added as id:aaaa: L1", "2 added as id:bbbb: L2"],
        false
    ),
    row!(
        "",
        NONE,
        random(&["L1", "L2 id:aaaa"]),
        "2026-09-29 L1 id:bbbb\n2026-09-29 L2 id:aaaa\n",
        ["1 added as id:bbbb: L1", "2 added as id:aaaa: L2"],
        false
    ), // later typed id
    row!(
        "A\nB\n",
        NONE,
        after(Target::todo(1), &["L1", "L2"]),
        "A\n2026-09-29 L1 id:aaaa\n2026-09-29 L2 id:bbbb\nB\n",
        ["2 added as id:aaaa: L1", "3 added as id:bbbb: L2"],
        true
    ),
    row!(
        "",
        NONE,
        with_date(false, &["(A)  2026-01-01 Dentist"]),
        "(A) 2026-01-01 Dentist id:aaaa\n",
        ["1 added as id:aaaa: Dentist"],
        false
    ), // two spaces
    row!(
        "",
        NONE,
        with_date(false, &[" \t2026-01-01 Dentist"]),
        "2026-01-01 Dentist id:aaaa\n",
        ["1 added as id:aaaa: Dentist"],
        false
    ), // leading blanks are trimmed
    row!(
        "",
        NONE,
        texts(&["(A) x 2026-01-02 2026-01-01 X"]),
        "(A) 2026-09-29 x 2026-01-02 2026-01-01 X id:aaaa\n",
        ["1 added as id:aaaa: x 2026-01-02 2026-01-01 X"],
        false
    ),
    row!(
        "",
        NONE,
        texts(&["(A) (B) 2026-01-01 X"]),
        "(A) 2026-09-29 (B) 2026-01-01 X id:aaaa\n",
        ["1 added as id:aaaa: (B) 2026-01-01 X"],
        false
    ),
];

#[test]
fn adds_lines() {
    for (todo, setup, params, want, msgs, renumbered) in ADDED {
        let (file, result) = run_with(todo, *setup, &params());
        let label = format!("{want:?}");
        let out = result.unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(file, *want);
        assert_eq!(out.messages(), said(msgs), "{label}");
        assert_eq!(out.renumbered(), *renumbered, "{label}");
        assert!(out.before().is_empty(), "{label}");
    }
}

#[test]
fn adds_after_an_id() {
    let target = super::parse_one("add", "id:k3f9").unwrap();
    let params = after(target, &["N"]);
    let (file, result) = run_with("A id:k3f9\nB\n", NONE, &params);
    assert!(result.unwrap().renumbered());
    assert_eq!(file, "A id:k3f9\n2026-09-29 N id:aaaa\nB\n");
}

#[test]
fn reports_the_new_task_numbers() {
    let (_, result) = run_with("A\nB\n", NONE, &top(&["N"]));
    let out = result.unwrap();
    let nrs: Vec<u32> = out.tasks_after().map(|i| i.nr().get()).collect();
    assert_eq!(nrs, [1]);
}

/// Todo file, setup, params, code, hint, `field`.
type Refusal = (
    &'static str,
    Setup,
    fn() -> AddParams,
    Code,
    &'static str,
    &'static str,
);

macro_rules! refusal {
    (
        $todo:expr, $setup:expr, $p:expr, $code:expr, $hint:expr, $field:expr
    ) => {
        (
            $todo,
            $setup,
            (|| $p) as fn() -> AddParams,
            $code,
            $hint,
            $field,
        )
    };
}

const PRI_HINT_B: &str = "give the priority first, as (B)";
const DONE_HINT: &str = "add it, then use lsty do";
const ID_HINT: &str =
    "leave the id out; read it back with --print-id or --json";

fn done_anchor() -> AddParams {
    after(Target::at(Source::Done, 1), &["N"])
}

#[rustfmt::skip]
const REFUSED: &[Refusal] = &[
    refusal!(
        "",
        NONE,
        with_pri(Priority::new(b'B'), &["(A) Buy"]),
        Code::Usage,
        "",
        ""
    ),
    refusal!(
        "",
        NONE,
        texts(&["x Buy"]),
        Code::InvalidValue,
        DONE_HINT,
        "text"
    ),
    refusal!(
        "",
        NONE,
        texts(&["x 2026-09-29 Buy"]),
        Code::InvalidValue,
        DONE_HINT,
        "text"
    ),
    refusal!("", NONE, texts(&[""]), Code::Usage, "", ""),
    refusal!("", NONE, texts(&["   "]), Code::Usage, "", ""),
    refusal!(
        "",
        NONE,
        texts(&["a\nb"]),
        Code::InvalidValue,
        "use lsty addm for several tasks",
        "text"
    ),
    refusal!(
        "",
        NONE,
        texts(&["a\rb"]),
        Code::InvalidValue,
        "use lsty addm for several tasks",
        "text"
    ),
    refusal!(
        "",
        NONE,
        texts(&["a\u{2028}b"]),
        Code::InvalidValue,
        "use lsty addm for several tasks",
        "text"
    ),
    refusal!(
        "",
        NONE,
        texts(&["Pay due:soon"]),
        Code::InvalidValue,
        "",
        "due"
    ),
    refusal!(
        "",
        NONE,
        texts(&["Pay t:soon"]),
        Code::InvalidValue,
        "",
        "t"
    ),
    refusal!(
        "",
        NONE,
        texts(&["Pay rec:1x"]),
        Code::InvalidValue,
        "",
        "rec"
    ),
    refusal!("", NONE, chosen("a", &["X id:b"]), Code::Usage, "", ""),
    refusal!("", AGENT, texts(&["Write id:parser"]), Code::InvalidValue, ID_HINT, "id"),
    refusal!("", AGENT, texts(&["L1", "L2 id:aaaa"]), Code::InvalidValue, ID_HINT, "id"),
    refusal!("", AGENT, chosen("parser", &["Write"]), Code::InvalidValue, ID_HINT, "id"),
    refusal!(
        "A id:parser\n",
        NONE,
        chosen("parser", &["B"]),
        Code::IdTaken,
        "",
        ""
    ),
    refusal!(
        "",
        NONE,
        texts(&["B id:a,b"]),
        Code::InvalidValue,
        "",
        "id"
    ),
    refusal!(
        "",
        AGENT,
        texts(&["X started:2026-09-29T0900Z"]),
        Code::WrongState,
        "use lsty start",
        ""
    ),
    refusal!(
        "",
        AGENT,
        texts(&["X ended:2026-09-29T0900Z"]),
        Code::WrongState,
        "ended: is written by lsty do",
        ""
    ),
    refusal!(
        "",
        AGENT,
        texts(&["X owner:agent1"]),
        Code::WrongState,
        "use lsty start",
        ""
    ),
    refusal!(
        "A\n",
        NONE,
        after(Target::todo(9), &["N id:Bad!"]),
        Code::NoTask,
        "",
        ""
    ),
    refusal!(
        "A\n\nB\n",
        NONE,
        after(Target::todo(2), &["N"]),
        Code::NoTask,
        "",
        ""
    ),
    refusal!(
        "A\n",
        NONE,
        done_anchor(),
        Code::WrongState,
        "use lsty reopen done:1 first",
        ""
    ),
    refusal!(
        "",
        NONE,
        texts(&["L1", "x L2"]),
        Code::InvalidValue,
        DONE_HINT,
        "text"
    ),
    refusal!(
        "",
        NONE,
        texts(&["X id:Bad! id:b"]),
        Code::WrongState,
        "a task has one id",
        ""
    ), // two ids, before one that is not an id
    refusal!("", NONE, texts(&["B dep:nope"]), Code::NoTask, "", ""),
    refusal!("", NONE, texts(&["B pri:B"]), Code::WrongState, PRI_HINT_B, ""),
    refusal!("", NONE, texts(&["A id:k1", "B dep:nope"]), Code::NoTask, "", ""),
    refusal!("", NONE, texts(&["A id:k1", "B pri:C"]), Code::WrongState, "give the priority first, as (C)", ""),
    refusal!("", NONE, AddParams::default(), Code::Usage, "", ""), // no texts
];

#[test]
fn refuses_and_writes_nothing() {
    for (todo, setup, params, code, hint, field_name) in REFUSED {
        let (file, result) = run_with(todo, *setup, &params());
        let label = format!("{todo:?} {code:?} {hint}");
        let Err(err) = result else {
            panic!("{label}: accepted");
        };
        assert_eq!(err.code(), *code, "{label}: {}", err.message());
        assert_eq!(err.hint(&Lsty::CLI).unwrap_or_default(), *hint, "{label}");
        if !field_name.is_empty() {
            assert_eq!(err.text("field"), Some(*field_name), "{label}");
        }
        assert_eq!(file, *todo, "{label}");
    }
}

#[test]
fn an_id_that_cannot_be_appended_is_refused() {
    // The id would turn the only word of the task found into a date or a
    // done mark; the stamp typed in front leaves that word as the text.
    for (word, text) in
        [("2026-01-01", "2026-01-01 2026-01-01"), ("x", "(A) x")]
    {
        let params = AddParams {
            date: Toggle::Off,
            if_absent: true,
            ..chosen("k", &[text])
        };
        let (file, result) = run_with(&format!("{word}\n"), NONE, &params);
        let err = result.unwrap_err();
        let (code, message, hint) = parts(&err);
        assert_eq!(code, Code::InvalidValue, "{word}");
        assert_eq!(message, format!("can't give {word} the id:k"));
        assert_eq!(
            hint,
            "the text is only a prefix-like word; reword it first"
        );
        assert_eq!(err.text("field"), Some("id"));
        assert_eq!(file, format!("{word}\n"), "{word}");
    }
}

#[test]
fn a_text_of_stamps_or_tags_alone_is_refused() {
    for word in [
        "2026-01-01",
        "x",
        "(A)",
        "(a) 2026-01-01",
        "+a",
        "(a) +a @b",
        "k:1",
        "+p \u{a0} +q",
        "(A) 2026-01-01 +p \u{a0} +q",
    ] {
        for setup in [NONE, AGENT] {
            for date in [false, true] {
                let params = with_date(date, &[word]);
                let (file, result) = run_with("", setup, &params);
                let err = result.unwrap_err();
                let want = (Code::Usage, "add needs text", "");
                assert_eq!(parts(&err), want, "{word}");
                assert_eq!(file, "", "{word}");
            }
        }
    }
}

#[test]
fn a_taken_id_names_its_holder() {
    let (_, result) =
        run_with("A id:parser\n", NONE, &chosen("parser", &["B"]));
    let err = result.unwrap_err();
    let Some(Field::Ref(holder)) = err.field("holder") else {
        panic!("holder is not a reference");
    };
    assert_eq!((holder.nr.get(), holder.source), (1, Source::Todo));
}

/// The blockers of a refused new task, by their lines as read: above
/// them, it moves none.
#[test]
fn a_blocked_task_cannot_start() {
    let params = texts(&["B dep:a started:2026-09-29T0900Z"]);
    let top = AddParams {
        place: Place::Top,
        ..params.clone()
    };
    for (todo, params, nr) in
        [("A id:a\n", params, 1), ("T\nA id:a\n", top, 2)]
    {
        let (file, result) = run_with(todo, NONE, &params);
        let err = result.unwrap_err();
        assert_eq!(err.code(), Code::Blocked);
        let Some(Field::Refs(blockers)) = err.field("blockers") else {
            panic!("blockers are not references");
        };
        let nrs: Vec<_> = blockers.iter().map(|b| b.nr.get()).collect();
        assert_eq!(nrs, [nr], "{todo:?}");
        assert_eq!(file, todo);
    }
}

#[test]
fn creates_the_file() {
    let mut dir = folder("", None);
    std::fs::remove_file(&dir.found.todo).unwrap();
    dir.found.state = FileState::Missing;
    let mut env = dir.env();
    let params = texts(&["N"]);
    assert_eq!(add(&env, &params).unwrap_err().code(), Code::NoFile);
    env.create = true;
    let out = add(&env, &params).unwrap();
    assert_eq!(dir.plain_todo(), "2026-09-29 N\n");
    assert_eq!(out.after().found().state, FileState::Exists);
}

#[test]
fn a_bad_text_late_in_the_list_adds_nothing() {
    let (file, result) = run_with("A\n", NONE, &texts(&["L1", "x L2"]));
    assert!(result.is_err());
    assert_eq!(file, "A\n");
}

#[test]
fn two_texts_are_one_write() {
    let (_, result) = run_with("", NONE, &texts(&["L1", "L2"]));
    let out = result.unwrap();
    let undo = out.undo().unwrap();
    assert_eq!(undo.files.len(), 1);
    assert_eq!(undo.files[0].source, Source::Todo);
    assert_eq!(undo.files[0].changes.len(), 2);
}

#[test]
fn several_random_ids_in_one_write_are_distinct() {
    let dir = folder("A id:bbbb\n", Some("x 2026-09-01 Z id:aaaa\n"));
    let ids = Sequence::list(["aaaa", "bbbb", "cccc", "cccc", "dddd"]);
    let mut env = dir.env();
    env.ids = &ids;
    add(&env, &random(&["L1", "L2"])).unwrap();
    assert_eq!(
        dir.todo(),
        "A id:bbbb\n2026-09-29 L1 id:cccc\n2026-09-29 L2 id:dddd\n"
    );
}

#[test]
fn a_random_id_skips_a_chosen_one_typed_in_the_same_write() {
    let dir = folder("A\n", None);
    let ids = Sequence::list(["aaaa", "bbbb"]);
    let mut env = dir.env();
    env.ids = &ids;
    add(&env, &random(&["L1", "L2 id:aaaa"])).unwrap();
    assert_eq!(
        dir.todo(),
        "A\n2026-09-29 L1 id:bbbb\n2026-09-29 L2 id:aaaa\n"
    );
}

fn blocking(target: Target, t: &str) -> AddParams {
    AddParams {
        blocks: Some(target),
        ..texts(&[t])
    }
}

#[test]
fn a_task_that_blocks_gives_itself_an_id_and_a_dep_to_the_other() {
    let (file, result) =
        run_with("A\nB\n", NONE, &blocking(Target::todo(2), "N"));
    assert_eq!(file, "A\nB dep:aaaa\n2026-09-29 N id:aaaa\n");
    let undo = result.unwrap().undo().unwrap().clone();
    assert_eq!(undo.files.len(), 1);
    assert_eq!(undo.files[0].changes.len(), 2);
}

#[test]
fn a_task_that_blocks_keeps_the_id_it_has() {
    let params = AddParams {
        place: Place::Before(Target::todo(2)),
        ..blocking(Target::todo(2), "N id:zzzz")
    };
    let (file, _) = run_with("A\nB\n", NONE, &params);
    assert_eq!(file, "A\n2026-09-29 N id:zzzz\nB dep:zzzz\n");
}

// Beside a line of the reading: the row says where a new line goes, as
// the file left that line. Line 2 of "A\nB\nC\n", above or below.
#[test]
fn a_new_line_goes_beside_its_line_or_about_where_it_was() {
    type Row = (&'static str, &'static str, bool, &'static str);
    const ROWS: &[Row] = &[
        ("as it was", "A\nB\nC\n", true, "A\nB\nN\nC\n"),
        ("above", "A\nB\nC\n", false, "A\nN\nB\nC\n"),
        ("shifted", "X\nA\nB\nC\n", true, "X\nA\nB\nN\nC\n"),
        ("moved", "B\nA\nC\n", true, "B\nN\nA\nC\n"),
        ("changed", "A\nX\nC\n", true, "A\nX\nN\nC\n"),
        ("changed, above", "A\nX\nC\n", false, "A\nN\nX\nC\n"),
        ("gone", "A\nC\n", true, "A\nN\nC\n"),
        ("gone, none before it", "C\n", true, "N\nC\n"),
    ];
    for (name, disk, below, want) in ROWS {
        let dir = folder(*disk, None);
        let snap = snapshot(&dir, b"A\nB\nC\n", b"");
        let mut env = dir.env();
        let ids = Sequence::letters();
        env.ids = &ids;
        let params = AddParams {
            place: Place::Beside {
                seen: Seen::of(&snap),
                at: 1,
                below: *below,
            },
            texts: strings(&["N id:n"]),
            ..AddParams::default()
        };
        add(&env, &params).unwrap();
        let got = dir.todo().replace("2026-09-29 N id:n", "N");
        assert_eq!(got, *want, "{name}");
    }
}

#[test]
fn a_task_that_blocks_a_done_task_makes_it_wait() {
    let (file, _) =
        run_with("x 2026-09-01 A\nB\n", NONE, &blocking(Target::todo(1), "N"));
    assert_eq!(file, "x 2026-09-01 A dep:aaaa\nB\n2026-09-29 N id:aaaa\n");
}

#[test]
fn a_task_that_blocks_is_refused_without_a_target_or_alone() {
    for params in [
        blocking(Target::todo(9), "N"),
        blocking(Target::at(Source::Done, 1), "N"),
        AddParams {
            if_absent: true,
            ..blocking(Target::todo(1), "N")
        },
        AddParams {
            texts: strings(&["N", "M"]),
            ..blocking(Target::todo(1), "N")
        },
    ] {
        let (file, result) = run_with("A\nB\n", NONE, &params);
        assert!(result.is_err());
        assert_eq!(file, "A\nB\n");
    }
}

use super::{
    AddParams, Grant, Target, add, edit_typed,
    test_util::{Dir, folder, snapshot},
};
use crate::{
    errs::{Code, FoundId, Lsty, Nr, Source},
    todotxt::Id,
};

/// The grant of `id` to line `nr` of the file `read`.
fn grant(dir: &Dir, read: &str, nr: u32, id: &str) -> Grant {
    let snap = snapshot(dir, read.as_bytes(), b"");
    let task = snap.at(Source::Todo, Nr::new(nr).unwrap()).unwrap();
    let id = FoundId::new(Id::new(id).unwrap());
    Grant::new(&snap, task.task_id(), id).unwrap()
}

const READ: &str = "Call client\nWrite docs +spec01\n";

/// Name, the file by the time of the write, and the file after it; none
/// for a refusal, which leaves the file as it was.
type Row = (&'static str, &'static str, Option<&'static str>);

const ROWS: &[Row] = &[
    (
        "id on commit",
        READ,
        Some("Call client dep:t001\nWrite docs +spec01 id:t001\n"),
    ),
    (
        "a line added above is a shift",
        "Intro\nCall client\nWrite docs +spec01\n",
        Some("Intro\nCall client dep:t001\nWrite docs +spec01 id:t001\n"),
    ),
    (
        "the task changed",
        "Call client\nWrite docs +spec01 more\n",
        None,
    ),
    (
        "the task got an id",
        "Call client\nWrite docs +spec01 id:zz\n",
        None,
    ),
    ("the task is gone", "Call client\n", None),
    ("the task moved", "Write docs +spec01\nCall client\n", None),
];

#[test]
fn a_typed_edit_gives_the_id_in_the_same_write_or_neither() {
    for (name, disk, want) in ROWS {
        let dir = folder(disk, None);
        let shown = snapshot(&dir, READ.as_bytes(), b"");
        let mut env = dir.env();
        env.aim = Some(&shown);
        let g = grant(&dir, READ, 2, "t001");
        let got =
            edit_typed(&env, &Target::todo(1), b"Call client dep:t001", &[g]);
        if let Some(want) = want {
            assert!(got.unwrap().undo().is_some(), "{name}");
            assert_eq!(dir.todo(), *want, "{name}");
        } else {
            let e = got.unwrap_err();
            assert_eq!(e.code(), Code::ExpectMismatch, "{name}");
            assert_eq!(dir.todo(), *disk, "{name}");
        }
    }
}

/// The file, the grant to line 1, the new task, and the file after the
/// add; none for a refusal, which leaves the file as it was.
type AddRow = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

#[test]
fn a_new_task_gives_the_id_too() {
    let rows: &[AddRow] = &[
        (
            "Write docs\n",
            "t001",
            "Call client dep:t001",
            Some(
                "Write docs id:t001\n2026-09-29 Call client dep:t001 id:aaaa\n",
            ),
        ),
        // The id a grant writes is taken: the new task draws another.
        (
            "Write docs\n",
            "aaaa",
            "Call client dep:aaaa",
            Some(
                "Write docs id:aaaa\n2026-09-29 Call client dep:aaaa id:bbbb\n",
            ),
        ),
        // The task has an id by the time of the write: a grant never moves
        // it, and the new task never takes it.
        ("Alpha id:a\nT dep:a\n", "f", "New id:a dep:f", None),
    ];
    for &(file, id, text, want) in rows {
        let dir = folder(file, None);
        let params = AddParams {
            texts: vec![text.to_owned()],
            grants: vec![grant(&dir, file, 1, id)],
            ..AddParams::default()
        };
        let got = add(&dir.env(), &params);
        if let Some(want) = want {
            got.unwrap();
            assert_eq!(dir.todo(), want, "{text}");
        } else {
            let e = got.unwrap_err();
            assert_eq!(e.code(), Code::WrongState, "{text}");
            assert_eq!(e.message(), "1 already has id:a", "{text}");
            assert_eq!(
                e.hint(&Lsty::CLI).as_deref(),
                Some("a task has one id"),
                "{text}"
            );
            assert_eq!(dir.todo(), file, "{text}");
        }
    }
}

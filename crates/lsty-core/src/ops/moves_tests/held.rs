//! `held_back`, which lights `x` and `T`, against the calls it speaks for.

use super::{Code, Op, Source, Toggle, apply, folder};
use crate::{
    errs::{After, Given, Verb},
    list::{Snapshot, State, Task, test_util::snapshot},
    ops::{
        Actor, Keeps, append, held_back, passing,
        step::goes_to,
        test_util::{Counted, counted, snapshot as read},
        undo_apply_tests::target,
    },
};

/// Lines of one id: two records of one text, and in one file an open task,
/// in the other another task.
const TODO: [&str; 3] =
    ["B id:k", "x 2026-09-28 B id:k", "x 2026-09-27 B id:k"];
const DONE: [&str; 3] = [
    "x 2026-09-28 B id:k",
    "x 2026-09-27 B id:k",
    "x 2026-09-28 C id:k",
];

/// Every list of at most two of `lines`.
fn lists(lines: &'static [&str]) -> Vec<Vec<&'static str>> {
    let one = lines.iter().map(|a| vec![*a]);
    let two = lines
        .iter()
        .flat_map(|a| lines.iter().map(|b| vec![*a, *b]));
    one.chain(two).chain([Vec::new()]).collect()
}

/// A record of a third day.
const OLDER: &str = "x 2026-09-26 B id:k";

/// Asks `held_back` of the lines `chosen` by a bit each, in both files, as
/// `op` moves them, and then runs `op`.
fn agrees((todo, done): (&[&str], &[&str]), chosen: u32, op: Op) {
    let snap = snapshot(todo, done);
    let is_chosen = |t: &Task| chosen >> t.task_id().index() & 1 == 1;
    let is_open = |t: &Task| t.state() != State::Done;
    let archives = matches!(op, Op::Do(_));
    let leaves = |t: &Task| is_chosen(t) && (is_open(t) || !archives);
    let dest = if archives { Source::Done } else { Source::Todo };

    let picked: Vec<&Task> =
        snap.tasks().iter().filter(|t| is_chosen(t)).collect();
    let refs: Vec<_> =
        picked.iter().map(|t| t.source().numbered(t.nr())).collect();
    let refs = refs.join(",");
    let name = format!("{refs} of {todo:?} and {done:?}, archives {archives}");
    // the first of a list this small walks its id, any other has the set
    let keeps = Keeps::default();
    let asked: Vec<_> = (picked.iter().filter(|t| leaves(t)))
        .map(|t| held_back((&snap, &keeps), t, dest, leaves))
        .collect();
    let held = asked.contains(&Some(true)).then_some(Code::Ambiguous);
    if held.is_none() && asked.contains(&None) {
        let in_todo = picked.iter().filter(|t| t.source() == Source::Todo);
        let several = !archives && in_todo.count() > 1;
        let left = snap.tasks().iter().any(|t| !is_chosen(t));
        assert!(several && left, "{name}: it can tell");
        return;
    }
    let text = |lines: &[&str]| {
        lines.iter().flat_map(|l| [*l, "\n"]).collect::<String>()
    };
    let dir = folder(text(todo), Some(&text(done)));
    let refused = apply(&dir.env(), op, &refs).err().map(|e| e.code());
    assert_eq!(held, refused, "{name}");
    steps_agree((&snap, &keeps), &picked, refused.is_some(), &name);
}

/// Asks, of a line of the done file `picked` alone, for the step a hint
/// names, and, when no line holds it back, whether `goes_to` finds its half.
fn steps_agree(
    (snap, keeps): (&Snapshot, &Keeps),
    picked: &[&Task],
    is_held: bool,
    name: &str,
) {
    let [task] = *picked else {
        return;
    };
    if task.source() == Source::Todo {
        return;
    }
    let by = (&Actor::Human, Given::default());
    let step = passing((snap, keeps), task, (Verb::Reopen, After::None), by);
    assert_eq!(step == Ok(Verb::Id), is_held, "{name}: step");
    let first = snap.ring(task, true).next();
    let first = first.filter(|t| t.state() == State::Done && !is_held);
    if let Some(first) = first {
        let half = keeps.back(snap, task) == Some(first);
        assert_eq!(goes_to(snap, task, first), half, "{name}: half");
    }
}

/// [`agrees`] for every choice of the first `n` lines.
fn all_agree(files: (&[&str], &[&str]), n: usize, op: Op) {
    for chosen in 1..1_u32 << n {
        agrees(files, chosen, op);
    }
}

#[test]
fn a_task_is_held_back_as_the_call_refuses_it() {
    let mut dones = lists(&DONE);
    dones.retain(|done| done.is_sorted());
    // records of three days, where not each has its half in the todo file
    let [a, b, c] = [DONE[0], DONE[1], OLDER];
    dones.extend([[a, b, c], [a, c, b], [b, a, c]].map(Vec::from));
    dones.extend([[b, c, a], [c, a, b], [c, b, a]].map(Vec::from));
    dones.push(DONE.to_vec());
    // another text of its day, or a second record of it, is no half
    agrees((&TODO[1..], &[DONE[2], b, c]), 0b01100, Op::Reopen);
    agrees((&TODO[2..], &[a, a, b, c]), 0b01110, Op::Reopen);
    // nor is the first of two copies
    let tagged = "x 2026-09-28 B id:k t:1";
    agrees((&[tagged, TODO[0]], &[a]), 0b100, Op::Reopen);
    for todo in lists(&TODO) {
        for done in &dones {
            all_agree((&todo, done), todo.len() + done.len(), Op::Reopen);
        }
        let done = &DONE[..1];
        all_agree((&todo, done), todo.len(), Op::Do(Toggle::On));
    }
}

/// A line of the done file beside its twin needs a new id first, whatever is
/// wanted; one of the todo file, which `id` leaves as it is, does not.
#[test]
fn only_a_line_of_the_done_file_passes_as_a_new_id() {
    let half = "x 2026-09-28 B id:k";
    let snap = snapshot(&["B id:k", half], &[half, "x 2026-09-28 C id:k"]);
    let passes = |nr: usize, want: Verb| {
        let task = snap.tasks().get(nr).expect("a task");
        let by = (&Actor::Human, Given::default());
        passing((&snap, &Keeps::default()), task, (want, After::None), by).ok()
    };
    assert_eq!(passes(0, Verb::Start), Some(Verb::Start));
    assert_eq!(passes(1, Verb::Pri), Some(Verb::Pri));
    assert_eq!(passes(2, Verb::Restore), Some(Verb::Id));
    assert_eq!(passes(2, Verb::Del), Some(Verb::Id));
}

/// An edit refused for `n` lines of the done file with the `id` of each, all
/// named, first alone and then with a copy of each in the todo file: the hint
/// asks of each whether another line keeps it there, and what it is once
/// open.
pub(in crate::ops) fn refused_on_done(
    n: usize,
    id: fn(usize) -> String,
) -> Counted {
    let done = (0..n).map(|i| format!("x 2026-09-01 D{i} id:{}\n", id(i)));
    let done = done.collect::<String>();
    let dirs = ["", &done].map(|copies| {
        folder(format!("A id:a\nB dep:a\n{copies}"), Some(&done))
    });
    let all = (1..=n).map(|i| format!("done:{i}")).collect::<Vec<_>>();
    let all = target(&all.join(","));
    counted(|| {
        for dir in &dirs {
            append(&dir.env(), &all, "x").expect_err("archived");
        }
    })
}

/// The light of `x` over the `n` done rows of `todo`, and over every other
/// one of `done` when `beside`: each asked whether a reopen of them all is
/// held back.
pub(in crate::ops) fn lit(
    n: usize,
    files: [impl Fn(usize) -> String; 2],
    beside: bool,
) -> Counted {
    let [todo, done] = files.map(|line| (0..n).map(line).collect::<String>());
    let dir = folder(&todo, None);
    let snap = read(&dir, todo.as_bytes(), done.as_bytes());
    let leaves = |t: &Task| match t.source() {
        Source::Todo => true,
        Source::Done => beside && t.nr().index() % 2 == 1,
    };
    let keeps = Keeps::default();
    counted(|| {
        for task in snap.tasks().iter().filter(|t| leaves(t)) {
            let held = held_back((&snap, &keeps), task, Source::Todo, leaves);
            assert_ne!(held, Some(true), "nothing of another day holds it");
        }
    })
}

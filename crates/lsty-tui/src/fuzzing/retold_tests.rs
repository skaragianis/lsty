//! The checks of the `hints` property: what an undo or a redo says again
//! of the step it takes.

use super::*;

/// A key's message and the words of each task it names by its line, an
/// undo's or a redo's and its words, the stacks after it, and whether it
/// says the key again.
type Retold = (Vec<C>, Texts, Vec<C>, Texts, Stacks);
type Texts = &'static [&'static str];
type Stacks = ([usize; 2], bool);

/// `2 tasks done; 1 task already done`.
fn counted() -> Vec<C> {
    vec![
        tasks(2, Tasks::Did(Did::Done)),
        tasks(1, Tasks::Passed(Pass::AlreadyDone)),
    ]
}

/// An undo or a redo says what its key did: the tasks it counted, by count
/// or by each task's line, but no task it passed over; else each task it
/// named, by its words, with what it said of it. Each press leaves the
/// stacks as they hold the steps.
fn retold() -> Vec<Retold> {
    [
        retold_archives(),
        retold_counts(),
        retold_deletes(),
        retold_lists(),
        retold_others(),
        retold_pastes(),
        retold_unkept(),
        retold_waits(),
    ]
    .concat()
}

/// [`retold`] of keys that said words a step drops ([`Role::Note`]),
/// which neither an undo nor a redo says again.
fn retold_unkept() -> Vec<Retold> {
    let line = of(1, O::Line(b"A x:1 x:2".to_vec()));
    // a word that names its task takes a word too
    let words: Texts = &["A", "A"];
    let mut rows: Vec<Retold> = Vec::new();
    for word in [
        first(b"x:1", None),
        of(1, O::NotDates(vec![b"due:soon".to_vec()])),
        of(1, O::NotValid(vec![b"rec:zz".to_vec()])),
        of(1, O::NextAdded(task_words("t"), "due 2026-01-02".into())),
    ] {
        let key = vec![word, line.clone()];
        for (way, stacks) in [(Way::Redo, [1, 0]), (Way::Undo, [0, 1])] {
            let said = again(way, [line.clone()]);
            rows.push((key.clone(), words, said, &["A"], (stacks, true)));
            let said = again(way, key.clone());
            rows.push((key.clone(), words, said, words, (stacks, false)));
        }
    }
    rows
}

/// An undo of a key that counted the tasks it did.
fn undid(clauses: &[C]) -> Vec<C> {
    again(Way::Undo, clauses.to_vec())
}

/// `id:b is on 2 lines of todo.txt`.
fn twins() -> C {
    C::IdOnLinesOf("b".into(), 2, file(Source::Todo))
}

/// [`retold`] of keys that counted.
fn retold_counts() -> Vec<Retold> {
    vec![
        (counted(), &[], undid(&[did(2)]), &[], ([0, 1], true)),
        (
            counted(),
            &[],
            undid(&[done(1, "A"), done(2, "B")]),
            &["A", "B"],
            ([0, 1], true),
        ),
        (
            counted(),
            &[],
            undid(&[did(2), claim(row(1), Phrase::Is, false)]),
            &[],
            ([0, 1], true),
        ),
        (
            counted(),
            &[],
            undid(&[done(1, "A"), of(2, O::Done(true, task_words("B")))]),
            &["A", "B"],
            ([0, 1], false),
        ),
        // what the undo finds of an id is no task it names
        (
            counted(),
            &[],
            undid(&[done(1, "A"), done(2, "B"), twins()]),
            &["A", "B", "B"],
            ([0, 1], true),
        ),
        (
            counted(),
            &[],
            undid(&[done(1, "A"), twins()]),
            &["A", "B"],
            ([0, 1], false),
        ),
        (counted(), &[], undid(&[]), &[], ([0, 1], false)),
        (counted(), &[], undid(&[did(1)]), &[], ([0, 1], false)),
        (
            counted(),
            &[],
            undid(&[done(1, "A")]),
            &["A"],
            ([0, 1], false),
        ),
        (
            counted(),
            &[],
            again(Way::Undo, counted()),
            &[],
            ([0, 1], false),
        ),
        (counted(), &[], undid(&[did(2)]), &[], ([1, 1], false)),
        (counted(), &[], vec![did(1)], &[], ([2, 0], true)),
    ]
}

/// A redo of a key that counted the tasks it did.
fn redid(clauses: &[C]) -> Vec<C> {
    again(Way::Redo, clauses.to_vec())
}

/// `archived to done.txt as N`.
fn to(n: usize) -> C {
    archived_to(Some(n))
}

/// [`retold`] of pastes: their words on the dependents they did not put
/// back are no step's.
fn retold_pastes() -> Vec<Retold> {
    let moved = C::Count(Count::Pasted(1, 1, 0));
    let changed = C::ChangedSince(vec![row(1)]);
    let unrestored = C::Unrestored("b".into());
    let key = vec![moved.clone(), relinked(&[2]), changed.clone(), unrestored];
    vec![
        (
            key.clone(),
            &["R", "H"],
            undid(&[moved.clone(), relinked(&[2])]),
            &["R"],
            ([0, 1], true),
        ),
        // an undo says the links it took back, as the paste said them
        (
            key.clone(),
            &["R", "H"],
            undid(std::slice::from_ref(&moved)),
            &[],
            ([0, 1], false),
        ),
        (
            key,
            &["R", "H"],
            undid(&[moved, relinked(&[2]), changed]),
            &["R", "H"],
            ([0, 1], false),
        ),
    ]
}

/// `relinked` of the rows `rows`.
fn relinked(rows: &[usize]) -> C {
    C::Relinked(rows.iter().map(|n| row(*n)).collect())
}

/// [`retold`] of a key that unblocked B and C: their rows may be in another
/// order by then, but each is named, once, and those no row shows are in the
/// order of their lines.
fn retold_lists() -> Vec<Retold> {
    let rows = |on: &[usize]| on.iter().map(|n| row(*n)).collect();
    let hidden = |on: &[u32]| on.iter().map(|n| line(*n, false)).collect();
    let key = vec![deleted(1), C::Unblocked(rows(&[1, 2]))];
    let lists: [(Vec<_>, Texts, bool); 6] = [
        (rows(&[1, 2]), &["A", "C", "B"], true),
        (rows(&[1]), &["A", "B"], false),
        (rows(&[1, 2, 3]), &["A", "B", "C", "B"], false),
        (hidden(&[1, 2]), &["A", "B", "C"], true),
        (hidden(&[1, 2]), &["A", "C", "B"], false),
        (hidden(&[1, 1]), &["A", "B", "B"], false),
    ];
    let retold = |(way, stacks): (Way, [usize; 2])| {
        lists.clone().map(|(on, words, holds)| {
            let said = again(way, [deleted(1), C::Unblocked(on)]);
            (
                key.clone(),
                &["A", "B", "C"][..],
                said,
                words,
                (stacks, holds),
            )
        })
    };
    [(Way::Undo, [0, 1]), (Way::Redo, [1, 0])]
        .into_iter()
        .flat_map(retold)
        .collect()
}

/// [`retold`] of keys that deleted.
fn retold_deletes() -> Vec<Retold> {
    let was = claim(row(1), Phrase::Was, false);
    vec![
        (
            vec![deleted(1)],
            &["A"],
            undid(&[deleted(2)]),
            &["A"],
            ([0, 1], true),
        ),
        (
            vec![deleted(1)],
            &["A"],
            undid(&[deleted(2)]),
            &["B"],
            ([0, 1], false),
        ),
        (
            vec![deleted(1)],
            &["A"],
            undid(&[done(2, "A")]),
            &["A"],
            ([0, 1], false),
        ),
        (vec![deleted(1)], &["A"], undid(&[]), &[], ([0, 1], false)),
        (
            vec![deleted(1), deleted(2)],
            &["A", "B"],
            undid(&[deleted(1)]),
            &["A"],
            ([0, 1], false),
        ),
        (
            vec![deleted(1), deleted(2)],
            &["A", "B"],
            undid(&[deleted(3), deleted(1)]),
            &["B", "A"],
            ([0, 1], false),
        ),
        (
            vec![deleted(1), was.clone(), relinked(&[2])],
            &["A"],
            again(Way::Redo, [deleted(1), was]),
            &["A"],
            ([1, 0], false),
        ),
        (
            vec![deleted(1), relinked(&[2, 3])],
            &["A", "B", "CD"],
            again(Way::Redo, [deleted(1), relinked(&[2, 3])]),
            &["A", "BC", "D"],
            ([1, 0], false),
        ),
    ]
}

/// [`retold`] of redos of keys that archived: a redo names each task the
/// count did, and where it archived it to, once a task; a key that named
/// its task said that already.
fn retold_archives() -> Vec<Retold> {
    vec![
        (
            counted(),
            &[],
            redid(&[done(1, "A"), to(4), done(2, "B")]),
            &["A", "B"],
            ([1, 0], true),
        ),
        (
            counted(),
            &[],
            redid(&[done(1, "A"), to(4), done(2, "B"), to(5), to(6)]),
            &["A", "B"],
            ([1, 0], false),
        ),
        (
            vec![done(1, "A")],
            &["A"],
            redid(&[done(1, "A"), to(4)]),
            &["A"],
            ([1, 0], false),
        ),
    ]
}

/// [`retold`] of keys that gave or took a `dep:`.
fn retold_waits() -> Vec<Retold> {
    let waits = |how| of(2, O::Waits(how, vec![row(1)], None));
    vec![
        (
            vec![waits(Waits::NoLonger)],
            &["B"],
            again(Way::Redo, [waits(Waits::Now)]),
            &["B"],
            ([1, 0], false),
        ),
        // The `dep:` given back on an id no line holds: `no task` says it,
        // which taking it off never does.
        (
            vec![waits(Waits::NoLonger)],
            &["B", "id:x"],
            undid(&[C::NoTask("id:x".into())]),
            &[],
            ([0, 1], true),
        ),
        // after every clause, not in place of its own
        (
            vec![waits(Waits::NoLonger), deleted(1)],
            &["B", "id:x", "A"],
            undid(&[deleted(1), C::NoTask("id:x".into())]),
            &["A"],
            ([0, 1], true),
        ),
        (
            vec![waits(Waits::NoLonger), deleted(1)],
            &["B", "id:x", "A"],
            undid(&[C::NoTask("id:x".into()), deleted(1)]),
            &["A"],
            ([0, 1], false),
        ),
        (
            vec![waits(Waits::Now)],
            &["B", "id:x"],
            undid(&[]),
            &[],
            ([0, 1], true),
        ),
    ]
}

/// [`retold`] of keys that named their tasks otherwise.
fn retold_others() -> Vec<Retold> {
    let twins = C::Twins("b".into(), 2, vec![]);
    vec![
        (
            vec![of(1, O::Prioritized(pri(b'A')))],
            &["A"],
            undid(&[of(1, O::Prioritized(pri(b'B')))]),
            &["A"],
            ([0, 1], false),
        ),
        (
            vec![done(1, "A"), archived_to(Some(1))],
            &["A"],
            undid(&[done(1, "A"), archived_to(Some(1))]),
            &["A"],
            ([0, 1], false),
        ),
        (
            vec![tasks(3, Tasks::Changed(true))],
            &[],
            undid(&[deleted(1), deleted(2), deleted(3)]),
            &["A", "B", "C"],
            ([0, 1], false),
        ),
        (
            vec![of(1, O::Started(None)), claim(row(2), Phrase::Was, true)],
            &["A", "G"],
            undid(&[of(1, O::Started(None))]),
            &["A"],
            ([0, 1], true),
        ),
        (
            vec![did(1), twins.clone()],
            &[],
            undid(&[deleted(1)]),
            &["A"],
            ([0, 1], false),
        ),
        (
            vec![did(1), twins],
            &[],
            undid(&[done(1, "A")]),
            &["A"],
            ([0, 1], true),
        ),
        (
            vec![did(2), tasks(1, Tasks::Did(Did::Started))],
            &[],
            undid(&[done(1, "A"), done(2, "B"), done(3, "C")]),
            &["A", "B", "C"],
            ([0, 1], false),
        ),
    ]
}

/// The clauses `press` says, each task named by the next of `words`.
fn heads(press: &Press<'_>, words: Texts) -> [Vec<Head>; 2] {
    let mut words = words.iter().map(|w| w.as_bytes().to_vec());
    let undo = press.aim == Some(Action::Undo);
    heads_of(&press.said, undo, |_, _, _| {
        (words.next().unwrap_or_default(), (0, 0))
    })
}

pub(super) fn undos_count_what_their_key_did() {
    let rows = HashMap::new();
    for (key, named, said, words, (stacks, holds)) in retold() {
        let mut steps = Steps::default();
        let mut press = press(&rows, &[]);
        press.said = read(key.clone());
        steps.push(&press, ([1, 0], [&NONE; 2]), || heads(&press, named));
        // A redo takes the step an undo put on its stack.
        let redo = said[0] == C::Way(Way::Redo, true);
        press.said = read(said.clone());
        if redo {
            steps.0.swap(0, 1);
        }
        let way = if redo { Action::Redo } else { Action::Undo };
        press.aim = press.said.way.and(Some(way));
        let follow = || {
            steps.held(&press, (stacks, [&NONE; 2]), || heads(&press, words));
        };
        let held = catch_unwind(AssertUnwindSafe(follow)).is_ok();
        assert_eq!(held, holds, "{key:?} {said:?} {stacks:?}");
    }
}

/// The undos and redos of a paste into a selection the filter hides, each
/// of which takes the pasted task out or gives it back, save it once.
#[test]
fn a_write_undone_and_redone_is_remembered_once() {
    let mut side = Side::new(b"A\nB\nC", 0);
    for key in ["yy", "p", "v", "k", "<Esc>"] {
        side.checked(key, &[]);
    }
    keys(&mut side.model, "/C<CR>");
    for round in 0..3 {
        side.checked("u", &[]);
        side.checked("<C-r>", &[]);
        let last = side.last.as_ref().unwrap();
        let lines = last.tasks.iter().flatten().count();
        assert_eq!((lines, last.out.len()), (2, 1), "round {round}");
    }
}

/// The todo file after a key, what it said, and the file before its undo
/// or redo and after it; then what that said, and whether it says the key
/// again.
type Relinked = ([&'static str; 3], Vec<C>, Vec<(Vec<C>, bool)>);

/// A list where a task waits for one of two lines of the same id.
const SHARED: &str = "B id:b\nG dep:b\nC id:b";

/// A move finished, retold by the line the id finds.
fn finishes_refound() -> Vec<Relinked> {
    let l = |n: u32| line(n, false);
    let finish = |n| C::FinishedMove(l(n), b"b".to_vec());
    let finished = |n| [C::Of(l(n), O::Started(None)), finish(n)];
    vec![
        // a move finished, its id shared then, is found again once it is not
        (
            [SHARED, "B id:b\nG\nC", "B id:b\nG dep:b\nC"],
            vec![finish(1)],
            vec![(redid(&[finish(1)]), true), (redid(&[]), false)],
        ),
        // and as a note on its task, on the line another writer moved it
        // to, which names no task it waits for
        (
            [
                "B id:b dep:g\nG id:g",
                "N\nB id:b dep:g\nG id:g",
                "N\nB id:b dep:g\nG id:g z",
            ],
            finished(1).to_vec(),
            vec![(redid(&finished(2)), true)],
        ),
    ]
}

/// A list where a task waits for the one line of an id.
const ALONE: &str = "B id:b\nG dep:b\nC id:c";

/// What a key says that started line 3 and stopped line 2 on the lines
/// `on`.
fn stop(on: &[u32]) -> Vec<C> {
    let l = |n: u32| line(n, false);
    let on = on.iter().map(|n| l(*n)).collect();
    vec![
        C::Of(l(3), O::Started(None)),
        C::Of(l(2), O::Stopped(on, None)),
    ]
}

/// A redo of [`stop`], and whether it says that key again.
fn redone(on: &[u32], holds: bool) -> (Vec<C>, bool) {
    (redid(&stop(on)), holds)
}

/// Stops, retold by the line the id finds, or by their own line.
fn stops_refound() -> Vec<Relinked> {
    vec![
        (
            [ALONE, "B id:b\nG\nC id:b", SHARED],
            stop(&[1]),
            vec![redone(&[1], true), redone(&[], false), redone(&[3], false)],
        ),
        (
            [ALONE, "B\nG\nC id:b", "B\nG dep:b\nC id:b"],
            stop(&[1]),
            vec![redone(&[3], true), redone(&[], false)],
        ),
        // shared when the key was pressed, it named the line
        (
            [SHARED, "B id:b\nG\nC id:b", SHARED],
            stop(&[1]),
            vec![redone(&[1], true), redone(&[3], false), redone(&[], false)],
        ),
    ]
}

/// Stops, retold of the blockers still open, followed to their lines.
fn stops_done() -> Vec<Relinked> {
    const BOTH: &str = "B id:b\nG dep:b dep:c\nC id:c";
    vec![
        // a blocker done by then is named no more, by its line too
        (
            [SHARED, "x B id:b\nG\nC id:b", "x B id:b\nG dep:b\nC id:b"],
            stop(&[1]),
            vec![redone(&[], true), redone(&[1], false)],
        ),
        (
            [ALONE, "x B id:b\nG\nC id:c", "x B id:b\nG dep:b\nC id:c"],
            stop(&[1]),
            vec![redone(&[], true), redone(&[1], false)],
        ),
        // and an open one where its line went
        (
            [
                SHARED,
                "x N\nG\nC id:b\nB id:b",
                "x N\nG dep:b\nC id:b\nB id:b",
            ],
            stop(&[1]),
            vec![redone(&[3], true), redone(&[4], false), redone(&[], false)],
        ),
        // the line an id finds first, whatever another writer made of it
        (
            [SHARED, "B id:b +p\nG\nC id:b", "B id:b +p\nG dep:b\nC id:b"],
            stop(&[1]),
            vec![redone(&[1], true), redone(&[], false)],
        ),
        // and none where no line holds the id
        (
            [SHARED, "N\nG\nC", "N\nG dep:b\nC"],
            stop(&[1]),
            vec![redone(&[], true), redone(&[1], false), redone(&[3], false)],
        ),
        // one blocker named by its id, one by its line
        (
            [
                "B id:b\nG dep:b dep:c\nC id:c\nD id:b",
                "x B id:b\nG\nC id:c\nD id:b",
                "x B id:b\nG dep:b dep:c\nC id:c\nD id:b",
            ],
            stop(&[1, 3]),
            vec![redone(&[3], true), redone(&[1, 3], false)],
        ),
        (
            [
                BOTH,
                "x B id:b\nG\nC id:c",
                "x B id:b\nG dep:b dep:c\nC id:c",
            ],
            stop(&[1, 3]),
            vec![redone(&[3], true), redone(&[1, 3], false)],
        ),
    ]
}

/// Twins a `dep:` was taken off, each retold by its own line.
fn twins_unlinked() -> Vec<Relinked> {
    let l = |n: u32| line(n, false);
    let waits = |n, on| C::Of(l(n), O::Waits(Waits::Now, vec![l(on)], None));
    let edited = |n, to: &str| C::Of(l(n), O::Line(to.into()));
    let no_longer =
        || C::Of(l(2), O::Waits(Waits::NoLonger, vec![l(1)], None));
    vec![
        // said in another order than their lines
        (
            [
                "B id:b\nG dep:b k:1\nG dep:b",
                "B\nG dep:b k:1\nG dep:b",
                "B\nG k:1\nG",
            ],
            vec![waits(3, 1), waits(2, 1)],
            vec![
                (undid(&[edited(3, "G"), edited(2, "G k:1")]), true),
                (undid(&[edited(3, "G k:1"), edited(2, "G")]), false),
            ],
        ),
        // below a line another writer put in since
        (
            [
                "B id:b\nG dep:b k:1\nG dep:b",
                "N\nB\nG dep:b k:1\nG dep:b",
                "N\nB\nG k:1\nG",
            ],
            vec![waits(3, 1), waits(2, 1)],
            vec![(undid(&[edited(4, "G"), edited(3, "G k:1")]), true)],
        ),
        // one that keeps its `dep:`
        (
            ["B id:b\nG dep:b", "B\nG dep:b", "B z\nG dep:b"],
            vec![waits(2, 1)],
            vec![(undid(&[]), true), (undid(&[edited(2, "G dep:b")]), false)],
        ),
        // one that had lost it before
        (
            ["B id:b\nG", "B\nG", "B z\nG"],
            vec![no_longer()],
            vec![(redid(&[]), true), (redid(&[edited(2, "G")]), false)],
        ),
        // a redo that took out a line above, of a key that took the `dep:` off
        (
            ["B id:b\nG", "N\nB\nG dep:b", "B\nG"],
            vec![no_longer()],
            vec![(redid(&[edited(2, "G")]), true)],
        ),
    ]
}

/// Lines a `dep:` was taken off, retold by that very line.
fn lines_unlinked() -> Vec<Relinked> {
    let l = |n: u32| line(n, false);
    let waits = |n, on| C::Of(l(n), O::Waits(Waits::Now, vec![l(on)], None));
    let edited = |n, to: &str| C::Of(l(n), O::Line(to.into()));
    vec![
        // said in another order than their lines
        (
            ["B id:b\nH dep:b\nG dep:b", "B\nH dep:b\nG dep:b", "B\nH\nG"],
            vec![waits(3, 1), waits(2, 1)],
            vec![(undid(&[edited(3, "G"), edited(2, "H")]), true)],
        ),
        // on another line once the undo took one out
        (
            ["N\nB id:b\nG dep:b", "N\nB\nG dep:b", "B\nG"],
            vec![waits(3, 2)],
            vec![(undid(&[edited(2, "G")]), true)],
        ),
        (
            [
                "B id:b\nG dep:b k:1\nG dep:b",
                "B\nG dep:b k:1\nG dep:b",
                "B\nG k:1\nG",
            ],
            vec![waits(2, 1), waits(3, 1)],
            vec![
                (undid(&[edited(2, "G k:1"), edited(3, "G")]), true),
                (undid(&[edited(2, "G k:1"), edited(3, "G k:1")]), false),
            ],
        ),
        // one of the same words that kept its `dep:`
        (
            [
                "B id:b\nG dep:b k:1\nG dep:b",
                "B\nG dep:b k:1\nG dep:b",
                "B\nG dep:b k:1\nG",
            ],
            vec![waits(3, 1)],
            vec![
                (undid(&[edited(3, "G")]), true),
                (undid(&[edited(3, "G dep:b k:1")]), false),
            ],
        ),
        // one of the same words that lost another
        (
            [
                "B id:b\nG dep:c k:1\nG dep:b\nC id:c",
                "B\nG dep:c k:1\nG dep:b\nC id:c",
                "B\nG k:1\nG\nC id:c",
            ],
            vec![waits(2, 4), waits(3, 1)],
            vec![
                (undid(&[waits(2, 4), edited(3, "G")]), true),
                (undid(&[waits(2, 4), edited(3, "G k:1")]), false),
            ],
        ),
    ]
}

/// A line three `dep:`s were taken off, retold once for all whose ids find
/// no task, beside the one still found.
fn line_unlinked_once() -> Vec<Relinked> {
    let l = |n: u32| line(n, false);
    let waits = |on| C::Of(l(4), O::Waits(Waits::Now, vec![l(on)], None));
    let edited = || C::Of(l(4), O::Line("G".into()));
    vec![(
        [
            "B id:b\nC id:c\nD id:d\nG dep:b dep:c dep:d",
            "B\nC\nD id:d\nG dep:b dep:c dep:d",
            "B\nC\nD id:d\nG",
        ],
        vec![waits(1), waits(2), waits(3)],
        vec![
            (undid(&[edited(), waits(3)]), true),
            (undid(&[edited()]), false),
            (undid(&[edited(), edited(), waits(3)]), false),
        ],
    )]
}

/// An undo or a redo names the tasks of a `dep:` or a stop as their ids
/// find them in the files it reads or leaves, and the line it took a `dep:`
/// off by that very line, never by one with its words.
pub(super) fn undos_find_links_by_id(files: &impl Fn(&[u8]) -> Files) {
    let rows = HashMap::new();
    // an edit names its task as the line was, above which the key took one
    let mut edit = press(&rows, &[]);
    let (was, now) = (files(b"N\nG"), files(b"G k:1"));
    (edit.files, edit.moved[0]) = ([&was, &now], &[None, Some(0)]);
    edit.said = read([C::Of(line(1, false), O::Line(b"G k:1".to_vec()))]);
    let [named, _] = crate::fuzzing::claims::heads(&edit, &rows);
    assert_eq!(named[0].task.as_deref(), Some(&b"G"[..]));
    for (lists, key, retold) in stops_refound()
        .into_iter()
        .chain(stops_done())
        .chain(finishes_refound())
        .chain(lines_unlinked())
        .chain(line_unlinked_once())
        .chain(twins_unlinked())
    {
        let [left, before, after] = lists.map(|l| files(l.as_bytes()));
        // the first line goes where the undo leaves one less
        let gone = lines(&before[0]).len() - lines(&after[0]).len();
        let moved: Vec<_> =
            (0..4).map(|l: usize| l.checked_sub(gone)).collect();
        for (said, holds) in retold {
            let mut press = press(&rows, &[]);
            press.moved = [&moved, &[]];
            press.said = read(key.clone());
            press.files = [&NONE, &left];
            let mut steps = Steps::default();
            let heads =
                |p: &Press<'_>| crate::fuzzing::claims::heads(p, &rows);
            steps.push(&press, ([1, 0], press.files), || heads(&press));
            let redo = said[0] == C::Way(Way::Redo, true);
            if redo {
                steps.0.swap(0, 1);
            }
            press.said = read(said.clone());
            press.aim = Some(if redo { Action::Redo } else { Action::Undo });
            press.files = [&before, &after];
            let stacks = [1 - usize::from(!redo), usize::from(!redo)];
            let held = || {
                let files = press.files;
                steps.held(&press, (stacks, files), || heads(&press));
            };
            let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
            assert_eq!(held, holds, "{lists:?} {said:?}");
        }
    }
}

/// A key that says `1 now waits for 2` closes no loop by it; an undo says
/// its key's clause again of the files it found, which another writer may
/// have put on a loop it takes the `dep:` off, and a loop clause names its
/// tasks by ids that may have twins: each is read on its own side, or by its
/// own check alone.
pub(super) fn undos_take_waits_off_loops(files: &impl Fn(&[u8]) -> Files) {
    let [looped, unlooped] =
        [&b"A id:a dep:b\nB id:b dep:a"[..], b"A id:a\nB id:b dep:a"]
            .map(files);
    let rows = HashMap::new();
    let now = read([C::Of(
        line(1, false),
        O::Waits(Waits::Now, vec![line(2, false)], None),
    )]);
    let Some(Clause {
        name: Some(task),
        kind: Kind::Waits(names, link),
        ..
    }) = now.clauses.first()
    else {
        panic!("{now:?} says no wait");
    };
    let (below, shifted) =
        (files(b"N\nA id:a dep:b\nB id:b"), [None, Some(0), Some(1)]);
    // the files before the press and after it, where it put each line, and
    // whether it is an undo
    let cases = [
        ([&unlooped, &looped], &SAME[..], None, false),
        ([&looped, &unlooped], &SAME, Some(Action::Undo), true),
        ([&below, &unlooped], &shifted, Some(Action::Undo), true),
    ];
    for (files, moved, aim, holds) in cases {
        let mut press = press(&rows, &[]);
        (press.files, press.aim) = (files, aim);
        press.moved[0] = moved;
        let held = || waits_on(&press, &rows, (task, names, link));
        let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
        assert_eq!(held, holds, "{aim:?}");
    }
    let twins = files(b"A id:t dep:t\nA id:t dep:t");
    let mut press = press(&rows, &[]);
    press.files = [&twins, &twins];
    press.aim = Some(Action::Undo);
}

//! The checks of the `hints` property: what a refused key says of the
//! task it names, and that it writes nothing.

use lsty_core::errs::{After, Before, Call, Reach, Verb};

use super::*;
use crate::fuzzing::{
    PromptKind, START,
    said::Name,
    waits::{blocked, cycle_in, cycle_opens, waits_on},
    wrote_each,
};

/// Whether the check `held` lets what it reads through.
fn passes<T>(held: impl FnOnce() -> T) -> bool {
    catch_unwind(AssertUnwindSafe(held)).is_ok()
}

/// A refusal of the selection is of the command the range the `:` line ran
/// with names, none with no range; a command of the list is named as
/// typed, and no inline one has its name.
pub(super) fn unselectable(rows: &Rows) {
    let refused = |ranged: Option<&str>| {
        let mut press = press(rows, &[]);
        press.said = read([C::TakesNoTasks("sort".into())]);
        press.ranged = ranged;
        let held = || echoes_held(&press, rows, &Board::default());
        passes(held)
    };
    assert!(refused(Some("sort")) && !refused(Some("del")));
    assert!(!refused(None));
    let own = |n| lsty_cli::inline_command(n).is_none_or(|c| c == n);
    assert!(crate::cmdline::own_names().all(own));
    let named =
        ["sort", "a x", "lista", "Q!", "zz"].map(crate::fuzzing::names);
    let want = ["sort", "add", "lsa", "q!", "zz"].map(|n| Some(n.into()));
    assert_eq!(named, want);
}

/// A key refused writes nothing, whatever it says of the task it names:
/// an undo's `id:b is now on` too; an undo or a redo refused names its way.
pub(super) fn writes_nothing() {
    let rows: Rows = (1..=5).map(|n| (n, (0, n - 1))).collect();
    // the list had not read the order the lines are in
    let behind: Rows = (1..=5).map(|n| (n, (0, 5 - n))).collect();
    let lines: &[u8] = b"dep:b\nA x\n(A) a (B)\n+p dep:b\nE id:b";
    let files: Files = [lines.to_vec(), Vec::new()];
    let wrote: Files = [[lines, b"\nB"].concat(), Vec::new()];
    let now_on = vec![C::Tail(
        Before::default(),
        Hint::NowOn("b".into(), vec![row(5)]),
    )];
    let one = |said| vec![said];
    let holds = |said: &[C], aim, after| {
        let mut press = press(&behind, &[(0, 1)]);
        (press.files, press.aim) = ([&files, after], Some(aim));
        press.said = read(said.to_vec());
        let held = || echoes_held(&press, &rows, &Board::default());
        passes(held)
    };
    // a kind no hint follows says none
    let one_id = C::Tail(Before::default(), Hint::Words(Words::OneId));
    let there_hinted = vec![fixed(2, Fixed::AlreadyThere), one_id];
    let stamp = |n| {
        let words = C::Tail(Before::default(), Hint::Words(Words::StampWord));
        vec![fixed(n, Fixed::StampByText), words]
    };
    let emptied = |n| {
        let del = Hint::Run(Call::test(Verb::Del, vec![row(n)], After::None));
        vec![
            fixed(n, Fixed::WouldBeEmpty),
            C::Tail(Before::default(), del),
        ]
    };
    // a stamp is changed by text only, and a word becomes one only right
    // after the stamps of its line; a task is emptied of tags only; a move
    // is already there of a line it acts on
    for (said, aim, held) in [
        (emptied(1), Action::ToggleComplete, true),
        (emptied(4), Action::ToggleComplete, false),
        (stamp(2), Action::Commit, true),
        (stamp(2), Action::MoveTaskUp, false),
        (stamp(3), Action::Commit, false),
        (one(fixed(2, Fixed::AlreadyThere)), Action::MoveTaskUp, true),
        (
            one(fixed(3, Fixed::AlreadyThere)),
            Action::MoveTaskUp,
            false,
        ),
        (there_hinted, Action::MoveTaskUp, false),
        (now_on, Action::Undo, true),
    ] {
        let refused = |after| holds(&said, aim, after);
        assert!(refused(&files) == held && !refused(&wrote), "{said:?}");
    }
    for (way, aim, held) in [
        (Way::Undo, Action::Undo, true),
        (Way::Redo, Action::Undo, false),
        (Way::Redo, Action::Redo, true),
        (Way::Undo, Action::Redo, false),
    ] {
        let said = [C::Way(way, false), C::Said(Fixed::ListChanged)];
        assert_eq!(holds(&said, aim, &files), held, "{way:?} of {aim:?}");
    }
}

/// A start is refused for a blocked line it changes, not for a done one or
/// one that holds the word; the refusal writes none.
pub(super) fn starts_refused() {
    let word = &START[1..];
    let start = |before: &[u8], after: &[u8], opened: &[(usize, usize)]| {
        let [before, after]: [Files; 2] =
            [before, after].map(|f| [f.to_vec(), Vec::new()]);
        let held = || {
            wrote_each(
                (PromptKind::AddTag, word),
                opened,
                [&before, &after],
                &[],
            );
        };
        passes(held)
    };
    let done = "A id:a\nx 2026-12-01 D dep:a";
    let wrote = format!("{done}{START}");
    assert!(start(done.as_bytes(), wrote.as_bytes(), &[(0, 1)]));
    let held = format!("F dep:a{START}");
    let (before, after) = (
        format!("A id:a\nx 2026-12-01 E\n{held}"),
        format!("A id:a\nx 2026-12-01 E{START}\n{held}"),
    );
    assert!(start(
        before.as_bytes(),
        after.as_bytes(),
        &[(0, 1), (0, 2)]
    ));
    let blocked = "A id:a\nB dep:a";
    let wrote = format!("{blocked}{START}");
    assert!(!start(blocked.as_bytes(), wrote.as_bytes(), &[(0, 1)]));
}

/// A refusal on one closed task names it as the list showed it (`shown`),
/// and is said of the one line the rule read, as it says: a done line of
/// todo.txt, not an open one or one in done.txt; a line of done.txt, with
/// no id or with one lsty may not write. It writes nothing.
pub(super) fn closed_lines(shown: Option<Shown>) {
    let rows = HashMap::new();
    let listed: Files = [
        b"x D\nE".to_vec(),
        b"x D\nx F id:b\nx G id:old/key".to_vec(),
    ];
    let closed =
        |name: Option<Shown>, at, after, said: fn(Shown, Reach) -> Screen| {
            let (mut press, over) = (press(&rows, &[]), [at]);
            (press.closed, press.listed, press.over) = (name, &listed, &over);
            press.files = [&NONE, after];
            press.said = read([C::Screen(said(Shown::Row(1), Reach::Away))]);
            let held = || echoes_held(&press, &rows, &Board::default());
            passes(held)
        };
    let table = [
        (
            shown.clone(),
            (0, 0),
            &NONE,
            Screen::Closed as fn(_, _) -> _,
            true,
        ),
        (shown.clone(), (0, 1), &NONE, Screen::Closed, false),
        (shown.clone(), (1, 0), &NONE, Screen::Closed, false),
        (shown.clone(), (0, 0), &listed, Screen::Closed, false),
        (Some(Shown::Row(2)), (0, 0), &NONE, Screen::Closed, false),
        (None, (0, 0), &NONE, Screen::Closed, false),
        (shown.clone(), (1, 1), &NONE, Screen::Archived, true),
        (shown.clone(), (0, 0), &NONE, Screen::Archived, false),
        (shown.clone(), (1, 0), &NONE, Screen::NoId, true),
        (shown.clone(), (1, 1), &NONE, Screen::NoId, false),
        (shown.clone(), (1, 2), &NONE, Screen::IdFindsNone, true),
        (shown.clone(), (1, 1), &NONE, Screen::IdFindsNone, false),
        (shown, (1, 0), &NONE, Screen::IdFindsNone, false),
    ];
    for (name, at, after, said, held) in table {
        let s = said(Shown::Row(1), Reach::Away);
        assert!(closed(name, at, after, said) == held, "{s:?} at {at:?}");
    }
}

/// Checks a refusal of a key on the lines `seen`, that says the loop `path`:
/// of a `:dep`, or, when it `staged` files, of a write. `want` is what the
/// check fails with, none when it holds.
fn loop_held(
    seen: &[Spot],
    files: [&Files; 2],
    staged: Option<&Files>,
    (first, path, want): (usize, &[Name], Option<&str>),
) {
    let shown: Rows = (1..=4).map(|n| (n, (0, n - 1))).collect();
    let mut press = press(&shown, seen);
    (press.files, press.staged) = (files, staged);
    press.colon = staged.is_none();
    let held = || cycle_in(&press, &shown, (path.get(first), path));
    let failed = catch_unwind(AssertUnwindSafe(held)).err();
    let got = failed
        .map(|e| e.downcast_ref::<String>().cloned().unwrap_or_default());
    let as_said = match (&got, want) {
        (Some(got), Some(want)) => got.contains(want),
        (got, want) => got.is_none() && want.is_none(),
    };
    assert!(as_said, "{path:?} on {seen:?}: {got:?}, not {want:?}");
}

/// The tasks on the rows `path`.
fn on_rows(path: &[usize]) -> Vec<Name> {
    path.iter().map(|&n| Name::Row(n)).collect()
}

/// A todo and a done file.
fn both(todo: &str, done: &str) -> Files {
    [todo, done].map(|f| f.as_bytes().to_vec())
}

/// A loop a refused write says is in the files it staged, in order, by its
/// shortest path and from a task it acted on and wrote, or one that an `id:`
/// names since; a loop with a done task only when it gave the first task a
/// link.
pub(super) fn cycles_are_staged() {
    let read = "A id:a dep:b\nB id:b";
    let looped = "A id:a dep:b\nB id:b dep:a";
    let [unlinked, granted] =
        ["A dep:b\nB id:b", "A dep:b id:t1\nB id:b dep:t1"];
    let [two, three] =
        ["", " dep:c"].map(|dep| format!("A id:a dep:b\nB id:b{dep}\nC id:c"));
    let round = &format!("{three} dep:a");
    let short = &format!("{three} dep:a dep:b");
    let twins = "A id:t\nB id:t dep:x\nX id:x dep:t";
    let swapped = "B id:t dep:x\nA id:t\nX id:x dep:t";
    let (same, gap) = ("\nT id:t dep:x\nX id:x dep:t", "\nX\n\nZ");
    let shifted = "A\nX\nH dep:h id:h\n\nZ";
    let pair = "T id:t dep:t\n\nT id:t dep:t";
    let three_twins = &format!("{pair}\nT id:t dep:t");
    let [over, half, open] =
        [("x ", "x "), ("", "x "), ("", "")].map(|(a, b)| {
            [" more", ""]
                .map(|more| format!("{a}A id:a dep:b{more}\n{b}B id:b dep:a"))
        });
    for (on, read, staged, path, want) in [
        (2, read, looped, &[2, 1, 2][..], None),
        (2, unlinked, granted, &[2, 1, 2], None),
        (2, read, &format!("{looped}\nC"), &[2, 1, 2], None),
        (3, &three, round, &[3, 1, 2, 3], None),
        (3, &three, short, &[3, 2, 3], None),
        (1, twins, swapped, &[2, 3, 2], None),
        (1, &format!("T id:t dep:x{same}"), same, &[2, 3, 2], None),
        (1, "x A id:a\nx B id:b dep:a", &over[1], &[1, 2, 1], None),
        (1, &open[1], &open[0], &[1, 2, 1], None),
        (1, &over[1], &over[0], &[1, 2, 1], Some("not the key's")),
        (1, &half[1], &half[0], &[1, 2, 1], Some("not the key's")),
        (2, read, looped, &[2, 1], Some("no cycle")),
        (2, &two, &three, &[2, 1, 2], Some("not staged")),
        (3, &three, round, &[3, 2, 1, 3], Some("not staged")),
        (1, twins, swapped, &[1, 3, 1], Some("not staged")),
        (3, &three, short, &[3, 1, 2, 3], Some("not shortest")),
        (2, looped, looped, &[2, 1, 2], Some("not the key's")),
        (1, read, looped, &[1, 2, 1], Some("not the key's")),
        (1, read, looped, &[2, 1, 2], Some("not the key's")),
        (2, unlinked, granted, &[1, 2, 1], Some("not the key's")),
        // moved down or up past its twin: not when the write added one
        (1, pair, pair, &[3, 3], None),
        (3, pair, pair, &[3, 3], None),
        (1, pair, three_twins, &[3, 3], Some("not staged")),
        // a blank row the write fills stands where it was, whatever blank
        // line the lines it adds put elsewhere
        (1, gap, "H dep:b id:b\nB id:b\nX\n\nZ", &[1, 1], None),
        (1, gap, shifted, &[1, 1], Some("not staged")),
    ] {
        let [read, staged] = [read, staged].map(|todo| both(todo, ""));
        let said = (0, &on_rows(path)[..], want);
        loop_held(&[(0, on - 1)], [&read; 2], Some(&staged), said);
    }
    // rewritten in place, the first as the second was
    let [read, staged] = ["", " dep:b"].map(|dep| {
        let todo = format!("A id:a{dep}\nA id:a dep:b{dep}\nB id:b dep:a");
        both(&todo, "")
    });
    let said = (0, &on_rows(&[1, 3, 1])[..], None);
    loop_held(&[(0, 0), (0, 1)], [&read; 2], Some(&staged), said);
}

/// A line a refused paste would have added is named by its words: the
/// line of the clipboard with them holds what it says. One a refused new
/// task would have is named by the place of its open field, and the line
/// typed there holds it, whatever the clipboard does.
pub(super) fn a_line_not_added_is_named_by_its_words(rows: &Rows) {
    let board = Board::default();
    board.set("A id:a id:b\nX id:c");
    let added = |shown, draft| {
        let mut press = press(rows, &[]);
        let name = lsty_core::errs::Name::on_screen(shown);
        let one = C::from(Hint::Words(Words::OneId));
        press.said = read([C::Of(name, O::AlreadyHasId("a".into())), one]);
        press.draft = draft;
        press.name_draft();
        let held = || echoes_held(&press, rows, &board);
        passes(held)
    };
    let pasted = |words: &str| added(Shown::Words(words.into()), None);
    assert!(pasted("A") && !pasted("X"));
    for (row, draft, want) in [
        (2, Some((2, "N id:a id:b")), true),
        (2, Some((2, "N id:b")), false),
        (2, Some((2, "A id:c")), false),
        (1, Some((2, "N id:a id:b")), false),
        (3, Some((2, "N id:a id:b")), false),
        (2, None, false),
    ] {
        assert_eq!(added(Shown::Row(row), draft), want, "{row} {draft:?}");
    }
    // a clause no refused commit says still names a row
    let mut press = press(rows, &[]);
    press.said = read([of(2, O::Reopened(None, None))]);
    press.draft = Some((2, "N id:a id:b"));
    press.name_draft();
    assert_eq!(press.said.clauses[0].name, Some(Name::Row(2)));
}

/// A loop of a new task a refused commit says is of the line typed in the
/// open field, named by its place, in the files the commit staged; nothing
/// opens it.
pub(super) fn cycles_of_a_new_task_are_staged() {
    let typed = "X with more words than a name shows id:x dep:b";
    let read_todo = both("B id:b dep:x", "");
    let staged = both(&format!("B id:b dep:x\n{typed}"), "");
    let shown: Rows = [(1, (0, 0))].into();
    let holds = |path: &[usize], draft| {
        let mut press = press(&shown, &[]);
        (press.files, press.staged) = ([&read_todo; 2], Some(&staged));
        press.draft = draft;
        let path = path.iter().map(|&n| row(n)).collect();
        press.said = read([C::Cycle(path, false)]);
        press.name_draft();
        let said = &press.said.clauses[0];
        let Kind::Cycle(cycle) = &said.kind else {
            panic!("{said:?} is no loop");
        };
        let held = || {
            cycle_in(&press, &shown, (said.name.as_ref(), &cycle.path));
            cycle_opens(&press, &shown, cycle);
        };
        passes(held)
    };
    assert!(holds(&[2, 1, 2], Some((2, typed))));
    for path in [&[1, 2, 1][..], &[2, 1], &[2, 2], &[3, 1, 3]] {
        assert!(!holds(path, Some((2, typed))), "{path:?}");
    }
    assert!(!holds(&[2, 1, 2], Some((2, "Y id:x dep:b"))));
    assert!(!holds(&[2, 1, 2], None));
}

/// An undo or a redo gives back the files before its step, or is refused for
/// a loop it staged with those files: not for one that stands on other
/// lines, nor for another reason, nor when it wrote or staged other files.
pub(super) fn steps_onto_a_loop_are_refused() {
    let done = "x R id:p dep:p";
    let [ring, apart, plain] = ["R id:p dep:p\nB", "R id:p dep:q\nB", "A\nB"];
    let archived = ["\nB", done];
    let linked = ["A id:a dep:b\nB id:b dep:a", done];
    let unlinked = ["A id:a\nB id:b dep:a", done];
    let [alone, twin, other] = [
        "\nH dep:b id:b",
        "Blocker id:b\nH dep:b id:b",
        "\nH dep:b id:b\nX",
    ]
    .map(|todo| [todo, ""]);
    let [first, below] = ["H dep:b id:b\n", "H dep:b id:b\nBlocker id:b"]
        .map(|todo| [todo, ""]);
    let [gone, left, more] =
        ["S id:s dep:s\nA", "A", "S id:s dep:s\nA\nX"].map(|todo| [todo, ""]);
    let [of_done, of_two, of_twin, of_first, itself] =
        [&[3, 3][..], &[1, 2, 1], &[2, 2], &[1, 1], &[0, 0]].map(Some);
    // the files before the step, those it left, those after the press, the
    // loop it said (none: that the list changed; row 0: the task S, by its
    // words) and the files it staged when not the first
    let rows = [
        ([ring, ""], archived, archived, of_done, None, true),
        ([ring, ""], archived, archived, None, None, false),
        ([ring, ""], archived, ["\n", done], of_done, None, false),
        ([apart, ""], archived, archived, of_done, None, false),
        // the loop of the done line, which the step leaves
        ([plain, done], archived, archived, of_done, None, false),
        // and one the step writes a line of beside it
        (linked, unlinked, unlinked, of_two, None, true),
        // the step takes a twin out, so the id leads to the line that waits
        // for it: not when it led there already
        (alone, twin, twin, of_twin, None, true),
        (first, below, below, of_first, None, false),
        // nor when it staged other files than the step gives back
        (alone, twin, twin, of_twin, Some(other), false),
        // it puts back a task that waits for itself, on no line until then
        (gone, left, left, itself, None, true),
        (gone, left, left, itself, Some(more), false),
    ];
    let shown: Rows = [(1, (0, 0)), (2, (0, 1)), (3, (1, 0))].into();
    let words = lsty_core::errs::Name::on_screen(Shown::Words("S".into()));
    for (back, left, after, path, staged, holds) in rows {
        let named = |&n| if n == 0 { words.clone() } else { row(n) };
        let why = path.map_or(C::Said(Fixed::ListChanged), |path| {
            C::Cycle(path.iter().map(named).collect(), true)
        });
        let files = [back, left, after, staged.unwrap_or(back)]
            .map(|[todo, done]| both(todo, done));
        let [before, now, wrote, staged] = files.each_ref();
        for (from, aim) in [Action::Undo, Action::Redo].into_iter().enumerate()
        {
            let mut steps = Steps::default();
            let mut press = press(&shown, &[]);
            steps.push(&press, ([1, 0], [before, now]), Default::default);
            steps.0.swap(0, from);
            press.aim = Some(aim);
            press.said = read([why.clone()]);
            (press.files, press.staged) = ([now, wrote], Some(staged));
            let held = step_held(&steps, &press, &shown, [0, 0]);
            assert_eq!(held, holds, "{aim:?} to {back:?} said {why:?}");
        }
    }
}

/// Whether an undo or a redo holds as `judge` reads it: the loop it said,
/// then the stacks, which are `stacks` long after it.
fn step_held(
    steps: &Steps,
    press: &Press<'_>,
    shown: &Rows,
    stacks: [usize; 2],
) -> bool {
    let loops = press.said.clauses.iter().filter_map(|c| {
        let Kind::Cycle(cycle) = &c.kind else {
            return None;
        };
        Some((c.name.as_ref(), &cycle.path[..]))
    });
    let held = || {
        loops.for_each(|said| cycle_in(press, shown, said));
        steps.held(press, (stacks, press.files), || heads(press, shown));
    };
    passes(held)
}

/// A refused step is dropped and what it did stays in the files: the steps
/// beneath it give them back but for that, those of the other stack as ever.
pub(super) fn steps_under_a_dropped_one_are_merged() {
    let shown = &Rows::new();
    let [start, once, twice, merged] =
        ["A\nB", "(A) A\nB", "(A) A\n(B) B", "A\n(B) B"]
            .map(|todo| both(todo, ""));
    for (redone, wrote, holds) in [
        (false, &merged, true),
        (true, &twice, true),
        (true, &merged, false),
    ] {
        let mut steps = Steps::default();
        let mut press = press(shown, &[]);
        steps.push(&press, ([1, 0], [&start, &once]), Default::default);
        steps.push(&press, ([2, 0], [&once, &twice]), Default::default);
        press.aim = Some(Action::Undo);
        let (read, stacks) = if redone {
            // the second undone, the first refused and dropped
            steps.push(&press, ([1, 1], [&twice, &once]), Default::default);
            steps.push(&press, ([0, 1], [&once, &once]), Default::default);
            press.aim = Some(Action::Redo);
            (&once, [1, 0])
        } else {
            // the second refused and dropped
            steps.push(&press, ([1, 0], [&twice, &twice]), Default::default);
            (&twice, [0, 1])
        };
        press.files = [read, wrote];
        let held = step_held(&steps, &press, shown, stacks);
        assert_eq!(held, holds, "redone {redone} to {wrote:?}");
    }
}

/// A loop a refused `reopen` says is of a task it took from the done file; it
/// is said of its first task, and nothing was written.
pub(super) fn cycles_of_a_reopen_are_staged() {
    let archived = both("A id:a dep:b", "x B id:b dep:a");
    let reopened = both("A id:a dep:b\nB id:b dep:a", "");
    let path = [Name::Done(1), Name::Row(1), Name::Done(1)];
    for (first, wrote, want) in [
        (0, &archived, None),
        (1, &archived, Some("no cycle")),
        (0, &reopened, Some("wrote")),
    ] {
        let said = (first, &path[..], want);
        loop_held(&[(1, 0)], [&archived, wrote], Some(&reopened), said);
    }
    // the loop was there, of the lines that moved up when the first left
    let round = "x C id:c dep:d\nx D id:d dep:c";
    let [read, left] = [both("", &format!("x B\n{round}")), both("B", round)];
    let path = [1, 3, 1].map(Name::Done);
    let said = (0, &path[..], Some("not staged"));
    loop_held(&[(1, 0)], [&read; 2], Some(&left), said);
}

/// A loop a refused `:dep 1 2 on 3` says is of the link from a task typed
/// before `on` to the one after it, on through the files as they are, by
/// the shortest path back.
pub(super) fn cycles_of_a_dep_are_in_the_files() {
    let dep = [(0, 0), (0, 1), (0, 2)];
    let files = both("A id:a\nB id:b\nC id:c dep:d dep:b\nD id:d dep:b", "");
    for (path, want) in [
        (&[2, 3, 2][..], None),
        (&[1, 3, 1], Some("not in the files")),
        (&[2, 3, 4, 2], Some("not shortest")),
        (&[3, 2, 3], Some("no staging")),
        (&[4, 3, 4], Some("no staging")),
    ] {
        loop_held(&dep, [&files; 2], None, (0, &on_rows(path), want));
    }
}

/// A list of tasks a message says, those a line waits for, by a refusal or a
/// stop, and those its loops lead back through, is in the order of the rows,
/// not of the lines; a task no row shows is after them.
pub(super) fn lists_are_in_row_order() {
    let files = both(
        "A id:a dep:w\nB id:b dep:w\nC id:c dep:w\nW id:w dep:a dep:b dep:c",
        "",
    );
    let shown: Rows = [(1, (0, 2)), (2, (0, 1)), (3, (0, 3))].into();
    let rows = |to: &[usize]| {
        let name = |&n: &usize| match n {
            0 => (Name::Id("a".into()), "A"),
            n => (Name::Row(n), ["C", "B"][n - 1]),
        };
        to.iter().map(name).collect::<Vec<_>>()
    };
    let holds = |to: &[usize]| {
        let mut press = press(&shown, &[(0, 3)]);
        (press.files, press.listed) = ([&files; 2], &files);
        let words = |(n, w): (Name, &str)| {
            (n, TaskWords::of(&Line::parse(w.as_bytes())))
        };
        let on = || rows(to).into_iter().map(|(n, _)| n).collect();
        let then = Some(Then::Undep(Name::Row(3), on()));
        let by = rows(to).into_iter().map(words).collect();
        let path = vec![Name::Row(3), Name::Id("a".into()), Name::Row(3)];
        let (blocks, cycle) = (
            Blocked {
                by,
                cycle: true,
                then: then.clone(),
            },
            Cycle {
                path,
                there: true,
                then,
            },
        );
        press.aim = Some(Action::ToggleStart);
        let held = || blocked(&press, &shown, &Name::Row(3), &blocks);
        let blocks = passes(held);
        press.aim = Some(Action::CyclePriority);
        let held = || cycle_opens(&press, &shown, &cycle);
        let opens = passes(held);
        let stops = [None, Some(Action::Redo)].map(|aim| {
            press.aim = aim;
            let stop = (&Name::Row(3), &on()[..], &Link::Stopped(None));
            let held = || waits_on(&press, &shown, stop);
            passes(held)
        });
        [blocks, opens, stops[0], stops[1]]
    };
    assert_eq!(holds(&[1, 2, 0]), [true; 4]);
    for to in [
        &[0, 2, 1][..],
        &[2, 1, 0],
        &[0, 1, 2],
        &[1, 2],
        &[1, 2, 2, 0],
    ] {
        assert_eq!(holds(to), [false; 4], "{to:?}");
    }
    unblocked_in_row_order();
}

/// The rows of `unblocked` rise, of a key and of its undo; a task no row
/// shows is after them.
fn unblocked_in_row_order() {
    for (to, holds) in [
        (&[1, 2, 0][..], true),
        (&[1, 0, 0], true),
        (&[2, 1, 0], false),
        (&[0, 1, 2], false),
        (&[1, 1, 2], false),
    ] {
        let name = |&n: &usize| if n == 0 { line(1, false) } else { row(n) };
        let said = read([C::Unblocked(to.iter().map(name).collect())]);
        for undo in [false, true] {
            let held = || crate::fuzzing::named_places(&said, undo).len();
            let held = passes(held);
            assert_eq!(held, holds, "{to:?}");
        }
    }
}

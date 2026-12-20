//! The checks of the `hints` property: what a refused key says of the
//! task it names, and that it writes nothing.

use lsty_core::errs::{After, Call, Verb};

use super::*;
use crate::fuzzing::{PromptKind, START, wrote_each};

/// A refusal of the selection is of the command the range the `:` line ran
/// with names, none with no range; a command of the list is named as
/// typed, and no inline one has its name.
pub(super) fn unselectable(rows: &Rows) {
    let refused = |ranged: Option<&str>| {
        let mut press = press(rows, &[]);
        press.said = read([C::TakesNoTasks("sort".into())]);
        press.ranged = ranged;
        let held = || echoes_held(&press, rows, &Board::default());
        catch_unwind(AssertUnwindSafe(held)).is_ok()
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
    let now_on = vec![C::Tail(Hint::NowOn("b".into(), vec![row(5)]))];
    let one = |said| vec![said];
    let holds = |said: &[C], aim, after| {
        let mut press = press(&behind, &[(0, 1)]);
        (press.files, press.aim) = ([&files, after], Some(aim));
        press.said = read(said.to_vec());
        let held = || echoes_held(&press, &rows, &Board::default());
        catch_unwind(AssertUnwindSafe(held)).is_ok()
    };
    // a kind no hint follows says none
    let one_id = C::Tail(Hint::Words(Words::OneId));
    let there_hinted = vec![fixed(2, Fixed::AlreadyThere), one_id];
    let stamp = |n| {
        let words = C::Tail(Hint::Words(Words::StampWord));
        vec![fixed(n, Fixed::StampByText), words]
    };
    let emptied = |n| {
        let del = Hint::Run(Call::test(Verb::Del, vec![row(n)], After::None));
        vec![fixed(n, Fixed::WouldBeEmpty), C::Tail(del)]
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
        catch_unwind(AssertUnwindSafe(held)).is_ok()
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
        |name: Option<Shown>, at, after, said: fn(Shown) -> Screen| {
            let (mut press, over) = (press(&rows, &[]), [at]);
            (press.closed, press.listed, press.over) = (name, &listed, &over);
            press.files = [&NONE, after];
            press.said = read([C::Screen(said(Shown::Row(1)))]);
            let held = || echoes_held(&press, &rows, &Board::default());
            catch_unwind(AssertUnwindSafe(held)).is_ok()
        };
    let table = [
        (
            shown.clone(),
            (0, 0),
            &NONE,
            Screen::Closed as fn(_) -> _,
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
        let s = said(Shown::Row(1));
        assert!(closed(name, at, after, said) == held, "{s:?} at {at:?}");
    }
}

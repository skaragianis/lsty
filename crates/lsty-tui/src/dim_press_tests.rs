//! A dim key against what it does: on an empty list, over every action, and
//! when the files have moved on from the list shown.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use lsty_core::{
    config::Config,
    keys::{Action, Mode},
};
use lsty_scripttest::holds;
use ratatui::{buffer::Buffer, layout::Rect};
use tempfile::TempDir;

use crate::{
    deps::Deps,
    focus::Focus,
    fuzzing::{
        ClauseKind, GATE, Gate, Is, KindName, KindName as K, Kinds, Lie, SEEN,
        Sub, Told, clause_kinds, hints_property, unchecked,
    },
    hints::dim,
    messages::Tone,
    model::Model,
    msg::{Cmd, Msg},
    test_util::{
        Board, alone, bound, cursor_text, deps, files, held_lock, hint_is,
        keys, model_of, started, workdir,
    },
};

const LOOK_AGAIN: &str = "the list changed — look again";

const NOT_UNDERWAY: &str = "1 is not underway; 2 is not underway";

/// `stop` has no default key.
const STOP_BOUND: &str = "[normal]\nstop = [\"<F9>\"]\n\
    [visual]\nstop = [\"<F9>\"]\n";

const BLOCKED: &str = "Blocker id:b\nA dep:b\nB dep:b\n";
const FREED: &str = "Blocker id:b\nA\nB\n";
const NO_BLOCKER: &str = "A dep:b\nB dep:b\n";
const CLOSED: &str = "x 2026-09-01 A\nx 2026-09-01 B\n";
const REOPENED: &str = "A\nB\n";

/// A list, the file that makes a key write over its first task, and the file
/// that leaves the key refused.
type Files = (&'static str, &'static str, &'static str);

const BLOCKS: Files =
    (BLOCKED, NO_BLOCKER, "New\nBlocker id:b\nA dep:b\nB dep:b\n");
const CLOSES: Files =
    (CLOSED, REOPENED, "New\nx 2026-09-01 A\nx 2026-09-01 B\n");
const CLAIMS: Files = (
    REOPENED,
    "A started:2026-09-29T0900Z owner:agent1\n\
     B started:2026-09-29T0900Z owner:agent1\n",
    "New\nA\nB\n",
);

const DATED: Files = (
    "A due:2026-09-29\nB due:2026-09-29\n",
    "A\nB due:2026-09-29\n",
    "New\nA due:2026-09-29\nB due:2026-09-29\n",
);

/// A dim key with the keys before it, whichever way it is refused.
type Key = (Action, &'static str, &'static str, Files);

const KEYS: [Key; 8] = [
    (Action::ToggleComplete, "x", "j", BLOCKS),
    (Action::ToggleStart, "t", "j", BLOCKS),
    (Action::ToggleStart, "t", "gg", CLOSES),
    (Action::Wontdo, "T", "gg", CLOSES),
    (Action::CyclePriority, "<C-a>", "gg", CLOSES),
    (Action::CyclePriorityBack, "<C-x>", "gg", CLOSES),
    (Action::Stop, "<F9>", "gg", CLAIMS),
    (Action::DueToday, "gD", "gg", DATED),
];

/// The keys of a selection, over an archived task, that no other row presses.
const OVER_ARCHIVED: [&str; 6] = ["J", "K", "gd", "gD", "gt", "gT"];

/// A list of `shown` after the keys `first`.
fn opened(shown: &str, first: &str) -> (TempDir, Model) {
    let dir = bound(shown, STOP_BOUND);
    let mut model = model_of(dir.path());
    keys(&mut model, first);
    (dir, model)
}

/// A list of `shown` with an archived task as its last row.
fn with_archived(shown: &str) -> (TempDir, Model) {
    let dir = bound(shown, STOP_BOUND);
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let config = Config {
        hidden_tasks: Vec::new(),
        ..alone()
    };
    let model = started(deps(dir.path(), config));
    (dir, model)
}

/// Replaces `from`, the first lines of the file, behind the list's back.
fn outside(dir: &Path, from: &str, to: &str) {
    let path = dir.join("todo.txt");
    let now = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(now.contains(from), "{now:?} has no {from:?}");
    fs::write(&path, now.replace(from, to)).unwrap_or_else(|e| panic!("{e}"));
}

/// `key` says to look again, over the files as they are.
fn looks_again(model: &mut Model, key: &str, name: &str) {
    keys(model, key);
    assert_eq!(model.message.text(), Some(LOOK_AGAIN), "{name}");
    let shown = model.snap.todo().to_bytes();
    assert_eq!(shown, files(&model.deps.cwd)[0], "{name}");
}

/// A dim key does nothing, whichever it is: after it the selection is as it
/// was, and `next` repeats `real` just as if the key had not been pressed.
#[test]
fn a_dim_press_leaves_the_selection_and_the_repeat_alone() {
    let check = |list: &str, real: &str, (first, key): (&str, &str), next| {
        let name = format!("{real}, {first}, {key} on {list:?}");
        let (dir, mut model) = with_archived(list);
        let (twin_dir, mut twin) = with_archived(list);
        keys(&mut model, real);
        keys(&mut twin, real);
        keys(&mut model, first);
        let (mode, selected) = (model.key_mode(), model.selected_rows());
        let before = files(dir.path());
        keys(&mut model, key);
        assert_eq!(files(dir.path()), before, "{name}");
        assert_eq!(model.message.tone, Tone::Alert, "{name}");
        assert_eq!(model.key_mode(), mode, "{name}");
        assert_eq!(model.selected_rows(), selected, "{name}");
        keys(&mut model, next);
        keys(&mut twin, next);
        assert_ne!(files(dir.path()), before, "{name}: repeated nothing");
        assert_eq!(files(dir.path()), files(twin_dir.path()), "{name}");
    };
    for (_, key, first, (shown, ..)) in KEYS {
        let selection = format!("gg{first}Vj");
        let list = format!("{shown}Mine\n");
        check(&list, "Gk<C-x>", (&selection, key), "<Esc>Gk.");
    }
    for key in OVER_ARCHIVED {
        check("A\nMine\n", "gg<C-x>", ("jVj", key), "<Esc>gg.");
    }
    for real in ["gg<C-x>", "ggVjJ<Esc>", "gggd2030-01-01<CR>"] {
        check("A\nB\nC\nD\n", real, ("G", "3."), "ggj.");
    }
    check("A\nB\nC\nD\n", "gg2gd2030-01-01<CR>", ("gg", "1."), "jj.");
    // A prompt's <CR> that changes nothing, over a count or a selection.
    let real = "gg3gt+x<CR>gg3gd2030-01-01<CR>Gk<C-x>";
    for way in [
        ("gg", "3gd2030-01-01<CR>"),
        ("ggVjj", "gt+x<CR>"),
        ("gg", "3gT+y<CR>"),
    ] {
        check("A\nB\nC\nD\n", real, way, "<Esc>gg.");
    }
}

/// Where the cursor ends up, and that the next press is on the task it is
/// on. Lines the outside changed drop a selection, as any reload does.
#[test]
fn the_press_after_a_look_again_is_on_the_task_under_the_cursor() {
    let rows = [
        // It changed: the cursor stays on it, replaced in place.
        (
            "j",
            "New\nBlocker id:b\nA +p\nB\n",
            "A +p",
            "New\nBlocker id:b\nx 2026-09-29 A +p\nB\n",
        ),
        // A counted row below it changed: the count is gone.
        (
            "gg2",
            "Blocker id:b\nA +p\nB\n",
            "Blocker id:b",
            "x 2026-09-29 Blocker id:b\nA +p\nB\n",
        ),
        // It went away: the next task has the cursor.
        (
            "j",
            "Blocker id:b\nB\n",
            "B",
            "Blocker id:b\nx 2026-09-29 B\n",
        ),
        // The lines of the selection changed: it ended, the cursor stayed.
        (
            "jVj",
            "Blocker id:b\nA +p\nB\n",
            "B",
            "Blocker id:b\nA +p\nx 2026-09-29 B\n",
        ),
        // All that was selected went away.
        (
            "jVj",
            "Blocker id:b\n",
            "Blocker id:b",
            "x 2026-09-29 Blocker id:b\n",
        ),
    ];
    for (first, to, under, want) in rows {
        let name = format!("{first} to {to:?}");
        let (dir, mut model) = opened(FREED, first);
        outside(dir.path(), FREED, to);
        let before = files(dir.path());
        looks_again(&mut model, "x", &name);
        hint_is(&model, Action::ToggleComplete, None, &name);
        assert_eq!(files(dir.path()), before, "{name}");
        assert_eq!(cursor_text(&model), under, "{name}");
        keys(&mut model, "x");
        assert_eq!(files(dir.path())[0], want.as_bytes(), "{name}");
    }
    // Lines that only shifted keep a selection, and a lit press is on them.
    let (dir, mut model) = opened(FREED, "jVj");
    outside(dir.path(), FREED, "New\nBlocker id:b\nA\nB\n");
    keys(&mut model, "x");
    let want = "New\nBlocker id:b\nx 2026-09-29 A\nx 2026-09-29 B\n";
    assert_eq!(files(dir.path())[0], want.as_bytes());
}

/// A count is for the press it was typed for, and the next one reads its
/// own, as the status line and the hints say.
#[test]
fn a_count_does_not_outlive_a_look_again() {
    for (second, want) in [("x", 1), ("2x", 2)] {
        let (dir, mut model) = opened(FREED, "j");
        outside(dir.path(), FREED, "Blocker id:b\nA +p\nB +p\n");
        looks_again(&mut model, "2x", second);
        assert_eq!(model.typed_count(), 0);
        keys(&mut model, second);
        let todo = files(dir.path())[0].clone();
        let done =
            todo.split(|&b| b == b'\n').filter(|l| l.starts_with(b"x "));
        assert_eq!(done.count(), want);
    }
}

/// Only the done file moved: the archived task under the cursor is gone, and
/// the key looks again over the task that took its place.
#[test]
fn a_press_after_a_change_to_the_done_file_alone_looks_again() {
    let dir = workdir("A\n");
    let done = dir.path().join("done.txt");
    fs::write(&done, "x 2026-09-01 Old\n").unwrap_or_else(|e| panic!("{e}"));
    let config = Config {
        hidden_tasks: Vec::new(),
        ..alone()
    };
    let mut model = started(deps(dir.path(), config));
    keys(&mut model, "G");
    fs::write(&done, "").unwrap_or_else(|e| panic!("{e}"));
    looks_again(&mut model, "x", "done file");
    hint_is(&model, Action::ToggleComplete, None, "done file");
    assert_eq!(cursor_text(&model), "A");
}

/// The list shows no task: `x` says nothing and reads nothing, whatever
/// the file now holds.
#[test]
fn a_press_on_an_empty_list_says_nothing() {
    for (shown, first, to) in [
        ("A\n", "/zzz<CR>", "A\nB\n"),
        ("", "", "A t:2099-01-01\n"),
        ("", "", "New\n"),
    ] {
        let (dir, mut model) = opened(shown, first);
        fs::write(dir.path().join("todo.txt"), to)
            .unwrap_or_else(|e| panic!("{e}"));
        keys(&mut model, "x");
        assert!(model.rows.is_empty(), "{to}");
        assert_eq!(model.message.text(), None, "{to}");
        assert_eq!(files(dir.path())[0], to.as_bytes());
    }
}

/// Emptied from outside, however it came about: the list is empty, the lit
/// key says the list changed, and nothing is written.
#[test]
fn a_press_on_a_list_emptied_outside_looks_again() {
    let (later, gone) = ("A t:2030-01-01\nB t:2030-01-01\n", "gone");
    for first in ["j", "jVj"] {
        for to in ["", later, gone] {
            let (dir, mut model) = opened(FREED, first);
            let todo = dir.path().join("todo.txt");
            if to == gone {
                fs::remove_file(&todo).unwrap_or_else(|e| panic!("{e}"));
            } else {
                fs::write(&todo, to).unwrap_or_else(|e| panic!("{e}"));
            }
            let before = files(dir.path());
            let name = format!("{first} to {to:?}");
            looks_again(&mut model, "x", &name);
            assert!(model.rows.is_empty(), "{name}");
            assert_eq!(model.key_mode(), Mode::Normal, "{name}");
            assert_eq!(files(dir.path()), before, "{name}");
            assert_eq!(model.file_exists(), to != gone, "{name}");
        }
    }
}

/// A key that cannot write does not wait for the lock, and what it says is
/// true of the list still shown, though the files now let it write.
#[test]
fn a_refused_press_does_not_wait_for_a_held_lock() {
    let done = Some("1 is done — x reopens it");
    let blocked = "task 2 is blocked by 1 (Blocker) — finish what it waits \
                   for first";
    let by_x = Some(&*format!("{blocked}, or use :do --ignore-blocked"));
    let blocked = Some(blocked);
    for (shown, first, to, key, says) in [
        (CLOSED, "gg", REOPENED, "T", done),
        ("", "", "New\n", "x", None),
        ("", "", "New\n", "dd", None),
        (BLOCKED, "jVj", NO_BLOCKER, "x", by_x),
        (BLOCKED, "j", FREED, "t", blocked),
        (REOPENED, "ggVj", CLAIMS.1, "<F9>", Some(NOT_UNDERWAY)),
        (CLOSED, "gg", REOPENED, "<C-a>", done),
        (CLOSED, "gg", REOPENED, "<C-x>", done),
    ] {
        let dir = bound(shown, STOP_BOUND);
        let config = Config {
            lock_timeout: Duration::from_secs(10),
            ..alone()
        };
        let mut model = started(deps(dir.path(), config));
        keys(&mut model, first);
        let rows = model.rows.len();
        fs::write(dir.path().join("todo.txt"), to)
            .unwrap_or_else(|e| panic!("{e}"));
        let mut held = held_lock(dir.path());
        let start = Instant::now();
        keys(&mut model, key);
        assert!(start.elapsed() < Duration::from_secs(5), "{key}: waited");
        assert_eq!(model.message.text(), says, "{key}");
        assert_eq!(model.rows.len(), rows, "{key}: the list as it was");
        assert_eq!(files(dir.path())[0], to.as_bytes(), "{key}");
        held.release().unwrap_or_else(|e| panic!("{}", e.message()));
    }
}

/// All a press can change, but for what it says, taken off before this.
type Seen = ([Vec<u8>; 2], Buffer, Focus, Mode, String, bool, usize);

fn seen(dir: &Path, model: &Model, size: (u16, u16), opened: usize) -> Seen {
    let field = model.edit.is_some() || model.line.is_some();
    let mut drawn = Buffer::empty(Rect::new(0, 0, size.0, size.1));
    model.draw(&mut drawn);
    (
        files(dir),
        drawn,
        model.focus,
        model.key_mode(),
        format!("{:?}", model.clip),
        field,
        opened,
    )
}

/// What a walk presses every action over: the config, the width and the
/// list with the keys before it.
type Place = (Config, u16, &'static str, &'static str);

const TAGGED: &str = "A +p @c\nB +q @d\n";

fn with_panels() -> Config {
    Config {
        show_sidebar: true,
        show_detail: true,
        ..alone()
    }
}

fn no_sidebar() -> Config {
    Config {
        show_detail: true,
        ..alone()
    }
}

fn the_empty_lists() -> Vec<Place> {
    let mut places = Vec::new();
    for (config, width) in [
        (with_panels(), 120),
        (with_panels(), 60),
        (no_sidebar(), 120),
        (no_sidebar(), 60),
        (alone(), 120),
    ] {
        places.push((config.clone(), width, "", ""));
        places.push((config, width, TAGGED, "/zzz<CR>"));
    }
    places
}

fn the_panels() -> Vec<Place> {
    let at = |first| (with_panels(), 120, TAGGED, first);
    vec![
        at("/zzz<CR><C-w>3"),
        at("/zzz<CR><C-w>4"),
        at("/zzz<CR><C-w>5"),
        at("<C-w>2"),
        at("<C-w>3"),
        at("<C-w>4"),
        at("<C-w>5"),
    ]
}

/// Actions that have no default key, by mode.
const UNBOUND: &str = "[normal]\nstop = [\"<F9>\"]\n\
    more_rows = [\"<F7>\"]\nfewer_rows = [\"<F8>\"]\n[detail]\n\
    cycle_sort = [\"<F10>\"]\n\
    enter_visual = [\"<F11>\"]\nfocus_right = [\"<F12>\"]\n";

/// A model of `place`, and the folder it is of.
fn walked(place: &Place) -> (TempDir, Model, Rc<Cell<usize>>) {
    let (config, width, todo, first) = place.clone();
    let dir = bound(todo, UNBOUND);
    let opened = Rc::new(Cell::new(0));
    let runs = Rc::clone(&opened);
    let deps = Deps {
        clipboard: Box::new(Board::default()),
        opener: Box::new(move |_| {
            runs.set(runs.get() + 1);
            Ok(())
        }),
        ..deps(dir.path(), config)
    };
    let mut model = started(deps);
    model.update(Msg::Resize(width, 24));
    keys(&mut model, first);
    (dir, model, opened)
}

/// Each action as its hint would show over `place`, pressed by its first
/// key, with what it did. `None` for an action that has no key where the
/// place is.
fn walk(place: &Place, action: Action) -> Option<(bool, bool, bool)> {
    let (dir, mut model, opened) = walked(place);
    let key =
        (*model.deps.keys.keys(model.key_mode(), action).first()?).to_owned();
    let size = (place.1, 24);
    let is_dim = dim(model.answers()(action));
    model.message.put(Vec::new(), false);
    let before = seen(dir.path(), &model, size, opened.get());
    let cmds = keys(&mut model, &key);
    let said = model.message.text().is_some();
    model.message.put(Vec::new(), false);
    let after = seen(dir.path(), &model, size, opened.get());
    let ran = cmds.iter().any(|cmd| {
        !matches!(
            cmd,
            Cmd::After {
                msg: Msg::Expire(_),
                ..
            }
        )
    });
    Some((is_dim, before != after || ran, said))
}

/// Lit on an empty list, and pressing shows nothing: `<Esc>` has a hint only
/// while a filter step can be taken back.
const LIT_AND_UNSEEN: [Action; 1] = [Action::UndoFilter];

/// Lit on an empty list, and pressing only says why not.
const SAYS_WHY_NOT: [Action; 3] =
    [Action::PasteBelow, Action::PasteAbove, Action::ClearFilters];

#[test]
fn on_an_empty_list_a_key_is_dim_when_it_does_nothing() {
    let mut pressed = 0;
    let mut wrong = Vec::new();
    for place in the_empty_lists() {
        for &action in Action::ALL {
            let Some((is_dim, changed, said)) = walk(&place, action) else {
                continue;
            };
            pressed += 1;
            let at = (action.to_string(), place.1, place.2, place.3);
            if is_dim && changed {
                wrong.push(format!("dim and acts: {at:?}"));
            }
            let unseen = LIT_AND_UNSEEN.contains(&action);
            if is_dim && unseen {
                wrong.push(format!("dim and acts unseen: {at:?}"));
            }
            let says = said && SAYS_WHY_NOT.contains(&action);
            if !is_dim && !changed && !says && !unseen {
                wrong.push(format!("lit and does nothing: {at:?} {said}"));
            }
        }
    }
    assert!(pressed > 720, "{pressed}");
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn in_a_panel_no_key_that_works_is_dim() {
    let mut wrong = Vec::new();
    for place in the_panels() {
        for &action in Action::ALL {
            if let Some((true, true, _)) = walk(&place, action) {
                wrong.push(format!("{action}: {:?}", place.3));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Each kind of clause the seeds make, and the classes of the keys that say
/// it (`write`, `refused`, `undo`, `redo`): what the seeds hold.
const SEEDED: [(ClauseKind, &str); 39] = [
    ((K::Added, None), "write undo redo"),
    ((K::Back, None), "write redo"),
    ((K::Blocked, None), "refused"),
    // `a dependent of b changed since`: a paste over one edited behind
    ((K::ChangedSince, None), "write"),
    // refused: `gt k:v` again on a task an agent claims
    ((K::Claim, None), "write undo redo"),
    ((K::Closed, None), "refused"),
    ((K::Count, None), "write refused undo redo"),
    ((K::Cycle, None), "refused"),
    ((K::Deleted, None), "write undo redo"),
    ((K::Echo, None), "write refused undo redo"),
    ((K::Edited, None), "write undo redo"),
    // a stop on a line of only claim words
    ((K::Emptied, None), "refused"),
    ((K::Finished, None), "write undo redo"),
    // `a dependent of b is gone`: a paste over one taken out behind
    ((K::Gone, None), "write"),
    ((K::Followed, None), "write"),
    ((K::InBoth, None), "write undo"),
    ((K::Is, Some(Sub::Is(Is::Done))), "refused"),
    ((K::Is, Some(Sub::Is(Is::Archived))), "refused"),
    ((K::Left, None), "write"),
    ((K::Loop, None), "write undo redo"),
    ((K::Moved, None), "write undo redo"),
    ((K::Names, None), "write undo redo"),
    ((K::NextAdded, None), "write"),
    ((K::NoTask, None), "refused undo"),
    ((K::NowOn, None), "undo"),
    // `some are done`, `all are done`, `already due today`, `no link`
    ((K::Over, None), "refused"),
    ((K::Renew, None), "refused"),
    ((K::Reopened, None), "write undo redo"),
    ((K::Series, None), "write"),
    ((K::Stack, None), "write undo redo"),
    ((K::Stale, None), "refused undo redo"),
    ((K::Told, None), "refused undo redo"),
    ((K::Twins, None), "write refused undo redo"),
    ((K::Unkept, None), "write"),
    ((K::Unrestored, None), "write"),
    ((K::Unselectable, None), "refused"),
    // `2 is already there`, the stamp a text edit can't change
    ((K::Unwritten, None), "refused"),
    ((K::Waits, None), "write refused undo redo"),
    ((K::Yours, None), "write redo"),
];

/// The kinds of clause no seed makes, each with why: only those no pass
/// checks.
const NEVER: [(KindName, &str); 1] =
    [(K::Unmade, "said of no key or text the fuzz types")];

/// The lies the checks do not refuse yet, on some press of a seed, by the
/// kind of clause they changed; each with the part of the work that holds
/// it.
const UNHELD: [(Lie, KindName); 53] = [
    // A3 row 1
    (Lie::AllDoneOverNone, K::Over),
    (Lie::DueTodayOverNone, K::Over),
    (Lie::NoLinkOverNone, K::Over),
    // A3 row 3
    (Lie::NotDatesAsNotValid, K::Unkept),
    // A3 row 4
    (Lie::IsDoneAsAlreadyThere, K::Is),
    (Lie::IsDoneAsStampByText, K::Is),
    (Lie::AlreadyThereAsAlreadyAtTop, K::Unwritten),
    // A3 row 5
    (Lie::IsDoneAsWouldBeEmpty, K::Is),
    // A3 row 6
    (Lie::ClosedAsArchived, K::Closed),
    (Lie::ArchivedAsNoId, K::Closed),
    (Lie::NoIdAsIdFindsNone, K::Closed),
    // A3 row 8
    (Lie::UnblockedAsRelinked, K::Names),
    (Lie::RelinkedAsUnblocked, K::Names),
    // A3 row 9
    (Lie::ClaimWasAsTakenOver, K::Claim),
    // A3 row 10
    (Lie::StartedAsStartedBy, K::Echo),
    // A3 row 11
    (Lie::AddedHow, K::Added),
    (Lie::AddedText, K::Added),
    (Lie::AddedId, K::Added),
    // A3 row 12
    (Lie::NextAddedDue, K::NextAdded),
    // A3 row 13
    (Lie::FollowedId, K::Followed),
    // A3 row 14
    (Lie::MovedAsBack, K::Moved),
    // A3 row 15
    (Lie::PastedFirst, K::Count),
    (Lie::PastedSecond, K::Count),
    // A3 row 19
    (Lie::PassDue, K::Echo),
    // A3 row 20
    (Lie::RunVerb, K::Echo),
    (Lie::RunVerb, K::Emptied),
    (Lie::RunVerb, K::Is),
    (Lie::RunAfter, K::Echo),
    (Lie::RunAfter, K::Emptied),
    (Lie::RunAfter, K::Is),
    (Lie::HintWords, K::Unwritten),
    // the reason after a refused second id
    (Lie::HintWords, K::Echo),
    // A3, rows of their own: the id was, the holder, the command typed
    (Lie::IsNowIdWas, K::Echo),
    (Lie::StoppedHolder, K::Waits),
    (Lie::TakesNoTasksCommand, K::Unselectable),
    // A3, a write's echo: a stop said as a delete, and moved as changed
    (Lie::StoppedAsDeleted, K::Echo),
    (Lie::TasksMovedAsChanged, K::Count),
    // B: the undo word said as the redo's, and back
    (Lie::WayAs, K::Told),
    // D
    (Lie::NameId, K::Added),
    (Lie::NameId, K::Echo),
    (Lie::NameId, K::Emptied),
    (Lie::NameId, K::Finished),
    (Lie::NameId, K::Is),
    (Lie::NameId, K::Left),
    (Lie::NameId, K::Reopened),
    (Lie::NameId, K::Unwritten),
    (Lie::NameRow, K::Added),
    (Lie::NameRow, K::Echo),
    (Lie::NameRow, K::Emptied),
    (Lie::NameRow, K::Finished),
    (Lie::NameRow, K::Followed),
    (Lie::NameRow, K::Is),
    // a dependent said changed since, for another that did
    (Lie::NameRow, K::Left),
];

/// [`hints_property`] of the next seed.
fn seeded(data: &[u8]) {
    GATE.with_borrow_mut(|gate| gate.as_mut().map(|g| g.seed += 1));
    hints_property(data);
}

/// A run of keys, the file sometimes changed behind the list, each key
/// against its hint, over the seeds of the fuzz target; the kinds of clause
/// they make, as `SEEDED` says, and every other kind in `NEVER`. Each lie
/// of what a key said is refused, but those of `UNHELD`, and each is said;
/// each clause a check holds has a lie ([`lies`]).
#[test]
fn every_key_of_a_seed_does_what_its_hint_says() -> io::Result<()> {
    SEEN.set(Some(Kinds::new()));
    GATE.set(Some(Gate::default()));
    holds("hints", 56, seeded)?;
    let seen = SEEN.take().unwrap_or_default();
    let gate = GATE.take().unwrap_or_default();
    lies_refused(&gate);
    let table: Kinds = (SEEDED.iter())
        .flat_map(|(key, classes)| classes.split(' ').map(|c| (*key, c)))
        .collect();
    let new: Vec<_> = seen.difference(&table).collect();
    let lost: Vec<_> = table.difference(&seen).collect();
    assert!(
        new.is_empty() && lost.is_empty(),
        "new {new:?}, lost {lost:?}"
    );
    let made: BTreeSet<_> = seen.iter().map(|(key, _)| *key).collect();
    for (key, why) in NEVER {
        assert!(unchecked().any(|k| k == key), "{key:?} is checked");
        assert!(made.iter().all(|m| m.0 != key), "{key:?} is seen: {why}");
    }
    let never = |key: &ClauseKind| NEVER.iter().any(|(k, _)| *k == key.0);
    let unlisted: Vec<_> = clause_kinds()
        .filter(|k| !made.contains(k) && !never(k))
        .collect();
    assert!(unlisted.is_empty(), "in no table: {unlisted:?}");
    Ok(())
}

/// Each lie the `gate` saw was refused, by the checks or by the reader,
/// but those of `UNHELD`, each of which survived; and each lie of each kind
/// was judged on some press, not only made in the truth's words.
fn lies_refused(gate: &Gate) {
    let of = |(lie, kind, _): &Told| (*lie, kind.0);
    let unheld = |told: &Told| UNHELD.contains(&of(told));
    let new: Vec<_> = gate.survived.iter().filter(|s| !unheld(&s.0)).collect();
    assert!(new.is_empty(), "survived: {new:?}");
    let survived: BTreeSet<_> =
        gate.survived.iter().map(|s| of(&s.0)).collect();
    let stale: Vec<_> =
        UNHELD.iter().filter(|u| !survived.contains(u)).collect();
    assert!(stale.is_empty(), "refused: {stale:?}");
    let mut judged = BTreeMap::<_, usize>::new();
    for (told, [refused, unread, survived, _]) in &gate.said {
        *judged.entry(of(told)).or_default() += refused + unread + survived;
    }
    let dead: Vec<_> = judged.iter().filter(|(_, n)| **n == 0).collect();
    assert!(dead.is_empty(), "made, never judged: {dead:?}");
}

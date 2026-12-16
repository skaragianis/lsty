//! A dim key against what it does: on an empty list, over every action, and
//! when the files have moved on from the list shown.

use std::{
    cell::Cell,
    collections::BTreeSet,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use lsty_core::{
    config::Config,
    keys::{Action, Mode},
};
use lsty_scripttest::{holds_each, seeds};
use ratatui::{buffer::Buffer, layout::Rect};
use tempfile::TempDir;

use crate::{
    deps::Deps,
    focus::Focus,
    fuzzing::{
        ClauseKind, GATE, Gate, Is, KindName, KindName as K, Kinds, Lie, Over,
        Pair, SEEN, Sub, Told, Unkept, clause_kinds, hints_property,
        unchecked,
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
const SEEDED: [(ClauseKind, &str); 44] = [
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
    ((K::Over, Some(Sub::Over(Over::SomeDone))), "refused"),
    ((K::Over, Some(Sub::Over(Over::SomeArchived))), "refused"),
    ((K::Over, Some(Sub::Over(Over::AllDone))), "refused"),
    ((K::Over, Some(Sub::Over(Over::DueToday))), "refused"),
    ((K::Over, Some(Sub::Over(Over::NoLink))), "refused"),
    ((K::Renew, None), "refused"),
    ((K::Reopened, None), "write undo redo"),
    ((K::Series, None), "write"),
    ((K::Stack, None), "write undo redo"),
    ((K::Stale, None), "refused undo redo"),
    ((K::Told, None), "refused undo redo"),
    ((K::Twins, None), "write refused undo redo"),
    ((K::Unkept, Some(Sub::Unkept(Unkept::Dates))), "write"),
    ((K::Unkept, Some(Sub::Unkept(Unkept::Valid))), "write"),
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
const UNHELD: [(Lie, KindName); 49] = [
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

/// The pairs of a lie and the kind of clause it changes that a key makes
/// without any press judging it, each with why.
const UNSAID: [(Pair, &str); 1] = [(
    (Lie::PastedThird, K::Count),
    "the words leave the third number out but of a join",
)];

/// The seeds that, together, make each kind of `SEEDED`, judge each pair
/// of `UNSAID` and let each of `UNHELD` survive: the rest are replayed in
/// the shards, each once. Sorted.
const WITNESSES: [&str; 46] = [
    "a-blocker-in-both-files-is-its-open-todo-copy",
    "a-dep-on-a-task-whose-id-lsty-may-not-write-names-its-line-to-renew",
    "a-field-dep-on-a-renewed-twin-says-the-line-its-old-dep-followed-to",
    "a-field-save-that-renews-a-twin-id-writes-each-line-that-waited-for-it",
    "a-key-twin-refusal-names-every-other-row",
    "a-loop-through-a-done-task-is-refused-and-said-when-it-comes-back",
    "a-paste-after-a-refused-redo-reads-the-dependent-as-the-undo-left-it",
    "a-paste-of-a-line-put-back-behind-the-list-relinks-nothing",
    "a-paste-over-a-dependent-the-list-archived-behind-a-line-taken-out-says-it-gone",
    "a-paste-undone-and-pasted-again-relinks-a-dependent-of-two-copies-on-ids-held",
    "a-prompt-after-an-outside-edit-writes-only-its-own-tasks-and-a-dep-on-a-twin-names-the-id-it-gave",
    "a-rec-typed-that-is-no-recurrence-is-said-not-valid",
    "a-redo-names-a-finished-move-where-its-task-is-now",
    "a-redo-says-no-claim-note-of-its-step-again",
    "a-redo-that-would-link-a-twin-refuses",
    "a-refused-paste-names-the-line-it-would-add-by-its-words",
    "a-refused-undo-of-the-cut-keeps-its-dependents",
    "a-task-done-with-a-bad-rec-says-no-next-occurrence",
    "a-twin-refusal-names-the-row-shown-1",
    "a-visual-move-counts-the-tasks-moved-and-set-refuses-the-selection",
    "an-undo-of-a-cut-self-loop-beside-an-outside-twin-brings-back-its-loop",
    "an-undo-of-a-put-back-says-it-again",
    "an-undo-of-an-edit-keeps-the-cut",
    "an-undo-says-a-move-a-key-finished-as-the-line-of-its-task",
    "an-undo-says-no-next-task-of-a-recurring-one-it-took-back",
    "an-undo-that-would-twin-an-id-another-writer-typed-meanwhile-is-refused",
    "an-undone-undep-says-no-task-for-an-id-another-writer-took-off",
    "colon-id-of-a-done-copy-acts-on-todo",
    "delete-names-the-claim-it-removed",
    "due-on-a-range-counts-those-already-due",
    "due-today-over-a-done-task-is-refused",
    "due-today-sets-then-refuses",
    "esc-after-a-refused-commit-drops-the-edit-as-a-cancel",
    "go-renews-the-id-of-a-task-it-finds-none-by",
    "redo-of-a-move-beside-a-twin-names-its-line",
    "reopen-says-back-to-the-agent-that-started-it",
    "reopen-stops-a-dependent-claimed-by-an-agent",
    "seed-05",
    "seed-11",
    "seed-18",
    "seed-35",
    "stale-refusal-of-a-changed-line",
    "unblocked-names-after-an-outside-edit",
    "undep-of-a-task-that-does-not-wait-says-so",
    "undo-of-a-takeover-keeps-the-claim-note",
    "undo-of-an-add-without-an-id-names-its-row",
];

/// The most seeds a shard replays: a shard stays far from the time limit.
const PER_SHARD: usize = 24;

/// The table of `SEEDED`, a kind and a class each.
fn table() -> Kinds {
    (SEEDED.iter())
        .flat_map(|(key, classes)| classes.split(' ').map(|c| (*key, c)))
        .collect()
}

/// [`hints_property`] of one seed: every key of it is checked against its
/// hint, each lie of what a key said is judged on its press, and each
/// clause a check holds has a lie ([`lies`]). Fails when the seed makes a
/// kind the `table` lacks, or a lie it does not judge but `UNSAID` says, or
/// one that survives but `UNHELD` says; else gives the kinds it made, the
/// lies it judged and those that survived.
fn replay(
    data: &[u8],
    table: &Kinds,
) -> (Kinds, BTreeSet<Pair>, BTreeSet<Pair>) {
    SEEN.set(Some(Kinds::new()));
    GATE.set(Some(Gate::default()));
    hints_property(data);
    let seen = SEEN.take().unwrap_or_default();
    let gate = GATE.take().unwrap_or_default();
    let new: Vec<_> = seen.difference(table).collect();
    assert!(
        new.is_empty(),
        "new {new:?}: add it to SEEDED and this seed to WITNESSES"
    );
    let judged = gate.judged();
    let unsaid: BTreeSet<_> = UNSAID.iter().map(|(pair, _)| *pair).collect();
    let made = gate.made();
    let dead: Vec<_> = (made.difference(&judged))
        .filter(|pair| !unsaid.contains(pair))
        .collect();
    assert!(dead.is_empty(), "made, not judged on this seed: {dead:?}");
    let of = |((lie, kind, _), _): &(Told, String)| (*lie, kind.0);
    let new: Vec<_> = (gate.survived.iter())
        .filter(|s| !UNHELD.contains(&of(s)))
        .collect();
    assert!(new.is_empty(), "survived: {new:?}");
    (seen, judged, gate.survived.iter().map(of).collect())
}

/// The seeds of `WITNESSES` and the others.
type Split = (Vec<PathBuf>, Vec<PathBuf>);

fn split() -> io::Result<Split> {
    let (witnesses, rest): (Vec<_>, Vec<_>) =
        (seeds("hints", 56)?).into_iter().partition(|file| {
            let name = file.file_name().and_then(OsStr::to_str);
            name.is_some_and(|n| WITNESSES.contains(&n))
        });
    let missing = WITNESSES.iter().find(|n| {
        witnesses.len() != WITNESSES.len()
            && !witnesses
                .iter()
                .any(|f| f.file_name() == Some(OsStr::new(n)))
    });
    let name = missing.unwrap_or(&"");
    assert!(missing.is_none(), "witness {name} is no seed");
    Ok((witnesses, rest))
}

/// The seeds of the rest that are the `at`th of every `SHARDS`.
fn shard(at: usize) -> io::Result<()> {
    let rest = split()?.1;
    let past = rest.len();
    assert!(
        past <= SHARDS * PER_SHARD,
        "{past} seeds past the shards: add a shard"
    );
    let mine: Vec<_> = rest.into_iter().skip(at).step_by(SHARDS).collect();
    let table = table();
    holds_each(&mine, |data| {
        replay(data, &table);
    })
}

macro_rules! shards {
    ($($name:ident $at:literal)*) => {
        const SHARDS: usize = [$($at),*].len();
        const _: () = {
            let at = [$($at),*];
            let mut i = 0;
            while i < at.len() {
                assert!(at[i] == i, "the shards are 0.. in order");
                i += 1;
            }
        };
        $(
            #[test]
            fn $name() -> io::Result<()> {
                shard($at)
            }
        )*
    };
}

shards! {
    every_key_of_a_seed_does_what_its_hint_says_00 0
    every_key_of_a_seed_does_what_its_hint_says_01 1
    every_key_of_a_seed_does_what_its_hint_says_02 2
    every_key_of_a_seed_does_what_its_hint_says_03 3
    every_key_of_a_seed_does_what_its_hint_says_04 4
    every_key_of_a_seed_does_what_its_hint_says_05 5
    every_key_of_a_seed_does_what_its_hint_says_06 6
    every_key_of_a_seed_does_what_its_hint_says_07 7
    every_key_of_a_seed_does_what_its_hint_says_08 8
    every_key_of_a_seed_does_what_its_hint_says_09 9
    every_key_of_a_seed_does_what_its_hint_says_10 10
    every_key_of_a_seed_does_what_its_hint_says_11 11
    every_key_of_a_seed_does_what_its_hint_says_12 12
    every_key_of_a_seed_does_what_its_hint_says_13 13
    every_key_of_a_seed_does_what_its_hint_says_14 14
    every_key_of_a_seed_does_what_its_hint_says_15 15
    every_key_of_a_seed_does_what_its_hint_says_16 16
    every_key_of_a_seed_does_what_its_hint_says_17 17
    every_key_of_a_seed_does_what_its_hint_says_18 18
    every_key_of_a_seed_does_what_its_hint_says_19 19
    every_key_of_a_seed_does_what_its_hint_says_20 20
    every_key_of_a_seed_does_what_its_hint_says_21 21
    every_key_of_a_seed_does_what_its_hint_says_22 22
    every_key_of_a_seed_does_what_its_hint_says_23 23
}

/// What the seeds make, over the witnesses: every kind of `SEEDED`, every
/// pair of `UNSAID` judged, and each of `UNHELD` survives; and what no seed
/// can show: every kind of clause is in `SEEDED` or `NEVER`, and no `NEVER`
/// kind is in `SEEDED`.
#[test]
fn the_witness_seeds_make_every_kind_and_judge_every_lie() -> io::Result<()> {
    assert!(
        WITNESSES.windows(2).all(|w| w[0] < w[1]),
        "WITNESSES is sorted, without duplicates"
    );
    for (key, why) in NEVER {
        assert!(unchecked().any(|k| k == key), "{key:?} is checked");
        let made = SEEDED.iter().any(|(k, _)| k.0 == key);
        assert!(!made, "{key:?} is seen: {why}");
    }
    let never = |key: &ClauseKind| NEVER.iter().any(|(k, _)| *k == key.0);
    let unlisted: Vec<_> = clause_kinds()
        .filter(|k| !SEEDED.iter().any(|(s, _)| s == k) && !never(k))
        .collect();
    assert!(unlisted.is_empty(), "in no table: {unlisted:?}");
    let table = table();
    let (mut seen, mut judged) = (Kinds::new(), BTreeSet::new());
    let mut survived = BTreeSet::new();
    holds_each(&split()?.0, |data| {
        let (kinds, lies, kept) = replay(data, &table);
        seen.extend(kinds);
        judged.extend(lies);
        survived.extend(kept);
    })?;
    let stale: Vec<_> =
        UNHELD.iter().filter(|u| !survived.contains(u)).collect();
    assert!(stale.is_empty(), "refused, or no witness of it: {stale:?}");
    let lost: Vec<_> = table.difference(&seen).collect();
    assert!(lost.is_empty(), "lost {lost:?}: add a seed to WITNESSES");
    for (pair, why) in UNSAID {
        assert!(
            judged.contains(&pair),
            "{pair:?} is judged by no witness: {why}"
        );
    }
    Ok(())
}

//! The checks of the clauses that say a task waits for others or not, or
//! that a `dep:` would close a cycle. Each names tasks by the list shown
//! after the key (its rows `now`), as every message does.

use lsty_core::{keys::Action, todotxt::Line};

use super::{Files, Link, Name, Press, Rows, id_at, line_at, line_named};

/// The line of a task: a file and a line number.
type Spot = (usize, usize);

/// The hint after the prerequisites of a blocked task a start found.
const START_HINT: &str = " — finish what it waits for first";

/// Whether the line `at` of `files` has a `dep:` on the task of `id`.
fn waits_for(files: &Files, at: Spot, id: Option<&str>) -> bool {
    let line = Line::parse(line_at(files, at).unwrap_or_default());
    id.is_some_and(|id| line.tags().deps.contains(&id.as_bytes()))
}

/// The lines that block the line `at`, in the order of its `dep:` tags:
/// for each, the first line of its `id:`, the todo file's first, when that
/// line is open, with the id it is found by.
fn open_blockers(files: &Files, at: Spot) -> Vec<(Spot, String)> {
    let line = Line::parse(line_at(files, at).unwrap_or_default());
    let first = |id: &[u8]| {
        (0..files.len()).find_map(|file| {
            let mut lines = files[file].split(|b| *b == b'\n');
            Some((
                file,
                lines.position(|l| Line::parse(l).tags().id == Some(id))?,
            ))
        })
    };
    let open = |at: &Spot| {
        line_at(files, *at).is_some_and(|l| !Line::parse(l).is_done())
    };
    let id = |d: &[u8]| String::from_utf8_lossy(d).into_owned();
    let deps = line.tags().deps.into_iter();
    deps.filter_map(|d| Some((first(d).filter(open)?, id(d))))
        .collect()
}

/// Whether the line `at` waits for an open task.
pub(super) fn blocked_at(files: &Files, at: Spot) -> bool {
    !open_blockers(files, at).is_empty()
}

/// Whether a path of open prerequisites leads from the line `at` back to it.
fn in_cycle(files: &Files, at: Spot) -> bool {
    let spots = |at| open_blockers(files, at).into_iter().map(|(b, _)| b);
    let (mut seen, mut next) = (Vec::new(), spots(at).collect::<Vec<_>>());
    while let Some(b) = next.pop() {
        if b == at {
            return true;
        }
        if !seen.contains(&b) {
            seen.push(b);
            next.extend(spots(b));
        }
    }
    false
}

/// A clause that says the task `task` waits for others or not. `now`,
/// `already` (`waits`) and `no longer`, `does not` (not `waits`): its line
/// after has a `dep:` on each task named exactly when it `waits`, and its
/// line before had one exactly when it says (`had`). `stopped: waits for`:
/// its line after has the `dep:`. A `now` names no task but itself.
pub(super) fn waits_on(
    press: &Press<'_>,
    now: &Rows,
    (task, names, link): (&Name, &[Name], &Link),
) {
    let ([before, listed], key) = (press.files, press.name);
    let place = |n: &Name| line_named(n, now, listed, key);
    let at = place(task);
    let (waits, had) = match link {
        Link::Stopped(_) => (true, None),
        Link::Waits { waits, had } => (*waits, Some(*had)),
    };
    for w in names {
        let id = id_at(listed, place(w));
        let id = id.as_deref();
        assert_eq!(
            waits_for(listed, at, id),
            waits,
            "{w:?} and {at:?}: {key}"
        );
        if let Some(had) = had {
            let was = waits_for(before, at, id);
            assert_eq!(was, had, "{w:?} before {at:?}: {key}");
        }
        if waits && had == Some(false) {
            assert_ne!(place(w), at, "{at:?} now waits for itself: {key}");
        }
    }
}

/// The words after `is blocked by` of the task `task` name each open
/// prerequisite of its line, in the order of its `dep:` tags, each by its
/// row, else by the `id:` it is found by, and its text, as `N (text)`; then
/// ` (dependency cycle)` exactly when the line is in one. The hint of a do
/// (`x`, `:do`) repeats it with `--ignore-blocked` over its targets, none
/// in a selection; of a start (a field, a prompt, `t`, a `.` of either of
/// the last two), `START_HINT`.
pub(super) fn blocked(press: &Press<'_>, now: &Rows, task: &Name, said: &str) {
    let (listed, key) = (press.files[1], press.name);
    let at = line_named(task, now, listed, key);
    let name = |b: Spot, id: Option<&str>| {
        let row = now.iter().find(|(_, s)| **s == b).map(|(row, _)| row);
        let unnamed = || panic!("{b:?} is unshown and has no id: {key}");
        let id = || format!("id:{}", id.unwrap_or_else(unnamed));
        row.map_or_else(id, ToString::to_string)
    };
    let want: Vec<_> = open_blockers(listed, at)
        .into_iter()
        .map(|(b, id)| {
            let line = Line::parse(line_at(listed, b).unwrap_or_default());
            let text = String::from_utf8_lossy(&line.text()).into_owned();
            format!("{} ({text})", name(b, Some(&id)))
        })
        .collect();
    let cycle = if in_cycle(listed, at) {
        " (dependency cycle)"
    } else {
        ""
    };
    let targets = match press.aim {
        Some(Action::ToggleComplete) => Some(press.seen),
        Some(Action::Execute) if press.colon => Some(press.seen),
        _ => None,
    };
    let hint = targets.map_or_else(
        || START_HINT.to_owned(),
        |targets| {
            let targets = if press.selected { &[][..] } else { targets };
            let named = targets.iter().map(|&t| {
                format!(" {}", name(t, id_at(listed, t).as_deref()))
            });
            let named: String = named.collect();
            format!("{START_HINT}, or use :do{named} --ignore-blocked")
        },
    );
    let want = format!("{}{cycle}{hint}", want.join(", "));
    assert!(
        said == want,
        "{at:?} is blocked by {said:?}, not {want:?}: {key}"
    );
}

/// A refusal that a `dep:` would close a cycle names a path of tasks that
/// ends on the task it starts on, in which the first link is the `dep:`
/// asked for (the two lines the key acted on) and each other link a `dep:`
/// of the list shown; it wrote nothing.
pub(super) fn cycle_in(press: &Press<'_>, now: &Rows, path: &[Name]) {
    let ([before, listed], key, seen) = (press.files, press.name, press.seen);
    assert_eq!(before, listed, "a refused cycle wrote: {key}");
    let at: Vec<_> = path
        .iter()
        .map(|n| line_named(n, now, listed, key))
        .collect();
    assert_eq!(at.first(), at.last(), "{path:?} is no cycle: {key}");
    assert_eq!(seen, [at[0], at[1]], "{path:?} is not asked: {key}");
    for (from, to) in at.iter().zip(&at[1..]).skip(1) {
        let id = id_at(listed, *to);
        assert!(waits_for(listed, *from, id.as_deref()), "{path:?}: {key}");
    }
}

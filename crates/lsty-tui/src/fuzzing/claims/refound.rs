//! The clauses an undo or a redo says again, as the files it reads and
//! leaves hold the tasks they name.

use lsty_core::{
    errs::{Role, lossy},
    keys::Action,
    todotxt::Line,
};

use super::{
    super::{lines::done_of, waits::holders},
    Files, Head, Kind, Link, Linked, Press, Spot, line_at,
};

/// Whether `h`, if a move finished, is said again by an undo or a redo that
/// left `files`: while its id finds one task there (`refound` in retell.rs).
pub(super) fn found_after(h: &Head, files: &Files) -> bool {
    let id = h.task.as_deref().and_then(|t| t.strip_prefix(b"id:"));
    h.kind.finished().is_none()
        || id.is_some_and(|id| holders(files, id).len() == 1)
}

/// The clauses `heads` of a step or of its undo or redo `press`, as the
/// undo or redo says them again: a task a `dep:` was given or taken for by
/// its words on the one line its id finds in the files that hold the `dep:`,
/// none when it finds no single line, and a clause left naming none is not
/// said, but one that took its `dep:` off says the waiting line as it leaves
/// it. After them all, `no task id:b` for each id that finds no line of a
/// clause that gives the `dep:` back (what it says of an id on several lines
/// no step keeps). `after` is where the line a clause names is after the
/// press.
pub(super) fn refound(
    heads: &[Head],
    press: &Press<'_>,
    after: impl Fn(Spot) -> Option<Spot>,
) -> Vec<Head> {
    let redo = press.aim == Some(Action::Redo);
    let kept = heads.iter().filter_map(|h| {
        let mut h = h.clone();
        let at = h.at.take();
        h.linked.iter_mut().for_each(|l| l.1 = None);
        relinked(&mut h, redo, press, || after(at?)).then_some(h)
    });
    let mut gone: Vec<Head> = Vec::new();
    for h in heads.iter().flat_map(|h| no_tasks(h, redo, press.files[1])) {
        if !gone.contains(&h) {
            gone.push(h);
        }
    }
    kept.chain(gone).collect()
}

/// Whether the clause `h`, of the task on the line `at` after the press, is
/// said again, with the tasks it names refound (see [`refound`]).
fn relinked(
    h: &mut Head,
    redo: bool,
    press: &Press<'_>,
    at: impl FnOnce() -> Option<Spot>,
) -> bool {
    let Kind::Waits(_, Link::Waits { waits, had }) = h.kind else {
        return true;
    };
    let ids = h.linked.clone();
    refind(h, press.files[usize::from(waits == redo)]);
    if waits == had || !h.linked.is_empty() {
        return true;
    }
    let left = at().and_then(|at| unlinked(press, at, &ids));
    left.map(|line| h.kind = Kind::Edited(line)).is_some()
}

/// Names each task `h` links by its `id:` by its words on the one line of
/// `files` that id finds, and no more when it finds no single line; and
/// drops the line each was on, which the files left may not hold.
pub(super) fn refind(h: &mut Head, files: &Files) {
    let found = |id: &[u8]| match holders(files, id)[..] {
        [one] => Some(Line::parse(line_at(files, one)?).text()),
        _ => None,
    };
    let linked = std::mem::take(&mut h.linked).into_iter();
    h.linked = linked
        .filter_map(|(l, _)| {
            l.strip_prefix(b"id:")
                .map_or_else(|| Some(l.clone()), found)
                .map(|l| (l, None))
        })
        .collect();
}

/// Drops of the tasks a note `h` names those done in `files` or gone from
/// them: of a stop, the blockers it waits for no more. A task named by an
/// id is where that id finds it, one named by its line where `after`
/// follows that line. No other note names a task by its id; [`refind`]
/// drops those it finds on no single line.
pub(super) fn still_open(
    h: &mut Head,
    files: &Files,
    after: impl Fn(Spot) -> Option<Spot>,
) {
    let open = |at: Spot| done_of(files, at) == Some(false);
    h.linked.retain(|(l, at)| match l.strip_prefix(b"id:") {
        Some(id) => holders(files, id).into_iter().all(open),
        None => at.and_then(&after).is_some_and(open),
    });
}

/// What the clause `h` that gives a `dep:` back says after it, as the
/// files it `wrote` hold its ids: `no task id:b` for each that finds no
/// line.
fn no_tasks(h: &Head, redo: bool, wrote: &Files) -> Vec<Head> {
    let gives = matches!(h.kind, Kind::Waits(_, Link::Waits { waits, had })
        if waits == redo && waits != had);
    let lost = |(l, _): &&Linked| {
        let id = l.strip_prefix(b"id:");
        gives && id.is_some_and(|id| holders(wrote, id).is_empty())
    };
    let no_task = |(id, _): &Linked| Head {
        kind: Kind::NoTask(lossy(id)),
        role: Role::Note,
        task: None,
        at: None,
        linked: Vec::new(),
    };
    h.linked.iter().filter(lost).map(no_task).collect()
}

/// The line `at` after `press`, when it lost a `dep:` on one of `ids`
/// (`id:b`) that it held before.
fn unlinked(press: &Press<'_>, at: Spot, ids: &[Linked]) -> Option<Vec<u8>> {
    let [before, wrote] = press.files;
    let (was, now) = (line_at(before, press.back(at)?)?, line_at(wrote, at)?);
    let waits = |l: &[u8], id: &[u8]| {
        Line::parse(l).tags().distinct_deps().contains(&id)
    };
    let lost = |(id, _): &Linked| {
        let id = id.strip_prefix(b"id:");
        id.is_some_and(|id| waits(was, id) && !waits(now, id))
    };
    ids.iter().any(lost).then(|| now.to_vec())
}

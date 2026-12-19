//! The clauses an undo or a redo says again, as the files it reads and
//! leaves hold the tasks they name.

use lsty_core::{
    errs::{Role, lossy},
    todotxt::Line,
};

use super::{
    super::{clip::Moved, waits::holders},
    Files, Head, Kind, Link, line_at,
};

/// Whether `h`, if a move finished, is said again by an undo or a redo that
/// left `files`: while its id finds one task there (`refound` in retell.rs).
pub(super) fn found_after(h: &Head, files: &Files) -> bool {
    let id = h.task.as_deref().and_then(|t| t.strip_prefix(b"id:"));
    h.kind.finished().is_none()
        || id.is_some_and(|id| holders(files, id).len() == 1)
}

/// The clauses `heads` of a step or of its undo or redo (`redo`) from the
/// files `before` it to those it `wrote`, as the undo or redo says them
/// again: a task a `dep:` was given or taken for by its words on the one
/// line its id finds in the files that hold the `dep:`, none when it finds
/// no single line, and a clause left naming none is not said, but one that
/// took its `dep:` off says the waiting line as it leaves it. After them
/// all, `no task id:b` for each id that finds no line of a clause that gives
/// the `dep:` back (what it says of an id on several lines no step keeps).
pub(super) fn refound(
    heads: &[Head],
    redo: bool,
    files: [&Files; 2],
    moved: &Moved,
) -> Vec<Head> {
    let mut lost = unlinked(files, moved);
    let kept = heads.iter().filter_map(|h| {
        let mut h = h.clone();
        relinked(&mut h, redo, files, &mut lost).then_some(h)
    });
    let gone = heads.iter().flat_map(|h| no_tasks(h, redo, files[1]));
    kept.chain(gone).collect()
}

/// Whether the clause `h` is said again, with the tasks it names refound
/// (see [`refound`]). One that says its waiting line takes it out of
/// `lost`, the [`unlinked`] lines, so no two clauses say one line.
fn relinked(
    h: &mut Head,
    redo: bool,
    [before, wrote]: [&Files; 2],
    lost: &mut Vec<Unlinked>,
) -> bool {
    let Kind::Waits(_, Link::Waits { waits, had }) = h.kind else {
        return true;
    };
    let ids = h.linked.clone();
    refind(h, if waits == redo { wrote } else { before });
    if waits == had || !h.linked.is_empty() {
        return true;
    }
    let left = lost.iter().position(|(line, id)| {
        let words = Line::parse(line.as_slice()).text();
        h.task.as_ref() == Some(&words) && ids.contains(id)
    });
    let left = left.map(|at| lost.remove(at).0);
    left.map(|line| h.kind = Kind::Edited(line)).is_some()
}

/// Names each task `h` links by its `id:` by its words on the one line of
/// `files` that id finds, and no more when it finds no single line.
pub(super) fn refind(h: &mut Head, files: &Files) {
    let found = |id: &[u8]| match holders(files, id)[..] {
        [one] => Some(Line::parse(line_at(files, one)?).text()),
        _ => None,
    };
    let linked = std::mem::take(&mut h.linked).into_iter();
    h.linked = linked
        .filter_map(|l| {
            l.strip_prefix(b"id:")
                .map_or_else(|| Some(l.clone()), found)
        })
        .collect();
}

/// What the clause `h` that gives a `dep:` back says after it, as the
/// files it `wrote` hold its ids: `no task id:b` for each that finds no
/// line.
fn no_tasks(h: &Head, redo: bool, wrote: &Files) -> Vec<Head> {
    let gives = matches!(h.kind, Kind::Waits(_, Link::Waits { waits, had })
        if waits == redo && waits != had);
    let lost = |l: &&Vec<u8>| {
        let id = l.strip_prefix(b"id:");
        gives && id.is_some_and(|id| holders(wrote, id).is_empty())
    };
    let no_task = |id: &Vec<u8>| Head {
        kind: Kind::NoTask(lossy(id)),
        role: Role::Note,
        task: None,
        linked: Vec::new(),
    };
    h.linked.iter().filter(lost).map(no_task).collect()
}

/// A line after the key and the `id:` of a `dep:` the key took off it.
type Unlinked = (Vec<u8>, Vec<u8>);

/// Each line of the todo file a key `wrote` that lost a `dep:` the line it
/// was `before` held (`moved`), once for each `dep:` it lost: an archived
/// task takes and loses none.
fn unlinked([before, wrote]: [&Files; 2], moved: &Moved) -> Vec<Unlinked> {
    let ids = |l: &[u8]| -> Vec<Vec<u8>> {
        let line = Line::parse(l);
        let deps = line.tags().distinct_deps().into_owned().into_iter();
        deps.map(|id| [b"id:", id].concat()).collect()
    };
    let mut lost = Vec::new();
    for (was, at) in moved.iter().enumerate() {
        let now = at.and_then(|at| line_at(wrote, (0, at)));
        let (Some(was), Some(now)) = (line_at(before, (0, was)), now) else {
            continue;
        };
        let kept = ids(now);
        let gone = ids(was).into_iter().filter(|id| !kept.contains(id));
        lost.extend(gone.map(|id| (now.to_vec(), id)));
    }
    lost
}

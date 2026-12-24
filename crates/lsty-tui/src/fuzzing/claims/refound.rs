//! The clauses an undo or a redo says again, as the files it reads and
//! leaves hold the tasks they name.

use lsty_core::{
    errs::{Role, lossy},
    keys::Action,
    todotxt::Line,
};

use super::{
    super::waits::{holders, open_blockers_of},
    Files, Head, Kind, Link, Press, Spot, line_at,
};

impl Head {
    /// Whether this says `key` again: the same tasks linked, each as many
    /// times, in any order: that of their rows now, which the key's need not
    /// have had, is read by [`named_places`](super::super::named_places).
    /// Those no row shows are in the order of the key's lines.
    fn says(&self, key: &Self) -> bool {
        let mut left = key.linked.iter();
        let in_order = self.hidden.iter().all(|h| left.any(|l| l == h));
        let [said, key] = [self, key].map(|h| {
            let mut h = h.clone();
            h.linked.sort_unstable();
            h.hidden.clear();
            h
        });
        in_order && said == key
    }
}

/// Whether the clauses `said` say those of `key` again, in order.
pub(super) fn say(
    said: impl Iterator<Item = Head>,
    key: impl Iterator<Item = Head>,
) -> bool {
    let (said, key): (Vec<_>, Vec<_>) = (said.collect(), key.collect());
    said.len() == key.len() && said.iter().zip(&key).all(|(s, k)| s.says(k))
}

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
/// it, once for all of its clauses. After them all, `no task id:b` for each
/// id that finds no line of a clause that gives the `dep:` back (what it
/// says of an id on several lines no step keeps). `after` is where the line
/// a clause names is after the press.
pub(super) fn refound(
    heads: &[Head],
    press: &Press<'_>,
    after: impl Fn(Spot) -> Option<Spot>,
) -> Vec<Head> {
    let redo = press.aim == Some(Action::Redo);
    let mut lines = Vec::new();
    let kept = heads.iter().filter_map(|h| {
        let mut h = h.clone();
        let at = h.at.take();
        let at = || after(at?);
        relinked(&mut h, redo, press, (at, &mut lines)).then_some(h)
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
/// said again, with the tasks it names refound (see [`refound`]); a line
/// said in place of a clause goes to `lines`, and none there is said again.
fn relinked(
    h: &mut Head,
    redo: bool,
    press: &Press<'_>,
    (at, lines): (impl FnOnce() -> Option<Spot>, &mut Vec<Spot>),
) -> bool {
    let Kind::Waits(_, Link::Waits { waits, had }) = h.kind else {
        return true;
    };
    let ids = h.linked.clone();
    refind(h, press.files[usize::from(waits == redo)]);
    if waits == had || !h.linked.is_empty() {
        return true;
    }
    let left = at().filter(|at| !lines.contains(at)).and_then(|at| {
        let line = unlinked(press, at, &ids)?;
        lines.push(at);
        Some(line)
    });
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

/// Names of a stop `h` the tasks its line, as its key left it in `was`,
/// waits for in the files a redo `wrote`: the open line each `dep:` finds
/// first ([`open_blockers_of`]), by its words; never a line followed.
pub(super) fn blocking(h: &mut Head, (was, wrote): (&Files, &Files)) {
    if !matches!(h.kind, Kind::Waits(_, Link::Stopped(_))) {
        return;
    }
    let line = h.at.and_then(|at| line_at(was, at)).unwrap_or_default();
    let words = |b: Spot| Some(Line::parse(line_at(wrote, b)?).text());
    let found = open_blockers_of(wrote, line).into_iter();
    h.linked = found.filter_map(words).collect();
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
        at: None,
        linked: Vec::new(),
        hidden: Vec::new(),
    };
    h.linked.iter().filter(lost).map(no_task).collect()
}

/// The line `at` after `press`, when it lost a `dep:` on one of `ids`
/// (`id:b`) that it held before.
fn unlinked(press: &Press<'_>, at: Spot, ids: &[Vec<u8>]) -> Option<Vec<u8>> {
    let [before, wrote] = press.files;
    let (was, now) = (line_at(before, press.back(at)?)?, line_at(wrote, at)?);
    let waits = |l: &[u8], id: &[u8]| {
        Line::parse(l).tags().distinct_deps().contains(&id)
    };
    let lost = |id: &Vec<u8>| {
        let id = id.strip_prefix(b"id:");
        id.is_some_and(|id| waits(was, id) && !waits(now, id))
    };
    ids.iter().any(lost).then(|| now.to_vec())
}

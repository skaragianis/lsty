//! What an undo or a redo says again of its step: each task its step
//! names, where it is in the files after, and each change as they hold it.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use lsty_core::{
    errs::{self, Clause, Code, Msg, Nr, Source},
    lineid,
    list::Snapshot,
    ops::{self, FileRecord, UndoRecord},
    todotxt::File,
};

use crate::{
    history::Way,
    track::{Place, Remap, same},
};

/// Where the lines a record wrote and read stand in the lists the
/// operation after it read and left.
#[derive(Default)]
struct Lines {
    post: Vec<Option<usize>>,
    pre: Vec<Option<usize>>,
}

/// Where each of the `kept` lines is in `file`: where it was, without a
/// diff, when the file is as they were.
fn follow(kept: &[Arc<[u8]>], file: &File) -> Vec<Option<usize>> {
    if same(&file.lines, kept) {
        return (0..kept.len()).map(Some).collect();
    }
    lineid::remap(kept, &file.lines)
}

/// Moves the names of `msg`, said of the write `rec`, to the list the
/// operation `undone` left, `left`, which ran over `read`: a task there by
/// the line it has (the lines `rec` read stand where they did, as the file
/// is now), or, when the operation removed it, by its line in `read`.
/// Another writer may have moved lines since, so each is followed. It
/// turns an undo and a redo alike: the record of the one is the other's.
pub(crate) fn turn(
    msg: &mut Msg,
    rec: &UndoRecord,
    undone: &UndoRecord,
    (read, left): (&Snapshot, &Snapshot),
) {
    let remap = Remap::new(read, left, Some(undone), &[]);
    let maps = [Source::Todo, Source::Done].map(|source| {
        let file = rec.files.iter().find(|f| f.source == source);
        file.map_or_else(Lines::default, |f| {
            let post = follow(f.post(), read.file(source));
            let pre = follow(f.pre(), left.file(source));
            let put = undone.files.iter().find(|f| f.source == source);
            let mut lines = Lines { post, pre };
            through(&mut lines, (f, put), (source, &remap));
            lines
        })
    });
    let to = |lines: &[Option<usize>], nr: Nr| {
        Nr::from_index(lines.get(nr.index()).copied().flatten()?)
    };
    let turned = |source: Source, place, held: bool| {
        let lines = source.pick(&maps[0], &maps[1]);
        Some(match place {
            errs::Place::Read(nr) => errs::Place::Written(to(&lines.pre, nr)?),
            errs::Place::Written(nr) => {
                let was = to(&lines.post, nr)?;
                let kept =
                    remap.track(Place { source, nr: was }).filter(|_| !held);
                kept.map_or(errs::Place::Read(was), |now| {
                    errs::Place::Written(now.nr)
                })
            }
        })
    };
    // A moved task is at the row it was moved from, not the one it left.
    msg.turn_names(|name, held| {
        name.map_places(|source, p| turned(source, p, held).unwrap_or(p));
    });
}

/// `msg`, with each task a clause of what a task waits for names as the
/// `dep:` on its id finds it now (see [`Snapshot::by_id`]), in the list
/// that holds the `dep:`: `left` when the write `undone` gives it back,
/// else `read`, tracked to its line in `left` as [`turn`] does. Another
/// writer may have put the id on another line since. A task its id finds
/// no single task for is left out, and a clause left naming none is said
/// no more. When the write gives the `dep:` back, what an edit says of
/// such an id is said in its place (`no task id:b`, or the lines that
/// share it); when it takes the `dep:` off, the waiting line as it leaves
/// it, as the undo of an edit says its line (`undid: 3 C`).
pub(crate) fn refound(
    mut msg: Msg,
    (way, undone): (Way, &UndoRecord),
    (read, left): (&Snapshot, &Snapshot),
) -> Vec<Msg> {
    let [Clause::Of(waiter, of)] = msg.clauses_mut().as_mut_slice() else {
        return vec![msg];
    };
    let errs::Of::Waits(waits, names) = of else {
        return vec![msg];
    };
    let Some(taken) = takes(way, *waits) else {
        return vec![msg];
    };
    let snap = if taken { read } else { left };
    let remap = Remap::new(read, left, Some(undone), &[]);
    let place = |at: Place| {
        let now = if taken { remap.track(at) } else { Some(at) };
        now.map_or(errs::Place::Read(at.nr), |now| {
            errs::Place::Written(now.nr)
        })
    };
    let gone = refind(names, snap, place, !taken);
    if names.is_empty() {
        let Some(line) = line_in(left, waiter).filter(|_| taken) else {
            return gone;
        };
        *of = errs::Of::Line(line);
    }
    let mut told = vec![msg];
    told.extend(gone);
    told
}

/// Names each of `names` as its id finds it in `snap`, at the place
/// `place` gives, and leaves out one its id finds no single task for, with
/// what an edit says of that id when `say`.
fn refind(
    names: &mut Vec<errs::Name>,
    snap: &Snapshot,
    place: impl Fn(Place) -> errs::Place,
    say: bool,
) -> Vec<Msg> {
    let mut gone = Vec::new();
    names.retain_mut(|name| {
        let Some(id) = name.id.as_ref() else {
            return true;
        };
        let task = match snap.by_id(id.bytes()) {
            Ok(task) => task,
            Err(e) => {
                if say {
                    gone.extend(unfound(snap, id.bytes(), &e));
                }
                return false;
            }
        };
        name.typed = task.handle();
        name.id = snap.found_id(task);
        name.source = task.source();
        name.place = Some(place(Place {
            source: task.source(),
            nr: task.nr(),
        }));
        name.shown = None;
        true
    });
    gone
}

/// Whether the write `way` takes off the `dep:` a clause that it `waits`
/// says of, so that `read` holds it; `None` when it neither takes one off
/// nor gives one back.
const fn takes(way: Way, waits: errs::Waits) -> Option<bool> {
    match (way, waits) {
        (Way::Redo, errs::Waits::Now) | (Way::Undo, errs::Waits::NoLonger) => {
            Some(false)
        }
        (Way::Undo, errs::Waits::Now) | (Way::Redo, errs::Waits::NoLonger) => {
            Some(true)
        }
        _ => None,
    }
}

/// The line `name` has in `snap`, where the list shows it.
fn line_in(snap: &Snapshot, name: &errs::Name) -> Option<Vec<u8>> {
    let Some(errs::Place::Written(nr)) = name.place else {
        return None;
    };
    Some(snap.line(snap.at(name.source, nr)?).raw().to_vec())
}

/// What an edit that writes a `dep:` on `id` says when `id` finds no single
/// task in `snap` (`e`): no task, or the lines that share it.
fn unfound(snap: &Snapshot, id: &[u8], e: &errs::Error) -> Vec<Msg> {
    if e.code() == Code::NoTask {
        return vec![e.said().clone()];
    }
    snap.warnings_for(snap.tasks_with_id(id).next()).collect()
}

/// Refines where each line the record `rec` read is in the list its undo
/// `put` left (`lines.pre`, found by text): a line the operation kept or
/// changed goes where `remap` takes the line it wrote; one it took out, to
/// the line the undo put back for it, the nth put back for the nth taken
/// out of the same text, so a twin another writer added is never taken for
/// it.
fn through(
    lines: &mut Lines,
    (rec, put): (&FileRecord, Option<&FileRecord>),
    (source, remap): (Source, &Remap),
) {
    let mut back = HashMap::<&[u8], VecDeque<usize>>::new();
    let added = put.into_iter().flat_map(|p| &p.changes);
    let added = added.filter(|c| c.before.is_empty() && !c.after.is_empty());
    for (c, nr) in added.filter_map(|c| Some((c, c.nr_after?))) {
        back.entry(&c.after).or_default().push_back(nr.index());
    }
    let taken = |c: &&ops::Change| {
        matches!(c.kind, ops::ChangeKind::Removed | ops::ChangeKind::Blanked)
    };
    let mut out = rec.changes.iter().filter(taken).collect::<Vec<_>>();
    out.sort_by_key(|c| c.nr_before);
    for (i, to) in rec.pre_to_post().into_iter().enumerate() {
        let was = to.and_then(|p| lines.post.get(p).copied().flatten());
        let Some(was) = was.and_then(Nr::from_index) else {
            continue;
        };
        if let Some(now) = remap.track(Place { source, nr: was }) {
            lines.pre[i] = Some(now.nr.index());
        }
    }
    for change in out {
        let put_back = back
            .get_mut(change.before.as_slice())
            .and_then(VecDeque::pop_front);
        if let (Some(now), Some(nr)) = (put_back, change.nr_before) {
            lines.pre[nr.index()] = Some(now);
        }
    }
}

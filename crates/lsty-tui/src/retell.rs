//! What an undo or a redo says again of its step: each task its step
//! names, where it is in the files after, and each change as they hold it.

use std::{
    cell::OnceCell,
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use lsty_core::{
    errs::{self, Clause, Code, Msg, Nr, Source},
    lineid,
    list::Snapshot,
    ops::{self, Change, FileRecord, UndoRecord},
    todotxt::{File, Line},
};

use crate::{
    history::Way,
    track::{Place, Remap, same, walked},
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
    walked(kept.len());
    if same(&file.lines, kept) {
        return (0..kept.len()).map(Some).collect();
    }
    lineid::remap(kept, &file.lines)
}

/// The changes of a record by the line each left.
type Changes<'a> = HashMap<(Source, Nr), &'a Change>;

/// What an undo or a redo needs to tell its step again, worked out once:
/// where the lines the step's write `rec` read and wrote stand in the
/// lists the write `undone` (the undo or redo itself) read and left,
/// `files`. It tells an undo and a redo alike: the record of the one is
/// the other's.
pub(crate) struct Retelling<'a> {
    way: Way,
    undone: &'a UndoRecord,
    files: (&'a Snapshot, &'a Snapshot),
    remap: Remap,
    maps: [Lines; 2],
    /// The changes of `undone` by the line each left, worked out once.
    changes: OnceCell<Changes<'a>>,
}

impl<'a> Retelling<'a> {
    pub(crate) fn new(
        way: Way,
        rec: &UndoRecord,
        undone: &'a UndoRecord,
        files: (&'a Snapshot, &'a Snapshot),
    ) -> Self {
        let (read, left) = files;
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
        Self {
            way,
            undone,
            files,
            remap,
            maps,
            changes: OnceCell::new(),
        }
    }

    /// Moves the names of `msg`, said of the step, to the list the undo or
    /// redo left: a task there by the line it has (the lines the step read
    /// stand where they did, as the file is now), or, when the undo or redo
    /// removed it, by its line in the list it read. Another writer may have
    /// moved lines since, so each is followed.
    pub(crate) fn turn(&self, msg: &mut Msg) {
        // A moved task is at the row it was moved from, not the one it left.
        msg.turn_names(|name, held| {
            name.map_places(|source, p| {
                self.turned(source, p, held).unwrap_or(p)
            });
        });
    }

    /// Where `place`, in the `source` file of the step, is in the list
    /// the undo or redo left, or, `held` or gone there, in the one it read.
    fn turned(
        &self,
        source: Source,
        place: errs::Place,
        held: bool,
    ) -> Option<errs::Place> {
        let lines = source.pick(&self.maps[0], &self.maps[1]);
        let to = |lines: &[Option<usize>], nr: Nr| {
            Nr::from_index(lines.get(nr.index()).copied().flatten()?)
        };
        Some(match place {
            errs::Place::Read(nr) => errs::Place::Written(to(&lines.pre, nr)?),
            errs::Place::Written(nr) => {
                let was = to(&lines.post, nr)?;
                let kept = self.remap.track(Place { source, nr: was });
                kept.filter(|_| !held)
                    .map_or(errs::Place::Read(was), |now| {
                        errs::Place::Written(now.nr)
                    })
            }
        })
    }

    /// `msg`, a clause of the step said again (its names turned), with a
    /// note of a claim said only when the undo or redo changed what its
    /// task's line says of that claim, as the line after says it
    /// ([`ops::claim_after`]).
    pub(crate) fn claim_now(&self, msg: Msg) -> Option<Msg> {
        let Some((name, place)) = msg.claimed() else {
            return Some(msg);
        };
        let (read, left) = self.files;
        let [read, left] = [read, left].map(|s| &s.file(name.source).lines);
        let parsed;
        let lines = match place {
            errs::Place::Written(nr) => {
                let after = left.get(nr.index());
                let changes = self.changes.get_or_init(|| {
                    let files = self.undone.files.iter();
                    let each = files
                        .flat_map(|f| f.changes.iter().map(|c| (f.source, c)));
                    each.inspect(|_| walked(1))
                        .filter_map(|(s, c)| Some(((s, c.nr_after?), c)))
                        .collect()
                });
                let before = match changes.get(&(name.source, nr)) {
                    None => after,
                    Some(c) if c.nr_before.is_none() => None,
                    Some(c) => {
                        parsed = Line::parse(&c.before);
                        Some(&parsed)
                    }
                };
                [before, after]
            }
            errs::Place::Read(nr) => [read.get(nr.index()), None],
        };
        ops::claim_after(&msg, lines)
    }

    /// `msg`, with each task it names by an id that another writer may
    /// have put on another line since (see [`Snapshot::by_id`]) named as
    /// that id finds it now. A move finished names its task in the list
    /// left by the id its line has as read, one lsty may not write too, and
    /// is said no more when that id finds no single task there. A clause of
    /// what a task waits for names each task in the list that holds the
    /// `dep:`: the list left when the undo or redo gives it back, else the
    /// one read, tracked to its line in the list left as [`Self::turn`]
    /// does. A task its id finds no single task for is left out, and a
    /// clause left naming none is said no more. When the write gives the
    /// `dep:` back, what an edit says of such an id is said in its place
    /// (`no task id:b`, or the lines that share it); when it takes the
    /// `dep:` off, the waiting line as it leaves it, as the undo of an edit
    /// says its line (`undid: 3 C`).
    pub(crate) fn refound(&self, mut msg: Msg) -> Vec<Msg> {
        let (kept, gone) = match msg.clauses_mut().as_mut_slice() {
            [Clause::FinishedMove(task, id)] => {
                let at = |at: Place| errs::Place::Written(at.nr);
                (refind(task, id, self.files.1, at).is_ok(), Vec::new())
            }
            [Clause::Of(waiter, of @ errs::Of::Waits(..))] => {
                self.relinked((waiter, of))
            }
            _ => (true, Vec::new()),
        };
        kept.then_some(msg).into_iter().chain(gone).collect()
    }

    /// Whether the clause `of` of what `waiter` waits for is still said
    /// (see [`Self::refound`]), and what is said in place of each id it
    /// names that finds no single task.
    fn relinked(
        &self,
        (waiter, of): (&errs::Name, &mut errs::Of),
    ) -> (bool, Vec<Msg>) {
        let (read, left) = self.files;
        let errs::Of::Waits(waits, names) = of else {
            return (true, Vec::new());
        };
        let Some(taken) = takes(self.way, *waits) else {
            return (true, Vec::new());
        };
        let snap = if taken { read } else { left };
        let place = |at: Place| {
            let now = if taken {
                self.remap.track(at)
            } else {
                Some(at)
            };
            now.map_or(errs::Place::Read(at.nr), |now| {
                errs::Place::Written(now.nr)
            })
        };
        let gone = refind_all(names, snap, place, !taken);
        if names.is_empty() {
            let Some(line) = line_in(left, waiter).filter(|_| taken) else {
                return (false, gone);
            };
            *of = errs::Of::Line(line);
        }
        (true, gone)
    }
}

/// Keeps each of `names` that its id finds as one task in `snap`, named as
/// [`refind`] names it; for each other, what an edit says of its id, when
/// `say`.
fn refind_all(
    names: &mut Vec<errs::Name>,
    snap: &Snapshot,
    place: impl Fn(Place) -> errs::Place,
    say: bool,
) -> Vec<Msg> {
    let mut gone = Vec::new();
    names.retain_mut(|name| {
        let Some(id) = name.id.clone() else {
            return true;
        };
        let Err(e) = refind(name, id.bytes(), snap, &place) else {
            return true;
        };
        if say {
            gone.extend(unfound(snap, id.bytes(), &e));
        }
        false
    });
    gone
}

/// Names `name` as `id` finds it in `snap`, at the place `place` gives;
/// why, when `id` finds no single task.
fn refind(
    name: &mut errs::Name,
    id: &[u8],
    snap: &Snapshot,
    place: impl Fn(Place) -> errs::Place,
) -> Result<(), errs::Error> {
    let task = snap.by_id(id)?;
    name.typed = task.handle();
    name.id = snap.found_id(task);
    name.source = task.source();
    name.place = Some(place(Place {
        source: task.source(),
        nr: task.nr(),
    }));
    name.shown = None;
    Ok(())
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
    walked(rec.pre().len());
    let mut back = HashMap::<&[u8], VecDeque<usize>>::new();
    let added = put.into_iter().flat_map(|p| &p.changes);
    let added = added.filter(|c| c.before.is_empty() && !c.after.is_empty());
    for (c, nr) in added.filter_map(|c| Some((c, c.nr_after?))) {
        back.entry(&c.after).or_default().push_back(nr.index());
    }
    let taken = |c: &&Change| {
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

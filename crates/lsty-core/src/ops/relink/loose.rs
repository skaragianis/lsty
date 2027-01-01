//! Which links a paste leaves off: those that are loose ([`Relink::loose`])
//! and would be on a loop.

use std::{cell::OnceCell, collections::HashMap};

use super::{Moved, Pasted, Relink};
use crate::{
    errs::{FoundId, Name, Nr},
    list::{Graph, Rounds, Snapshot, Task},
    ops::tx::Tx,
    todotxt::raw_deps,
};

/// What each line put in waits for, as the check of its `dep:` ids met it.
#[derive(Default)]
pub(in crate::ops) struct Waits {
    /// By index, the task as read that each id finds, if one; those of one
    /// line after another.
    to: Vec<Option<usize>>,
    /// Where those of each line end.
    ends: Vec<usize>,
}

impl Waits {
    /// Adds what an id of the line finds.
    pub(in crate::ops) fn add(&mut self, to: Option<usize>) {
        self.to.push(to);
    }

    /// Ends the line.
    pub(in crate::ops) fn end_line(&mut self) {
        self.ends.push(self.to.len());
    }
}

/// The links a paste leaves off.
pub(super) struct Off<'a> {
    /// In order.
    links: Vec<Key<'a>>,
    /// The first that the message says.
    first: Key<'a>,
    /// The tasks on the loop it would be on, the first again at the end: one
    /// loop is named, whatever their number.
    path: Vec<Name>,
}

/// The line of a dependent, and the id of the line yanked.
type Key<'a> = (Nr, &'a [u8]);

impl Off<'_> {
    /// Whether the link of the dependent on line `nr` to the line yanked with
    /// the id `id` is left off.
    pub(super) fn has(&self, nr: Option<Nr>, id: &[u8]) -> bool {
        nr.is_some_and(|nr| self.links.binary_search(&(nr, id)).is_ok())
    }

    /// Whether it is the one that the loop is named of.
    pub(super) fn is_named(&self, nr: Option<Nr>, id: &[u8]) -> bool {
        nr == Some(self.first.0) && self.first.1 == id
    }

    /// The loop named.
    pub(super) fn into_loop(self) -> Vec<Name> {
        self.path
    }
}

/// A link from one place to another of the list a paste leaves: a task as
/// read is at its index, and a line pasted after them all.
type Link = (usize, usize);

/// A link that a paste gives, unless the dependent changed since.
struct Given<'a> {
    link: Link,
    /// The row of the dependent.
    row: usize,
    line: &'a Moved<'a>,
    relink: &'a Relink,
}

/// The lines a paste put in, by their places. They are the last rows made: it
/// puts in own lines or foreign text, never both.
struct New<'t, 'a> {
    tx: &'t Tx,
    moved: &'a [Moved<'a>],
    /// Their places by the ids they went in with, once one is looked for.
    ids: OnceCell<HashMap<&'a [u8], usize>>,
}

impl<'a> New<'_, 'a> {
    /// The place of the first of them.
    fn first(&self) -> usize {
        self.tx.snapshot().tasks().len()
    }

    /// The place of the one with the id `id`.
    fn place(&self, id: &[u8]) -> Option<usize> {
        let ids = self.ids.get_or_init(|| {
            self.moved.iter().map(now).zip(self.first()..).collect()
        });
        ids.get(id).copied()
    }

    /// The row of the one at `at`.
    fn row(&self, at: usize) -> usize {
        self.tx.todo.rows().len() - self.moved.len() + at
    }

    /// The links the paste gives, those to one line one after another.
    fn given(&self, paste: &Pasted<'a>) -> Vec<Given<'a>> {
        let (tx, rows) = (self.tx, self.tx.todo.rows());
        let n = self.moved.iter().map(|m| m.relink.len()).sum();
        let mut given = Vec::with_capacity(n);
        for (line, at) in self.moved.iter().zip(self.first()..) {
            if line.relink.is_empty() {
                continue;
            }
            let copy = paste.copies.get(&line.id);
            let id = copy.map_or(&line.id[..], FoundId::bytes);
            let own = (id == now(line)).then_some(at);
            let Some(to) = own.or_else(|| self.place(id)) else {
                continue;
            };
            given.extend(line.relink.iter().filter_map(|relink| {
                let row = tx.dependent_of(relink).ok()?;
                let from = rows.get(row)?.task?.index();
                Some(Given {
                    link: (from, to),
                    row,
                    line,
                    relink,
                })
            }));
        }
        given
    }

    /// Where the loose links of `given` lead from a task that one waits for:
    /// one of `met`, or one that a task as read waits for. No other can be on
    /// a loop.
    fn suspects(&self, given: &[Given<'_>], met: &Waits) -> Vec<usize> {
        let snap = self.tx.snapshot();
        let mut waited = vec![false; self.first()];
        let read = snap.tasks().iter().flat_map(|t| snap.waits(t));
        for to in read
            .map(|t| t.index())
            .chain(met.to.iter().flatten().copied())
        {
            if let Some(waited) = waited.get_mut(to) {
                *waited = true;
            }
        }
        let loose = given.iter().filter(|g| {
            g.relink.loose && waited.get(g.link.0).is_some_and(|w| *w)
        });
        loose.map(|g| g.link.1).collect()
    }

    /// The links that tasks as read have only in the list the paste leaves,
    /// in order: those it gives, and those to an id that a line put in has.
    fn links(&self, given: &[Given<'_>]) -> Vec<Link> {
        let snap = self.tx.snapshot();
        let mut links: Vec<_> = given.iter().map(|g| g.link).collect();
        if snap.names_in_vain() {
            for task in snap.tasks() {
                let to = snap.dangling(task).filter_map(|id| self.place(id));
                links.extend(to.map(|to| (task.task_id().index(), to)));
            }
        }
        links.sort_unstable();
        links
    }

    /// Where the links of the lines put in lead, those of one after another,
    /// and where those of each end. An id that the check of them did not ask
    /// for, as the line copied has it, or that finds no task as read is
    /// looked up here.
    fn waits(&self, met: &Waits) -> (Vec<usize>, Vec<usize>) {
        let snap = self.tx.snapshot();
        let mut to = Vec::with_capacity(met.to.len());
        let mut ends = Vec::with_capacity(met.ends.len());
        let mut from = 0;
        for ((at, line), &end) in self.moved.iter().enumerate().zip(&met.ends)
        {
            let found = met.to.get(from..end).unwrap_or_default();
            from = end;
            if line.copy.is_none() && found.iter().all(Option::is_some) {
                to.extend(found.iter().flatten());
            } else if let Some(row) = self.tx.todo.rows().get(self.row(at)) {
                let read = |id| Some(snap.first_with(id)?.task_id().index());
                let deps = raw_deps(&row.raw);
                to.extend(
                    deps.filter_map(|id| read(id).or_else(|| self.place(id))),
                );
            }
            ends.push(to.len());
        }
        (to, ends)
    }

    /// The name of what is at a place, by its line as written.
    fn name(&self, place: usize) -> Name {
        let (tx, tasks) = (self.tx, self.tx.snapshot().tasks());
        let at = tasks.get(place).map(Task::line_ref);
        let new = || tx.todo.line_ref(self.row(place - tasks.len()));
        let at = at.unwrap_or_else(new);
        let position = tx.file(at.source).position(at.index);
        Tx::named_at(at, position, None).unwrap_or_else(|_| tx.row_name(at))
    }
}

/// The id a line went in with.
fn now<'a>(line: &'a Moved<'_>) -> &'a [u8] {
    line.copy.as_ref().map_or(&line.id, FoundId::bytes)
}

/// The list a paste leaves.
struct Left<'g> {
    snap: &'g Snapshot,
    /// See [`New::links`].
    links: &'g [Link],
    /// See [`New::waits`].
    waits: &'g (Vec<usize>, Vec<usize>),
}

impl Graph for Left<'_> {
    fn link(&self, node: usize, pos: usize) -> Option<usize> {
        let snap = self.snap;
        let Some(task) = snap.tasks().get(node) else {
            let (to, ends) = self.waits;
            let at = node - snap.tasks().len();
            let from = at.checked_sub(1).map_or(0, |before| ends[before]);
            return to.get(from..*ends.get(at)?)?.get(pos).copied();
        };
        let read = snap.waits(task);
        if let Some(to) = read.get(pos) {
            return Some(to.index());
        }
        let first = self.links.partition_point(|(from, _)| *from < node);
        let (from, to) = self.links.get(first + pos - read.len())?;
        (*from == node).then_some(*to)
    }
}

impl Tx {
    /// The loose links that would be on a loop of the list the paste leaves,
    /// were each link given; `met` is what the lines put in wait for.
    /// Most pastes have none that can be on one, and search nothing.
    pub(super) fn on_loops<'a>(
        &self,
        paste: &Pasted<'a>,
        met: &Waits,
    ) -> Option<Off<'a>> {
        let new = New {
            tx: self,
            moved: paste.moved,
            ids: OnceCell::new(),
        };
        let mut given = new.given(paste);
        let roots = new.suspects(&given, met);
        if roots.is_empty() {
            return None;
        }
        let waits = new.waits(met);
        let search = |links| {
            let graph = Left {
                snap: self.snapshot(),
                links,
                waits: &waits,
            };
            let len = new.first() + paste.moved.len();
            Rounds::new(graph, len, roots.iter().copied())
        };
        let (all, rest);
        all = new.links(&given);
        let mut on = search(&all);
        // what the paste does not give closes no loop
        let n = given.len();
        given.retain(|g| !on.has(g.link) || self.is_given(paste, g));
        if given.len() < n {
            rest = new.links(&given);
            on = search(&rest);
        }
        given.retain(|g| g.relink.loose && on.has(g.link));
        let key = |g: &Given<'a>| Some((g.relink.nr?, &g.line.id[..]));
        let id = &given.first()?.line.id;
        let of_first = given.iter().take_while(|g| g.line.id == *id);
        let first = of_first.min_by_key(|g| g.relink.nr)?;
        let path = on.round(first.link).iter().map(|&at| new.name(at));
        let (path, first) = (path.collect(), key(first)?);
        let mut links: Vec<_> = given.iter().filter_map(key).collect();
        links.sort_unstable();
        Some(Off { links, first, path })
    }

    /// Whether the paste gives the link: its dependent does not wait for the
    /// id as it is, and is as a cut left it.
    fn is_given(&self, paste: &Pasted<'_>, given: &Given<'_>) -> bool {
        let (line, relink) = (given.line, given.relink);
        self.todo.rows().get(given.row).is_some_and(|row| {
            raw_deps(&row.orig).all(|id| *id != *line.id)
                && paste.cut_of(relink, line.older, &row.orig).is_some()
        })
    }
}

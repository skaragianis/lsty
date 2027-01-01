//! Which links a paste leaves off: those that are loose ([`Relink::loose`])
//! and would be on a loop.

use std::{
    cell::{Cell, OnceCell},
    collections::HashMap,
};

use super::{Moved, Pasted, Relink, cut_of};
use crate::{
    errs::{FoundId, Name, Nr},
    list::{Graph, Rounds, Task},
    ops::tx::Tx,
    todotxt::raw_deps,
};

/// Whether a link that `moved` gives back is loose.
pub(in crate::ops) fn has_loose(moved: &[Moved<'_>]) -> bool {
    moved.iter().any(|m| m.relink.iter().any(|r| r.loose))
}

/// The links a paste leaves off, in the order of the line of the dependent
/// and the id of the line yanked, the first that the message says of them with
/// the loop it would be on: one loop is named, whatever their number.
pub(super) struct Off<'a>(Vec<(Key<'a>, Loop)>);

/// The line of a dependent, and the id of the line yanked.
type Key<'a> = (Nr, &'a [u8]);

/// The tasks on a loop, the first again at the end; none where it is not
/// named, and once it is said.
type Loop = Cell<Vec<Name>>;

impl Off<'_> {
    /// The loop for which the link of the dependent on line `nr` to the line
    /// yanked with the id `id` is left off.
    pub(super) fn of(&self, nr: Option<Nr>, id: &[u8]) -> Option<&Loop> {
        let key = (nr?, id);
        let at = self.0.binary_search_by_key(&key, |(key, _)| *key).ok()?;
        self.0.get(at).map(|(_, path)| path)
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
    /// `named`, or one that a task as read waits for. No other can be on a
    /// loop.
    fn suspects(&self, given: &[Given<'_>], named: &[usize]) -> Vec<usize> {
        let snap = self.tx.snapshot();
        let mut waited = vec![false; self.first()];
        let read = snap.tasks().iter().flat_map(|t| snap.waits(t));
        for to in read.map(|t| t.index()).chain(named.iter().copied()) {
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
struct Left<'g, 'a> {
    new: &'g New<'g, 'a>,
    /// See [`New::links`].
    links: &'g [Link],
    /// Where the links of each line put in lead, once a search asks.
    waits: &'g [OnceCell<Vec<usize>>],
}

impl Left<'_, '_> {
    /// Where the links of the line at `at` of those put in lead.
    fn waits(&self, at: usize) -> Option<&[usize]> {
        let (new, tx) = (self.new, self.new.tx);
        let waits = self.waits.get(at)?.get_or_init(|| {
            let line = tx.todo.rows().get(new.row(at));
            let deps = line.into_iter().flat_map(|row| raw_deps(&row.raw));
            let snap = tx.snapshot();
            let read = |id| Some(snap.first_with(id)?.task_id().index());
            deps.filter_map(|id| read(id).or_else(|| new.place(id)))
                .collect()
        });
        Some(waits)
    }
}

impl Graph for Left<'_, '_> {
    fn link(&self, node: usize, pos: usize) -> Option<usize> {
        let snap = self.new.tx.snapshot();
        let Some(task) = snap.tasks().get(node) else {
            return self.waits(node - snap.tasks().len())?.get(pos).copied();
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
    /// were each link given; `named` are the tasks that the lines put in wait
    /// for. Most pastes have none that can be on one, and search nothing.
    pub(super) fn on_loops<'a>(
        &self,
        paste: &Pasted<'a>,
        named: &[usize],
    ) -> Option<Off<'a>> {
        let new = New {
            tx: self,
            moved: paste.moved,
            ids: OnceCell::new(),
        };
        let mut given = new.given(paste);
        let roots = new.suspects(&given, named);
        if roots.is_empty() {
            return None;
        }
        let waits = vec![OnceCell::new(); paste.moved.len()];
        let search = |links| {
            let graph = Left {
                new: &new,
                links,
                waits: &waits,
            };
            let len = new.first() + waits.len();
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
        let left = given.iter().filter(|g| g.relink.loose && on.has(g.link));
        let mut left: Vec<_> = left
            .filter_map(|g| Some(((g.relink.nr?, &g.line.id[..]), g.link)))
            .collect();
        let first = left.first().map(|((_, id), _)| *id);
        left.sort_unstable_by_key(|(key, _)| *key);
        let named = left.iter().position(|((_, id), _)| Some(*id) == first);
        let off = left.into_iter().enumerate().map(|(i, (key, link))| {
            let path = if Some(i) == named {
                on.round(link).iter().map(|&at| new.name(at)).collect()
            } else {
                Vec::new()
            };
            (key, Cell::new(path))
        });
        Some(Off(off.collect()))
    }

    /// Whether the paste gives the link: its dependent does not wait for the
    /// id as it is, and is as a cut left it.
    fn is_given(&self, paste: &Pasted<'_>, given: &Given<'_>) -> bool {
        let (line, relink) = (given.line, given.relink);
        self.todo.rows().get(given.row).is_some_and(|row| {
            raw_deps(&row.orig).all(|id| *id != *line.id)
                && cut_of(relink, line.older, &row.orig, paste.today).is_some()
        })
    }
}

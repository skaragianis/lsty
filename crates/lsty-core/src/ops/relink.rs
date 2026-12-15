//! Giving the dependents of a moved task their `dep:` back.

use std::collections::{HashMap, HashSet};

use super::{
    cascade::follow,
    staged::{Path, Row, StagedFile},
    tx::Tx,
};
use crate::{
    errs::{Clause, Fixed, FoundId, Msg, Name, Nr, Of, Source, lossy},
    todotxt::Line,
};

/// The `dep:` links of the todo file as staged: for each id, the ids it
/// waits for.
pub(super) type Graph = HashMap<Vec<u8>, Vec<Vec<u8>>>;

/// A dependent that a delete unlinked: where its line is now, and its
/// text before the delete and after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relink {
    /// The number of its line in the todo file; `None` when the line is
    /// known to be gone.
    pub nr: Option<Nr>,
    /// An outside edit moved the line or made it a twin: it is not to be
    /// written on, whatever it reads.
    pub lost: bool,
    /// The line before the delete took `dep:` from it.
    pub before: Vec<u8>,
    /// The line as the delete left it.
    pub after: Vec<u8>,
}

/// An own line that went in as a move, or as a copy.
pub(super) struct Moved<'a> {
    /// Its id, or empty.
    pub(super) id: Vec<u8>,
    /// The new id of a copy, which its dependents wait for instead.
    pub(super) copy: Option<FoundId>,
    pub(super) relink: &'a [Relink],
}

/// What the restores of one paste share: for each id that went in only as
/// a copy, the copy's id; and, once built, the links a move reads and
/// where each row of the todo file is written (a restore moves none).
struct Shared {
    copies: HashMap<Vec<u8>, FoundId>,
    graph: Option<Graph>,
    named: bool,
    positions: Option<Vec<Option<usize>>>,
}

impl Shared {
    /// Where row `index` of `todo` is written: the first by a scan, the
    /// next from the positions of every row, built once.
    fn position(&mut self, todo: &StagedFile, index: usize) -> Option<usize> {
        if !std::mem::replace(&mut self.named, true) {
            return todo.position(index);
        }
        let positions = self.positions.get_or_insert_with(|| todo.positions());
        positions.get(index).copied().flatten()
    }
}

/// Restores the dependents of the pasted lines and says so.
pub(super) fn relink(tx: &mut Tx, moved: &[Moved<'_>]) {
    let mut shared = Shared {
        copies: copies_of(moved),
        graph: None,
        named: false,
        positions: None,
    };
    let mut nrs = Vec::new();
    let mut warns = Vec::new();
    for line in moved {
        for dependent in line.relink {
            match tx.restore(&mut shared, line, dependent) {
                Ok(Some(nr)) if !nrs.contains(&nr) => nrs.push(nr),
                Ok(_) => {}
                Err(warning) => warns.push(warning),
            }
        }
    }
    if !nrs.is_empty() {
        tx.say(Clause::Relinked(nrs));
    }
    for warning in warns {
        tx.say(warning);
    }
}

/// For each id of `moved` that went in only as a copy, the copy's id.
fn copies_of(moved: &[Moved<'_>]) -> HashMap<Vec<u8>, FoundId> {
    let mut copies: HashMap<_, _> = (moved.iter())
        .filter_map(|m| Some((m.id.clone(), m.copy.clone()?)))
        .collect();
    for line in moved.iter().filter(|m| m.copy.is_none()) {
        copies.remove(&line.id);
    }
    copies
}

/// The id of a line, or empty.
fn id_text(raw: &[u8]) -> Vec<u8> {
    Line::parse(raw).tags().id.map_or_default(<[u8]>::to_vec)
}

fn graph_of(tx: &Tx) -> Graph {
    let mut graph = Graph::new();
    for &i in tx.todo.order() {
        let Some(row) = tx.todo.rows().get(i) else {
            continue;
        };
        let line = Line::parse_shared(&row.raw);
        let tags = line.tags();
        if let Some(id) = tags.id {
            let deps = tags.deps.into_iter().map(<[u8]>::to_vec);
            graph.entry(id.to_vec()).or_default().extend(deps);
        }
    }
    graph
}

impl Moved<'_> {
    /// The id a dependent waits for again: the line's, or its copy's.
    fn to(&self) -> &[u8] {
        self.copy.as_ref().map_or(&self.id, FoundId::bytes)
    }
}

impl Tx {
    /// Puts the dependent of `relink` back as it was, each `dep:` on an id
    /// copied made one on the copy: its number, or the warning why
    /// not. A copy's dependent that waits for the line's id again is left
    /// as it is, unsaid; a loop a copy closes is written, as a paste says
    /// each loop it makes. A dependent several lines unlinked is written
    /// once: each of its links holds it as the cut found it, so the first
    /// writes it with all its links back and the rest find it written.
    fn restore(
        &mut self,
        shared: &mut Shared,
        line: &Moved<'_>,
        relink: &Relink,
    ) -> Result<Option<Name>, Msg> {
        let text = lossy(&line.id);
        let gone = || Msg::from(Clause::DependentGone(text.clone()));
        let index = self.dependent_of(relink, &text)?.ok_or_else(gone)?;
        let at = self.todo.line_ref(index);
        let position = shared.position(&self.todo, index);
        let name = Self::named_at(at, position).map_err(|_| gone())?;
        let row = &self.todo.rows()[index];
        let waits = || {
            let orig = Line::parse_shared(&row.orig);
            orig.tags().deps.contains(&&line.id[..])
        };
        if line.copy.is_some() && waits() {
            return Ok(None);
        }
        let back = follow(&shared.copies, &Line::parse(&relink.before));
        if back.as_ref().is_some_and(|b| *row.raw == *b.raw()) {
            return Ok(Some(name));
        }
        let unchanged = !relink.lost && *row.orig == *relink.after;
        let Some(back) = back.filter(|_| unchanged) else {
            let said = name.of(Of::Fixed(Fixed::ChangedSince));
            return Err(said.with(Clause::Unrestored(text)));
        };
        if self.closes(&mut shared.graph, line, relink) {
            return Err(name.of(Of::WouldCloseCycle(text)));
        }
        if let Some(row) = self.todo.rows_mut().get_mut(index) {
            row.raw = back.shared();
            row.path = row.path.max(Path::Action);
        }
        self.side.push(at);
        Ok(Some(name))
    }

    /// Whether the link `relink` gives back to `line` would close a loop,
    /// as a move refuses; else it joins the graph a later move reads.
    fn closes(
        &self,
        graph: &mut Option<Graph>,
        line: &Moved<'_>,
        relink: &Relink,
    ) -> bool {
        let dependent = id_text(&relink.before);
        // a copy closes a loop as any paste does: it is said with the rest
        if line.copy.is_none() {
            let graph = graph.get_or_insert_with(|| graph_of(self));
            if closes_cycle(graph, line.to(), &dependent) {
                return true;
            }
        }
        if let Some(graph) = graph {
            graph.entry(dependent).or_default().push(line.to().to_vec());
        }
        false
    }

    /// The row the dependent of `relink` stands on, none when it is gone,
    /// or the warning that the list lost it.
    fn dependent_of(
        &self,
        relink: &Relink,
        text: &str,
    ) -> Result<Option<usize>, Msg> {
        let Some(nr) = relink.nr else {
            return Ok(None);
        };
        let landed = self.landing.as_ref().map_or_else(
            || Some(nr.index()),
            |landing| landing.line(Source::Todo, nr.index()),
        );
        let Some(index) = landed else {
            let said = Msg::from(Clause::DependentChanged(text.to_owned()));
            return Err(said.with(Clause::Unrestored(text.to_owned())));
        };
        let blank = |row: &Row| Line::is_blank_text(&row.orig);
        if self.todo.rows().get(index).is_none_or(blank) {
            return Ok(None);
        }
        Ok(Some(index))
    }
}

/// Whether `id` already waits for `dependent`, through any number of
/// tasks: a link from `dependent` to `id` would close a loop.
pub(super) fn closes_cycle(
    graph: &Graph,
    id: &[u8],
    dependent: &[u8],
) -> bool {
    let mut seen: HashSet<&[u8]> = HashSet::new();
    let mut stack: Vec<&[u8]> = vec![id];
    while let Some(at) = stack.pop() {
        if at == dependent {
            return true;
        }
        if !seen.insert(at) {
            continue;
        }
        let next = graph.get(at).into_iter().flatten();
        stack.extend(next.map(Vec::as_slice));
    }
    false
}

//! A panel of the sidebar: its entries, its cursor and its view.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use lsty_core::{
    config::Hidden,
    errs::lossy,
    list::{Rolled, Snapshot},
    theme::Slot,
    todotxt::{Kind, name_levels, name_parent, sigil},
};

use crate::{
    connective::{self, Term},
    motion::Step,
    rows::Shows,
    sizes::Sizes,
    text::{RULE, Span, fit, pad, scrolled, width, width_of, window},
};

/// The count of each project or context by name.
pub(crate) type Counts = BTreeMap<Vec<u8>, Rolled>;

/// The columns of the marker that stands before a label.
const MARKER: usize = 1;
/// The columns between a label and its count.
const COUNT_GAP: usize = 1;
/// The columns that a level of the tree is indented by.
const INDENT: usize = 2;
const CHEVRON_OPEN: &str = "▾";
const CHEVRON_SHUT: &str = "▸";

/// One row of a panel.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    label: Vec<Span<'static>>,
    count: String,
    kind: RowKind,
    /// What marks the entry when it filters the list.
    mark: Option<&'static str>,
}

/// What an entry is.
#[derive(Clone, Debug)]
enum RowKind {
    /// The line between the groups of the Filters panel.
    Rule,
    /// A project or context of a tree; `parent` when it has children.
    Node { name: Vec<u8>, parent: bool },
    /// A line of text that can be the panel's active entry.
    Filter { name: Vec<u8> },
    /// A line of text with a checkbox for a show switch.
    Toggle(Hidden),
}

/// The switch an entry flips and the name it selects.
type Identity<'a> = (Option<Hidden>, &'a [u8]);

impl Entry {
    /// The line between the groups of the Filters panel.
    pub(crate) const fn rule() -> Self {
        Self {
            label: Vec::new(),
            count: String::new(),
            kind: RowKind::Rule,
            mark: None,
        }
    }

    /// A filter: a line of text that can be the panel's active entry.
    pub(crate) fn filter(name: &str, mark: Option<&'static str>) -> Self {
        let label = vec![Span::new(name.to_owned(), Some(Slot::Text))];
        Self {
            label,
            count: String::new(),
            kind: RowKind::Filter {
                name: name.as_bytes().to_vec(),
            },
            mark,
        }
    }

    /// A show toggle, a line of text with a checkbox.
    pub(crate) fn toggle(what: Hidden, text: String) -> Self {
        let label = vec![Span::new(text, Some(Slot::Text))];
        Self {
            label,
            count: String::new(),
            kind: RowKind::Toggle(what),
            mark: None,
        }
    }

    /// What makes two entries the same: the project or context, or the
    /// switch. None for a line between groups.
    fn identity(&self) -> Option<Identity<'_>> {
        let key = (self.toggles(), self.name());
        (key.0.is_some() || !key.1.is_empty()).then_some(key)
    }

    /// The show toggle the entry switches, when it is one.
    pub(crate) const fn toggles(&self) -> Option<Hidden> {
        match self.kind {
            RowKind::Toggle(what) => Some(what),
            RowKind::Rule | RowKind::Node { .. } | RowKind::Filter { .. } => {
                None
            }
        }
    }

    /// Whether the entry is a line between groups.
    pub(crate) const fn is_rule(&self) -> bool {
        matches!(self.kind, RowKind::Rule)
    }

    /// Whether the entry is a project or context with children.
    const fn is_parent(&self) -> bool {
        matches!(self.kind, RowKind::Node { parent: true, .. })
    }

    /// The column of the fold mark of a node, counted from the first
    /// cell of the row; `None` for an entry without children. The first
    /// span of the label of a node is its indent.
    pub(crate) fn chevron_col(&self) -> Option<usize> {
        if !self.is_parent() {
            return None;
        }
        Some(MARKER + self.label.first().map_or(0, Span::cells))
    }

    /// The project or context that selecting the entry makes active.
    pub(crate) fn name(&self) -> &[u8] {
        match &self.kind {
            RowKind::Node { name, .. } | RowKind::Filter { name } => name,
            RowKind::Rule | RowKind::Toggle(_) => &[],
        }
    }

    /// The cells the entry wants: marker, label and count.
    fn natural(&self) -> usize {
        if self.is_rule() {
            return 0;
        }
        let count = if self.count.is_empty() {
            0
        } else {
            COUNT_GAP + width_of(&self.count)
        };
        MARKER + width(&self.label) + count
    }

    /// The label, in the selection style when the entry is active.
    fn shown(&self) -> Vec<Span<'static>> {
        let mut label = self.label.clone();
        if self.mark.is_some() {
            for span in label.iter_mut().filter(|s| s.slot.is_some()) {
                span.slot = Some(Slot::Selection);
            }
        }
        label
    }

    /// The spans of the entry, `inner` cells wide before padding.
    pub(crate) fn spans(&self, inner: usize) -> Vec<Span<'_>> {
        if self.is_rule() {
            let dashes = RULE.repeat(inner.saturating_sub(MARKER + 1));
            return vec![
                Span::new(" ", None),
                Span::new(dashes, Some(Slot::Muted)),
            ];
        }
        let count = Span::new(self.count.as_str(), Some(Slot::Muted));
        let gap = if self.count.is_empty() { 0 } else { COUNT_GAP };
        let room = inner.saturating_sub(MARKER + count.cells() + gap);
        let label = fit(self.shown(), room);
        let blank =
            inner.saturating_sub(MARKER + width(&label) + count.cells());
        let mark = match self.mark {
            Some(mark) => Span::new(mark, Some(Slot::Selection)),
            None => Span::new(" ", None),
        };
        let mut out = vec![mark];
        out.extend(label);
        out.push(Span::blanks(blank, None));
        out.push(count);
        out
    }
}

/// The projects or contexts whose parent is the key, in byte order.
type Kids<'a> = BTreeMap<&'a [u8], Vec<&'a [u8]>>;

/// How an entry of a tree is labelled, indented and counted.
struct Tree<'a> {
    kind: Kind,
    /// The slot of the names: `project` or `context`.
    slot: Slot,
    active: &'a [Term],
    nodes: &'a Counts,
    folded: &'a BTreeSet<Vec<u8>>,
    kids: Kids<'a>,
}

impl<'a> Tree<'a> {
    fn new(
        kind: Kind,
        active: &'a [Term],
        nodes: &'a Counts,
        folded: &'a BTreeSet<Vec<u8>>,
    ) -> Self {
        let mut kids = Kids::new();
        for name in nodes.keys() {
            kids.entry(name_parent(name)).or_default().push(name);
        }
        let slot = if matches!(kind, Kind::Context) {
            Slot::Context
        } else {
            Slot::Project
        };
        Self {
            kind,
            slot,
            active,
            nodes,
            folded,
            kids,
        }
    }

    /// The entries, each parent followed by its children, as far as the
    /// folds let them show.
    fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let top = self.kids.get(&b""[..]).map_or(&[][..], Vec::as_slice);
        let mut stack = vec![(top.iter(), 0_usize)];
        while let Some((names, depth)) = stack.last_mut() {
            let depth = *depth;
            let Some(&name) = names.next() else {
                stack.pop();
                continue;
            };
            out.push(self.entry(name, depth));
            if self.folded.contains(name) {
                continue;
            }
            if let Some(kids) = self.kids.get(name) {
                stack.push((kids.iter(), depth + 1));
            }
        }
        out
    }

    fn entry(&self, name: &[u8], depth: usize) -> Entry {
        let parent = name_parent(name);
        let tail = name.get(parent.len()..).unwrap_or_default();
        let text = lossy(tail);
        let label = if parent.is_empty() {
            format!("{}{text}", sigil(self.kind))
        } else {
            text
        };
        let mut spans = vec![Span::blanks(INDENT * depth, None)];
        let has_kids = self.kids.contains_key(name);
        if has_kids {
            spans.push(Span::new(self.chevron(name), Some(Slot::Muted)));
        }
        spans.push(Span::new(label, Some(self.slot)));
        let mark = connective::mark(self.active, name);
        let count = self.nodes.get(name).map_or_default(|n| n.count);
        Entry {
            label: spans,
            count: format!("{}/{}", count.open, count.total),
            kind: RowKind::Node {
                name: name.to_vec(),
                parent: has_kids,
            },
            mark,
        }
    }

    fn chevron(&self, name: &[u8]) -> &'static str {
        if self.folded.contains(name) {
            CHEVRON_SHUT
        } else {
            CHEVRON_OPEN
        }
    }
}

/// One of the three lists of the sidebar.
#[derive(Debug)]
pub(crate) struct Panel {
    /// The kind of names a tree holds; `None` for a plain list.
    pub(crate) kind: Option<Kind>,
    /// The names the tasks of the todo file carry, and those of `active`.
    nodes: Counts,
    /// The reading and the switches `nodes` was counted for.
    counted: Option<(u32, Shows)>,
    folded: BTreeSet<Vec<u8>>,
    /// The projects or contexts the filter text names.
    pub(crate) active: Vec<Term>,
    pub(crate) entries: Vec<Entry>,
    /// The widest entry, with every tree unfolded.
    pub(crate) natural: usize,
    pub(crate) cursor: usize,
    pub(crate) top: usize,
}

impl Panel {
    /// A tree whose top level holds names of `kind`.
    pub(crate) fn tree(kind: Kind) -> Self {
        Self {
            kind: Some(kind),
            ..Self::list()
        }
    }

    /// A plain list.
    pub(crate) fn list() -> Self {
        Self {
            kind: None,
            nodes: BTreeMap::new(),
            counted: None,
            folded: BTreeSet::new(),
            active: Vec::new(),
            entries: Vec::new(),
            natural: 0,
            cursor: 0,
            top: 0,
        }
    }

    /// Lists the names that the tasks of the todo file carry and those of
    /// `text` (what the filter text holds of this kind), with the levels
    /// above them, marks those of `text` and lays the tree out again.
    pub(crate) fn list_names(
        &mut self,
        snap: &Snapshot,
        shows: Shows,
        text: Vec<Term>,
    ) {
        let Some(kind) = self.kind else { return };
        let of = Some((snap.serial(), shows));
        let named: Vec<_> =
            text.iter().flat_map(|t| name_levels(&t.name)).collect();
        if self.counted != of {
            // Freed before the count, so that memory never holds two.
            self.nodes.clear();
            let open = |task: &_| shows.holds(task, &[]);
            self.nodes = snap.rolled_counts(kind, open, &named);
            self.counted = of;
        }
        self.nodes
            .retain(|name, n| n.in_todo || named.contains(&name.as_slice()));
        for name in named {
            if !self.nodes.contains_key(name) {
                let count = snap.done_count(kind, name);
                self.nodes.insert(name.to_vec(), count);
            }
        }
        self.active = text;
        let none = BTreeSet::new();
        let open = Tree::new(kind, &self.active, &self.nodes, &none).entries();
        self.natural = natural_of(&open);
        self.refill();
    }

    /// Replaces the entries of a plain list.
    pub(crate) fn set_entries(&mut self, entries: Vec<Entry>) {
        self.natural = natural_of(&entries);
        self.entries = entries;
    }

    fn refill(&mut self) {
        let Some(kind) = self.kind else { return };
        let tree = Tree::new(kind, &self.active, &self.nodes, &self.folded);
        self.entries = tree.entries();
    }

    fn selectable(&self) -> Vec<usize> {
        let rows = self.entries.iter().enumerate();
        rows.filter(|(_, e)| !e.is_rule()).map(|(i, _)| i).collect()
    }

    /// Moves the cursor and the view. The cursor goes among the entries
    /// that can be selected (the rules between groups do not count as
    /// rows) and the view follows; a motion of the view works on the rows
    /// as drawn, and the cursor then takes the nearest entry in view.
    pub(crate) fn go(&mut self, step: Step, rows: usize) {
        let sel = self.selectable();
        if step.works_on_view() {
            let pane = Sizes::flat(self.entries.len(), rows);
            let (at, top) = step.to(pane, Some(self.cursor), self.top);
            let picks = sel.iter().copied();
            self.cursor = picks
                .clone()
                .find(|&i| i >= at && i < top + rows)
                .or_else(|| picks.rev().find(|&i| i <= at))
                .unwrap_or(self.cursor);
            self.top = top;
        } else {
            let at = sel.iter().position(|&i| i == self.cursor);
            let (to, _) = step.to(Sizes::flat(sel.len(), rows), at, 0);
            self.cursor = sel.get(to).copied().unwrap_or(self.cursor);
            self.scroll(rows);
        }
    }

    /// Moves the view the least amount that shows the cursor entry.
    pub(crate) fn scroll(&mut self, rows: usize) {
        self.top = window(self.top, self.cursor, self.entries.len(), rows);
    }

    /// Puts the cursor back on the entry it was on, found by name among
    /// the entries now, or on the next entry that is still there. `was`
    /// are the entries the cursor stood among. The view follows the
    /// cursor if it was in view (`seen`), else it only stays inside the
    /// entries.
    pub(crate) fn land(&mut self, was: &[Entry], seen: bool, rows: usize) {
        let last = self.entries.len().saturating_sub(1);
        let after = was.get(self.cursor..).unwrap_or_default();
        // The cursor's own entry is looked for by a pass; the entries after
        // it, many, by an index built only then.
        let found = after
            .first()
            .and_then(|e| {
                let key = e.identity()?;
                self.entries
                    .iter()
                    .position(|now| now.identity() == Some(key))
            })
            .or_else(|| {
                // Reversed, so that the first of equal entries is kept.
                let entries = self.entries.iter().enumerate().rev();
                let at: HashMap<_, _> = entries
                    .filter_map(|(i, now)| Some((now.identity()?, i)))
                    .collect();
                after.iter().find_map(|e| at.get(&e.identity()?)).copied()
            });
        let past = if self.cursor < was.len() {
            last
        } else {
            self.cursor.min(last)
        };
        self.cursor = found.unwrap_or(past);
        if seen {
            self.scroll(rows);
        } else {
            self.top = scrolled(self.top, 0, self.entries.len(), rows);
        }
    }

    /// Whether the cursor entry is in view.
    pub(crate) fn seen(&self, rows: usize) -> bool {
        (self.top..self.top.saturating_add(rows)).contains(&self.cursor)
    }

    /// Folds the nodes named `names`.
    pub(crate) fn set_folded(&mut self, names: &[String]) {
        self.folded = names.iter().map(|n| n.as_bytes().to_vec()).collect();
    }

    /// The folded nodes that exist and are text, in order.
    pub(crate) fn folded_names(&self) -> Vec<String> {
        self.folded
            .iter()
            .filter(|name| self.nodes.contains_key(*name))
            .filter_map(|name| String::from_utf8(name.clone()).ok())
            .collect()
    }

    /// Puts the cursor on entry `at` and folds the node there, or
    /// unfolds it when it is folded. Returns whether a node changed.
    pub(crate) fn flip_fold(&mut self, at: usize) -> bool {
        self.cursor = at;
        self.entries.get(at).is_some_and(Entry::is_parent)
            && (self.unfold() || self.fold())
    }

    /// The node `fold` would fold: the one under the cursor, or the parent
    /// of a leaf, when it is not folded yet.
    pub(crate) fn to_fold(&self) -> Option<&[u8]> {
        let entry = self.entries.get(self.cursor)?;
        let RowKind::Node { name, parent } = &entry.kind else {
            return None;
        };
        let target = if *parent { name } else { name_parent(name) };
        (!target.is_empty() && !self.folded.contains(target)).then_some(target)
    }

    /// The node `unfold` would unfold: the one under the cursor, when it is
    /// folded.
    pub(crate) fn to_unfold(&self) -> Option<&[u8]> {
        let entry = self.entries.get(self.cursor)?;
        (entry.is_parent() && self.folded.contains(entry.name()))
            .then(|| entry.name())
    }

    /// Folds what `to_fold` names. Returns whether a node changed.
    pub(crate) fn fold(&mut self) -> bool {
        let Some(target) = self.to_fold().map(<[u8]>::to_vec) else {
            return false;
        };
        self.folded.insert(target.clone());
        self.settle(&target);
        true
    }

    /// Unfolds what `to_unfold` names. Returns whether a node changed.
    pub(crate) fn unfold(&mut self) -> bool {
        let Some(target) = self.to_unfold().map(<[u8]>::to_vec) else {
            return false;
        };
        self.folded.remove(&target);
        self.settle(&target);
        true
    }

    /// Lays the tree out again and puts the cursor on `name`.
    fn settle(&mut self, name: &[u8]) {
        self.refill();
        let at = self.entries.iter().position(|e| e.name() == name);
        self.cursor = at.unwrap_or(self.cursor);
    }
}

fn natural_of(entries: &[Entry]) -> usize {
    entries.iter().map(Entry::natural).max().unwrap_or(0)
}

/// Spans of one row of `entry`, padded to `inner` cells.
pub(crate) fn row_spans(entry: &Entry, inner: usize) -> Vec<Span<'_>> {
    let mut spans = entry.spans(inner);
    pad(&mut spans, inner, None);
    spans
}

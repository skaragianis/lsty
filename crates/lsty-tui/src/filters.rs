//! The one filter text: the catalog of named filters the Filters panel
//! lists, and what a panel pick writes into the text.

use std::{cmp::Reverse, time::Duration};

use lsty_core::{
    config::{Config, Warning},
    errs::quote,
    keys::Action,
    query::Query,
    todotxt::Kind,
};

use crate::{
    connective::{self, Term},
    filter::Filter,
    focus::Focus,
    messages,
    model::Model,
    msg::{Cmd, Msg},
    panel::Counts,
    sidebar::FILTERS,
};

/// How long after the last panel step the list is filtered again, so that
/// stepping through the states shows none of the views in between.
const REFILTER: Duration = Duration::from_millis(50);

/// The panel steps that the list has not caught up with.
#[derive(Debug, Default)]
pub(crate) struct Refilter {
    /// Counts the steps, so that only the timer of the last one acts.
    pub(crate) serial: u64,
    pub(crate) owed: bool,
}

impl Refilter {
    /// The timer for the steps taken since the count was `step`.
    pub(crate) fn timer(&self, step: u64) -> Option<Cmd> {
        (self.serial != step).then_some(Cmd::After {
            delay: REFILTER,
            msg: Msg::Refilter(self.serial),
        })
    }
}

/// One filter of the Filters panel: its name and the filter text a pick
/// writes, parsed once into the terms it stands for.
pub(crate) struct Entry {
    /// What the panel lists.
    pub(crate) name: String,
    pub(crate) filter: Filter,
}

/// The catalog entry named `name`, when the catalog has one.
fn named<'a>(catalog: &'a [Entry], name: &[u8]) -> Option<&'a Entry> {
    catalog.iter().find(|e| e.name.as_bytes() == name)
}

/// The narrowing filters, then the saved ones that parse, in the order
/// of the config. A saved filter that has the name of a narrowing filter
/// takes its place. A saved filter that does not parse is left out, with
/// a warning.
pub(crate) fn catalog(config: &Config) -> (Vec<Entry>, Vec<Warning>) {
    let mut saved: Vec<(&str, Filter)> = Vec::new();
    let mut warnings = Vec::new();
    for filter in &config.filters {
        match Filter::parse(&filter.query) {
            Ok(parsed) => saved.push((filter.name.as_str(), parsed)),
            Err(e) => warnings.push(Warning::config(format!(
                "filters: {}: {}",
                quote(&filter.name),
                messages::hinted(&e)
            ))),
        }
    }
    let builtins = Query::builtins(config.upcoming_days);
    let mut entries: Vec<Entry> = builtins
        .iter()
        .map(|(name, text)| {
            let own = saved.iter_mut().rev().find(|(n, _)| n == name);
            let filter = own.map_or_else(
                || Filter::parse(text).unwrap_or_default(),
                |(_, f)| std::mem::take(f),
            );
            Entry {
                name: (*name).to_owned(),
                filter,
            }
        })
        .collect();
    let kept = saved
        .into_iter()
        .filter(|(n, _)| !builtins.iter().any(|(b, _)| b == n));
    entries.extend(kept.map(|(name, filter)| Entry {
        name: name.to_owned(),
        filter,
    }));
    (entries, warnings)
}

/// Replaces the terms of `filter` at `positions` with `with`, in the
/// place of the first of them; appends `with` at the end when
/// `positions` is empty.
fn splice_words(
    filter: &Filter,
    positions: &[usize],
    with: &[String],
) -> String {
    let words: Vec<&str> =
        filter.terms().iter().map(|(w, _)| w.as_str()).collect();
    let start = positions.iter().min().copied();
    let mut out: Vec<String> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if Some(i) == start {
            out.extend(with.iter().cloned());
        }
        if !positions.contains(&i) {
            out.push((*word).to_owned());
        }
    }
    if start.is_none() {
        out.extend(with.iter().cloned());
    }
    out.join(" ")
}

/// Rewrites what `filter` holds of `kind`, as `change` leaves it after
/// acting on the terms it holds now.
fn edit_in_text(
    filter: &Filter,
    kind: Kind,
    change: impl FnOnce(&mut Vec<Term>),
) -> String {
    let found = connective::written(filter.terms(), kind);
    let mut active: Vec<Term> =
        found.iter().map(|(_, term)| term.clone()).collect();
    let positions: Vec<usize> = found.iter().map(|&(i, _)| i).collect();
    change(&mut active);
    let with: Vec<String> = connective::terms(kind, &active)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    splice_words(filter, &positions, &with)
}

/// What stepping the project or context `name` writes into `filter`'s
/// text: the form `/` already writes it in, for each step of `x`.
fn step_in_text(filter: &Filter, kind: Kind, name: &[u8]) -> String {
    edit_in_text(filter, kind, |active| connective::step(active, name))
}

/// The names stale for a kind, found in one pass over the filter text.
pub(crate) type Stale<'a> = (Kind, &'a [Vec<u8>]);

/// What `filter`'s text holds once the names `stale` lists, of each
/// kind, are gone from it: one splice over the positions of both kinds,
/// found in `filter` itself, never an intermediate re-parse.
pub(crate) fn drop_stale_in_text(
    filter: &Filter,
    stale: &[Stale<'_>],
) -> String {
    let mut positions = Vec::new();
    let mut with = Vec::new();
    for &(kind, names) in stale {
        let found = connective::written(filter.terms(), kind);
        let mut active: Vec<Term> =
            found.iter().map(|(_, term)| term.clone()).collect();
        positions.extend(found.iter().map(|&(i, _)| i));
        for name in names {
            connective::drop_name(&mut active, name);
        }
        with.extend(
            connective::terms(kind, &active).into_iter().map(|(_, t)| t),
        );
    }
    splice_words(filter, &positions, &with)
}

/// Where as many of `entry`'s own terms as still stand in `filter` are,
/// each matched once, in the order `entry`'s text writes them: compared
/// as parsed terms, never as written text, so a phrase or a tab in a
/// saved filter still matches, and `is:open` never matches `due:<=+7d`.
fn standing_terms(filter: &Filter, entry: &Entry) -> Vec<usize> {
    let queries: Vec<&Query> = filter.terms().iter().map(|(_, q)| q).collect();
    let mut used = vec![false; queries.len()];
    entry
        .filter
        .terms()
        .iter()
        .filter_map(|(_, term)| {
            let at = queries
                .iter()
                .enumerate()
                .position(|(i, q)| !used[i] && *q == term)?;
            used[at] = true;
            Some(at)
        })
        .collect()
}

/// The catalog entry with the most terms, among those every one of whose
/// terms stands in `filter`, wherever they are and in any order; a tie
/// goes to the entry earliest in `catalog`. An entry some but not all of
/// whose terms stand is not a match: `is:open` alone never marks
/// Upcoming (`due:>=today due:<=+7d is:open`).
fn active_entry<'a>(
    filter: &Filter,
    catalog: &'a [Entry],
) -> Option<&'a Entry> {
    catalog
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            standing_terms(filter, e).len() == e.filter.terms().len()
                && !e.filter.terms().is_empty()
        })
        .max_by_key(|&(i, e)| (e.filter.terms().len(), Reverse(i)))
        .map(|(_, e)| e)
}

/// Replaces the terms the active catalog entry still has standing in
/// `filter`, when one is active, with `with`, or takes them out when
/// `with` is `None`; `with` goes at the end when no catalog entry is
/// active.
fn replace_entry(
    filter: &Filter,
    catalog: &[Entry],
    with: Option<&str>,
) -> String {
    let at = active_entry(filter, catalog)
        .map_or_else(Vec::new, |e| standing_terms(filter, e));
    let with: Vec<String> = with.map(str::to_owned).into_iter().collect();
    splice_words(filter, &at, &with)
}

/// What picking `entry` writes into `filter`'s text: its own text in
/// place of the terms the active catalog entry still has standing, or at
/// the end when none is active; when `entry` is itself the active one,
/// takes its standing terms out instead.
fn pick_in_text(filter: &Filter, catalog: &[Entry], entry: &Entry) -> String {
    let active = active_entry(filter, catalog);
    if active.is_some_and(|e| e.name == entry.name) {
        replace_entry(filter, catalog, None)
    } else {
        replace_entry(filter, catalog, Some(entry.filter.text()))
    }
}

impl Model {
    /// Sets the filter text to `text`, when it parses; left as it is
    /// otherwise, since every caller only ever writes text of its own
    /// building, from terms already parsed.
    pub(crate) fn try_set_filter(&mut self, text: &str) {
        if let Ok(filter) = Filter::parse(text) {
            self.set_filter(filter);
        }
    }

    /// Makes the filter that `start_filter` names the active one, as the
    /// filter text at launch, no change to take back.
    /// A name that no filter has is a warning.
    pub(crate) fn start_filter(&mut self) -> Option<Warning> {
        let name = self.deps.config.start_filter.clone()?;
        if let Some(why) = self.filter_missing(&name) {
            return Some(Warning::config(why));
        }
        let picked = named(&self.catalog, name.as_bytes())?;
        self.search = picked.filter.clone();
        None
    }

    /// Why no filter is called `name`, when none is.
    pub(crate) fn filter_missing(&self, name: &str) -> Option<String> {
        let missing = named(&self.catalog, name.as_bytes()).is_none();
        missing.then(|| format!("start_filter: no filter {}", quote(name)))
    }

    /// `:set start_filter`: the filter it names is written into the
    /// filter text at once, replacing the one there, or taken out when
    /// it is unset.
    pub(crate) fn show_start_filter(&mut self) {
        let name = self.deps.config.start_filter.clone();
        let with = name.and_then(|n| {
            named(&self.catalog, n.as_bytes())
                .map(|e| e.filter.text().to_owned())
        });
        let text = replace_entry(&self.search, &self.catalog, with.as_deref());
        self.try_set_filter(&text);
        self.refresh();
    }

    /// Acts on the entry under the cursor of the focused panel: a
    /// switch changes, a project or context steps in the filter text, or
    /// a Filters entry's text replaces the one written there.
    pub(crate) fn act_on_entry(&mut self) {
        if let Some(i) = self.focus.panel() {
            self.act_on_panel(i);
        }
    }

    /// Acts on the entry under the cursor of panel `i`, as
    /// `act_on_entry` does.
    pub(crate) fn act_on_panel(&mut self, i: usize) {
        let Some(panel) = self.panels.get(i) else {
            return;
        };
        let Some(entry) = panel.entries.get(panel.cursor) else {
            return;
        };
        if let Some(what) = entry.toggles() {
            self.shows.flip(what);
        } else if i == FILTERS {
            if let Some(picked) = named(&self.catalog, entry.name()) {
                let text = pick_in_text(&self.search, &self.catalog, picked);
                self.try_set_filter(&text);
            }
        } else if let Some(kind) = panel.kind {
            let text = step_in_text(&self.search, kind, entry.name());
            self.try_set_filter(&text);
        }
        self.rebuild_panels();
        self.scroll_panels();
        self.refilter.owed = true;
        self.refilter.serial += 1;
    }

    /// `clear_filters`: drops the filter text, keeping it to undo; the
    /// switches stay.
    pub(crate) fn clear_filters(&mut self) {
        if self.refused(Action::ClearFilters, 1) {
            return;
        }
        self.set_filter(Filter::default());
        self.refresh();
        self.message.say("filters cleared".to_owned());
    }

    /// Lists the rows again for the panel steps that wait for it. Only
    /// what is under way keeps its row: it started from what was drawn.
    pub(crate) fn flush_refilter(&mut self) {
        if self.refilter.owed {
            let keep = self.under_way();
            let place = if keep.contains(&self.cursor_place()) {
                self.cursor_place()
            } else {
                self.drawn_cursor()
            };
            self.sticky.age();
            self.sticky.drop_aged(&keep);
            self.sticky.hold_too(&keep);
            let view = self.view_offset();
            self.rebuild_rows();
            self.follow(place, view);
            self.unseen = true;
        }
    }

    /// `select_and_jump`: the focus goes to the list; nothing changes.
    pub(crate) fn select_and_jump(&mut self) {
        self.set_focus(Focus::List);
    }

    /// Picks the Filters entry `name` outright: used for `Doing` from
    /// the status line, which always shows it rather than toggle it.
    pub(crate) fn pick_filter_entry(&mut self, name: &[u8]) {
        let Some(entry) = named(&self.catalog, name) else {
            return;
        };
        let text = replace_entry(
            &self.search,
            &self.catalog,
            Some(entry.filter.text()),
        );
        self.try_set_filter(&text);
        self.refresh();
    }

    /// The projects or contexts of panel `i` that the filter text holds
    /// now, among those `counts` (freshly read, ahead of this rebuild)
    /// has an entry for, or that panel `i` already marked: a name with
    /// neither (one never there, like a saved filter's own sentinel, or
    /// gone from the file with its row no longer held) stays in the text
    /// but marks nothing; one gone from the file with its row still held
    /// keeps the mark it already had.
    pub(crate) fn derived_active(
        &self,
        i: usize,
        counts: &Counts,
    ) -> Vec<Term> {
        let Some(kind) = self.panels.get(i).and_then(|p| p.kind) else {
            return Vec::new();
        };
        let was_active = &self.panels[i].active;
        connective::written(self.effective_filter().terms(), kind)
            .into_iter()
            .map(|(_, term)| term)
            .filter(|term| {
                counts.contains_key(&term.name)
                    || was_active.iter().any(|t| t.name == term.name)
            })
            .collect()
    }

    /// The name of the Filters entry the filter text holds now, when one
    /// is.
    pub(crate) fn derived_filter_entry(&self) -> Option<&[u8]> {
        active_entry(self.effective_filter(), &self.catalog)
            .map(|e| e.name.as_bytes())
    }
}

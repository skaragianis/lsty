//! The one filter text: the catalog of named filters the Filters panel
//! lists, and what a panel pick writes into the text.

use std::time::Duration;

use lsty_core::{
    config::{Config, Warning},
    errs::quote,
    keys::Action,
    query::{DOING_FILTER, Query, write_name},
    todotxt::Kind,
};

use crate::{
    connective::{self, Term},
    filter::Filter,
    focus::Focus,
    messages,
    model::Model,
    msg::{Cmd, Msg},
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
/// takes its place. A filter that does not parse is left out, with a
/// warning. The narrowing filters are text this program writes, parsed
/// on the same path; their own tests parse each one.
pub(crate) fn catalog(config: &Config) -> (Vec<Entry>, Vec<Warning>) {
    let builtins = Query::builtins(config.upcoming_days);
    let builtins = builtins.iter().map(|(n, t)| (*n, t.as_str()));
    let saved = config.filters.iter();
    let saved = saved.map(|f| (f.name.as_str(), f.query.as_str()));
    let mut entries: Vec<Entry> = Vec::new();
    let mut warnings = Vec::new();
    for (name, text) in builtins.chain(saved) {
        let filter = match Filter::parse(text) {
            Ok(filter) => filter,
            Err(e) => {
                let why = messages::hinted(&e);
                let why = format!("filters: {}: {why}", quote(name));
                warnings.push(Warning::config(why));
                continue;
            }
        };
        let entry = Entry {
            name: name.to_owned(),
            filter,
        };
        match entries.iter_mut().find(|e| e.name == name) {
            Some(own) => *own = entry,
            None => entries.push(entry),
        }
    }
    (entries, warnings)
}

/// `filter` with what it holds of `kind` rewritten, as `change` leaves
/// it after acting on the terms it holds now.
fn edit_in_text(
    filter: &Filter,
    kind: Kind,
    change: impl FnOnce(&mut Vec<Term>),
) -> Filter {
    let (positions, mut active) = connective::written(filter.terms(), kind);
    change(&mut active);
    filter.splice(&positions, connective::terms(kind, &active))
}

/// `filter` without the names `stale` of `kind`, each taken out of the
/// term that holds it, in place: a term left with no name goes, and
/// every other term stays where it was typed.
pub(crate) fn drop_in_place(
    mut filter: Filter,
    kind: Kind,
    stale: &[Vec<u8>],
) -> Filter {
    for i in (0..filter.terms().len()).rev() {
        let (_, mut names) = connective::written(&filter.terms()[i..=i], kind);
        let held = names.len();
        for name in stale {
            connective::drop_name(&mut names, name);
        }
        if names.len() < held {
            filter = filter.splice(&[i], connective::terms(kind, &names));
        }
    }
    filter
}

/// Where `entry`'s own terms stand in `filter`, each matched once, in
/// the order `entry` writes them, when every one of them does: compared
/// as parsed terms, never as written text, so a phrase or a tab in a
/// saved filter still matches, and `is:open` never matches `due:<=+7d`.
/// `None` when one does not stand, or `entry` has no terms.
fn standing_terms(filter: &Filter, entry: &Entry) -> Option<Vec<usize>> {
    let terms = filter.terms();
    let mut used = vec![false; terms.len()];
    let at: Vec<usize> = entry
        .filter
        .terms()
        .iter()
        .map(|(_, term)| {
            let at =
                (0..terms.len()).find(|&i| !used[i] && terms[i].1 == *term)?;
            used[at] = true;
            Some(at)
        })
        .collect::<Option<_>>()?;
    (!at.is_empty()).then_some(at)
}

/// The catalog entry every one of whose terms stands in `filter`,
/// wherever they are and in any order, with where they stand; of
/// several, the one with the most terms, a tie to the earliest in
/// `catalog`. `is:open` alone never marks Upcoming (`due:>=today
/// due:<=+7d is:open`).
fn active_entry<'a>(
    filter: &Filter,
    catalog: &'a [Entry],
) -> Option<(&'a Entry, Vec<usize>)> {
    catalog
        .iter()
        .rev()
        .filter_map(|e| Some((e, standing_terms(filter, e)?)))
        .max_by_key(|(_, at)| at.len())
}

/// `filter` with the terms the active catalog entry has standing
/// replaced by `with`'s, or taken out when `with` is `None`; `with`'s
/// go at the end when no catalog entry is active.
fn replace_entry(
    filter: &Filter,
    catalog: &[Entry],
    with: Option<&Entry>,
) -> Filter {
    let at = active_entry(filter, catalog).map_or_default(|(_, at)| at);
    filter.splice(&at, with.map_or_default(|e| e.filter.terms().to_vec()))
}

/// What picking `entry` makes of `filter`: its terms in place of those
/// the active catalog entry has standing, or at the end when none is
/// active; when `entry` is itself the active one, its terms taken out.
fn pick_in_text(filter: &Filter, catalog: &[Entry], entry: &Entry) -> Filter {
    let again = active_entry(filter, catalog)
        .is_some_and(|(e, _)| e.name == entry.name);
    replace_entry(filter, catalog, (!again).then_some(entry))
}

impl Model {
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
        let with = name.and_then(|n| named(&self.catalog, n.as_bytes()));
        let filter = replace_entry(&self.search, &self.catalog, with);
        self.set_filter(filter);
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
                let filter = pick_in_text(&self.search, &self.catalog, picked);
                self.set_filter(filter);
            }
        } else if let Some(kind) = panel.kind {
            let name = entry.name();
            let filter = edit_in_text(&self.search, kind, |active| {
                connective::step(active, name);
            });
            self.set_filter(filter);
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

    /// What `*` would set the filter text to: the cursor task's projects
    /// and contexts, each written once, in the order first seen in the
    /// task, as a typed filter or a panel pick would write them. `None`
    /// when the cursor task has neither, or there is no cursor task.
    pub(crate) fn like_cursor(&self) -> Option<Filter> {
        let task = self.cursor_task()?;
        let mut names: Vec<(Kind, &[u8])> = Vec::new();
        for t in self.snap.line(task).tokens() {
            let name = (t.kind, t.value);
            if matches!(t.kind, Kind::Project | Kind::Context)
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        if names.is_empty() {
            return None;
        }
        let text: Vec<String> =
            names.into_iter().map(|(k, v)| write_name(k, v)).collect();
        Filter::parse(&text.join(" ")).ok()
    }

    /// `*`: sets the filter text to [`like_cursor`](Self::like_cursor),
    /// in place of whatever filter text there was; the switches stay.
    /// The cursor stays on the task: the new text always matches it.
    pub(crate) fn filter_like_cursor(&mut self) {
        if self.refused(Action::FilterLikeCursor, 1) {
            return;
        }
        if let Some(filter) = self.like_cursor() {
            self.set_filter(filter);
            self.refresh();
        }
    }

    /// Lists the rows again for the panel steps that wait for it. Only
    /// what is under way keeps its row: it started from what was drawn.
    /// A selection keeps the tasks it held: rows the filter shows between
    /// its ends are not in it.
    pub(crate) fn flush_refilter(&mut self) {
        if self.refilter.owed {
            let keep = self.under_way();
            let place = if keep.contains(&self.cursor_place()) {
                self.cursor_place()
            } else {
                self.drawn_cursor()
            };
            self.sticky.age();
            let snap = &self.snap;
            self.sticky
                .drop_aged(&keep, |at| crate::sticky::is_done(snap, at));
            keep.into_iter()
                .flatten()
                .for_each(|at| self.sticky.hold(at));
            let view = self.view_offset();
            // A selection holds its own tasks; the keys typed are told.
            let typed = self.typed_lines().filter(|_| self.visual.is_none());
            self.keeping_selection(|m| {
                m.rebuild_rows();
                m.follow(place, view);
            });
            self.check_typed(typed, Some);
            self.unseen = true;
        }
    }

    /// `select_and_jump`: the focus goes to the list; nothing changes.
    pub(crate) fn select_and_jump(&mut self) {
        self.set_focus(Focus::List);
    }

    /// A click on `▶ N doing`: the built-in doing filter becomes the
    /// whole filter text, whatever a saved filter named `Doing` says.
    pub(crate) fn show_doing(&mut self) {
        if let Ok(filter) = Filter::parse(DOING_FILTER) {
            self.set_filter(filter);
            self.refresh();
        }
    }

    /// The projects or contexts of `kind` that the filter text holds
    /// now.
    pub(crate) fn derived_active(&self, kind: Kind) -> Vec<Term> {
        connective::written(self.effective_filter().terms(), kind).1
    }

    /// The name of the Filters entry the filter text holds now, when one
    /// is.
    pub(crate) fn derived_filter_entry(&self) -> Option<&[u8]> {
        active_entry(self.effective_filter(), &self.catalog)
            .map(|(e, _)| e.name.as_bytes())
    }
}

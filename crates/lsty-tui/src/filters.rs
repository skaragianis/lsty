//! The filters that the Filters panel lists.

use std::time::Duration;

use lsty_core::{
    config::{Config, Warning},
    errs::quote,
    keys::Action,
    query::Query,
};

use crate::{
    connective::{self, Term},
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

/// One filter of the Filters panel and the query that it stands for.
pub(crate) struct Entry {
    /// What the panel lists.
    pub(crate) name: String,
    /// The query, parsed once.
    pub(crate) query: Query,
}

/// The narrowing filters, then the saved ones that parse, in the order
/// of the config. A saved filter that has the name of a narrowing filter
/// takes its place. A saved filter that does not parse is left out, with
/// a warning.
pub(crate) fn catalog(config: &Config) -> (Vec<Entry>, Vec<Warning>) {
    let mut saved: Vec<(&str, Query)> = Vec::new();
    let mut warnings = Vec::new();
    for filter in &config.filters {
        match Query::parse(&filter.query) {
            Ok(query) => saved.push((filter.name.as_str(), query)),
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
        .map(|(name, query)| {
            let own = saved.iter().rev().find(|(n, _)| n == name);
            Entry {
                name: (*name).to_owned(),
                query: own.map_or(query, |(_, own)| own).clone(),
            }
        })
        .collect();
    let kept = saved
        .into_iter()
        .filter(|(n, _)| !builtins.iter().any(|(b, _)| b == n));
    entries.extend(kept.map(|(name, query)| Entry {
        name: name.to_owned(),
        query,
    }));
    (entries, warnings)
}

impl Model {
    /// Makes the filter that `start_filter` names the active one.
    /// A name that no filter has is a warning.
    pub(crate) fn start_filter(&mut self) -> Option<Warning> {
        let name = self.deps.config.start_filter.clone()?;
        if let Some(why) = self.filter_missing(&name) {
            return Some(Warning::config(why));
        }
        self.panels[FILTERS].active = vec![Term::and(name)];
        None
    }

    /// Why no filter is called `name`, when none is.
    pub(crate) fn filter_missing(&self, name: &str) -> Option<String> {
        let missing = !self.catalog.iter().any(|e| e.name == name);
        missing.then(|| format!("start_filter: no filter {}", quote(name)))
    }

    /// `:set start_filter`: the filter it names is the active one at once,
    /// or none when it is unset.
    pub(crate) fn show_start_filter(&mut self) {
        let name = self.deps.config.start_filter.clone();
        self.panels[FILTERS].active =
            name.into_iter().map(Term::and).collect();
        self.refresh();
    }

    /// Acts on the entry under the cursor of the focused panel: a
    /// switch changes, a project or context becomes active or stops being
    /// it (a filter replaces the active one).
    pub(crate) fn act_on_entry(&mut self) {
        if let Some(i) = self.focus.panel() {
            self.act_on_panel(i);
        }
    }

    /// Acts on the entry under the cursor of panel `i`, as
    /// `act_on_entry` does.
    pub(crate) fn act_on_panel(&mut self, i: usize) {
        let Some(panel) = self.panels.get_mut(i) else {
            return;
        };
        let Some(entry) = panel.entries.get(panel.cursor) else {
            return;
        };
        if let Some(what) = entry.toggles() {
            self.shows.flip(what);
        } else {
            let pick = if i == FILTERS {
                connective::pick
            } else {
                connective::step
            };
            pick(&mut panel.active, entry.name());
            // what the last search moved is no longer to be taken back
            self.taken.get_mut(i).map(Option::take);
        }
        self.rebuild_panels();
        self.scroll_panels();
        self.refilter.owed = true;
        self.refilter.serial += 1;
    }

    /// `clear_filters`: deselects every selected project and context and
    /// the selected filter and drops the kept search; the switches stay.
    pub(crate) fn clear_filters(&mut self) {
        if self.refused(Action::ClearFilters, 1) {
            return;
        }
        self.taken = Default::default();
        self.search.clear();
        for panel in &mut self.panels {
            panel.active.clear();
        }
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
}

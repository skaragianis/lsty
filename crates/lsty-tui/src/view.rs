//! What the list shows: the show switches and the one filter text, all
//! at once.

use lsty_core::{
    config::Hidden,
    list::{Snapshot, Task},
    query::{self, Category, Query},
};

use crate::{model::Model, rows::Shows};

/// Decides which tasks the list shows. Built once for a change of the
/// view, then asked about each task.
pub(crate) struct Scope<'a> {
    query: Query,
    ctx: query::Context<'a>,
    /// The categories the filter asks for.
    pub(crate) asked: Vec<Category>,
    shows: Shows,
}

impl Scope<'_> {
    /// Whether the list shows `task` of `snap`.
    pub(crate) fn holds(&self, snap: &Snapshot, task: &Task) -> bool {
        self.shows.holds(task, &self.asked)
            && self.query.matches(snap, task, &self.ctx)
    }

    /// Whether the list can show tasks of the done file.
    pub(crate) fn lists_archived(&self) -> bool {
        self.shows.on(Hidden::Archive)
            || self.asked.contains(&Category::Archived)
    }

    /// The switch that keeps `task` out of the list, if one does.
    pub(crate) fn hiding(&self, task: &Task) -> Option<Hidden> {
        self.shows.hiding(task, &self.asked)
    }
}

impl Model {
    /// The scope of the view as it is now: the one filter text, parsed
    /// once when it was set.
    pub(crate) fn scope(&self) -> Scope<'_> {
        let query = self.effective_filter().query().clone();
        Scope {
            asked: query.overrides(),
            query,
            ctx: query::Context::from_clock(&self.clock),
            shows: self.shows,
        }
    }
}

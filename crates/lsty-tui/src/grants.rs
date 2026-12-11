//! The ids that a draft means to give to the tasks it waits for: made
//! when a candidate of `dep:` is accepted, written on commit.

use lsty_core::{
    errs::{self, Code, Notice},
    list::TaskId,
    ops::{self, Grant},
    todotxt::{Id, Line},
};

use crate::{insert::Draft, messages, model::Model};

/// The key whose value names a task the text waits for.
pub(crate) const DEP: &str = "dep:";

impl Draft {
    /// The ids the draft means to give.
    fn held(&self) -> Vec<Id> {
        self.comp.grants.iter().map(|g| g.id().clone()).collect()
    }

    /// The grants whose id the text still waits for.
    pub(crate) fn live_grants(&self, text: &str) -> Vec<Grant> {
        let line = Line::parse(text);
        let tags = line.tags();
        self.comp
            .grants
            .iter()
            .filter(|g| tags.deps.contains(&g.id().as_str().as_bytes()))
            .cloned()
            .collect()
    }
}

impl Model {
    /// Answers a refusal that names an id another writer took from a
    /// grant of the draft: the grant gets a fresh id, in the draft and
    /// in the grant. Whether it did.
    pub(crate) fn regrant(&mut self, e: &errs::Error) -> errs::Result<bool> {
        let Some(taken) =
            e.text("taken").filter(|_| e.code() == Code::IdTaken)
        else {
            return Ok(false);
        };
        let Some(draft) = &mut self.edit else {
            return Ok(false);
        };
        let held = draft.held();
        let Some(grant) = draft
            .comp
            .grants
            .iter_mut()
            .find(|g| g.id().as_str() == taken)
        else {
            return Ok(false);
        };
        let id = ops::fresh_id(&self.snap, &held, self.deps.ids.as_ref())?;
        draft
            .field
            .swap_token(&format!("{DEP}{taken}"), &format!("{DEP}{id}"));
        grant.set_id(id);
        Ok(true)
    }

    /// Makes the draft refuse once `task`, which has `id`, is not the line it
    /// waits for. An archived task is not written on: it holds the id or not.
    pub(crate) fn link_id(&mut self, task: TaskId, id: &str) {
        let Some(id) = Id::new(id) else { return };
        let grant = Grant::new(&self.snap, task, id.clone())
            .unwrap_or_else(|| Grant::held(id));
        if let Some(draft) = &mut self.edit {
            draft.comp.grants.push(grant);
        }
    }

    /// Makes the draft refuse once no line holds `id`, picked from the popup.
    pub(crate) fn hold_id(&mut self, id: &str) {
        let Some(draft) = &mut self.edit else { return };
        draft
            .comp
            .grants
            .retain(|g| g.has_line() || g.id().as_str() != id);
        if let Some(id) = Id::new(id).filter(|i| !draft.held().contains(i)) {
            draft.comp.grants.push(Grant::held(id));
        }
    }

    /// Makes the id that `task` gets when the draft is written, and
    /// returns the word that waits for it.
    pub(crate) fn give_id(&mut self, task: TaskId) -> errs::Result<String> {
        let Some(draft) = &mut self.edit else {
            return Ok(String::new());
        };
        let id =
            ops::fresh_id(&self.snap, &draft.held(), self.deps.ids.as_ref())?;
        let word = format!("{DEP}{id}");
        let grant = Grant::new(&self.snap, task, id).ok_or_else(|| {
            let gone = messages::notice(Notice::Gone);
            errs::Error::new(Code::NoTask, gone)
        })?;
        draft.comp.grants.push(grant);
        Ok(word)
    }
}

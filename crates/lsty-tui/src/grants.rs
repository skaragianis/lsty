//! The ids that a draft means to give to the tasks it waits for: made
//! when a candidate of `dep:` is accepted, written on commit.

use lsty_core::{
    errs::{self, Code, Notice},
    list::{FoundId, TaskId},
    ops::{self, Grant},
    todotxt::Line,
};

use crate::{insert::Draft, messages, model::Model};

impl Draft {
    /// The ids the draft means to give.
    fn held(&self) -> Vec<FoundId> {
        self.comp.grants.iter().map(|g| g.id().clone()).collect()
    }

    /// The grants whose id the text still waits for.
    pub(crate) fn live_grants(&self, text: &str) -> Vec<Grant> {
        let line = Line::parse(text);
        let tags = line.tags();
        self.comp
            .grants
            .iter()
            .filter(|g| tags.deps.contains(&g.id().bytes()))
            .cloned()
            .collect()
    }
}

impl Model {
    /// Answers a refusal that names an id another writer took from a
    /// grant of the draft: the grant gets a fresh id, in the draft and
    /// in the grant, and the retry says first what the refused write
    /// did before it. Whether it did.
    pub(crate) fn regrant(
        &mut self,
        e: &mut errs::Error,
    ) -> errs::Result<bool> {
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
        // Before the id, which can fail: that failure says the note too.
        if let Some(note) = e.take_note() {
            self.live.lead.set(Some(note));
        }
        let id = ops::fresh_id(&self.snap, &held, self.deps.ids.as_ref())?;
        let taken = grant.id().dep_word();
        grant.set_id(id);
        draft.field.swap_token(&taken, &grant.id().dep_word());
        Ok(true)
    }

    /// Makes the draft refuse once `task`, which has `id`, is not the line it
    /// waits for. An archived task is not written on: it holds the id or not.
    pub(crate) fn link_id(&mut self, task: TaskId, id: &FoundId) {
        let grant = Grant::new(&self.snap, task, id.clone())
            .unwrap_or_else(|| Grant::held(id.clone()));
        if let Some(draft) = &mut self.edit {
            draft.comp.grants.push(grant);
        }
    }

    /// Makes the draft refuse once no line holds `id`, picked from the popup.
    pub(crate) fn hold_id(&mut self, id: &FoundId) {
        let Some(draft) = &mut self.edit else { return };
        let grants = &mut draft.comp.grants;
        grants.retain(|g| g.has_line() || g.id() != id);
        if !grants.iter().any(|g| g.id() == id) {
            grants.push(Grant::held(id.clone()));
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
        let grant = Grant::new(&self.snap, task, id).ok_or_else(|| {
            let gone = messages::notice(Notice::Gone);
            errs::Error::new(Code::NoTask, gone)
        })?;
        let word = grant.id().dep_word();
        draft.comp.grants.push(grant);
        Ok(word)
    }
}

//! What a write command hands to the operations and prints after them.

use std::cell::LazyCell;

use lsty_core::{
    errs::{Msg, Name, Result},
    list::{Snapshot, Task, TaskId},
    ops::{self, Outcome},
    visible::visible_bytes,
};

use crate::{
    commands::{Call, Written},
    output::{Field, Json, Output},
    parse::Opt,
};

impl Call<'_> {
    /// Runs an operation and renders what it did.
    ///
    /// # Errors
    ///
    /// Whatever the operation refuses with; for an agent's number, that
    /// or else the refusal of the number, with nothing written.
    pub(crate) fn mutate(
        &self,
        run: impl FnOnce(&ops::Env<'_>) -> Result<Outcome>,
    ) -> Result<Written> {
        if let Some((snap, refusal)) = self.by_number.take() {
            let dry = ops::Env {
                dry: true,
                aim: Some(&snap),
                ..self.ops.clone()
            };
            return run(&dry).and(Err(refusal));
        }
        let outcome = run(&self.ops)?;
        let output = Output::either(
            self.json(),
            || self.mutation_fields(&outcome, &[], &[]),
            || self.told(&outcome),
        );
        Ok(Written { output, outcome })
    }

    /// What `said` tells the caller, as the command line prints it: each
    /// command it gives starts as the call's did. Most say none, so the
    /// start is spelled for the first that does.
    pub(crate) fn spoken(&self, said: &[Msg]) -> Vec<Vec<u8>> {
        let lsty = LazyCell::new(|| self.parsed.lsty());
        said.iter()
            .map(|m| m.render(Name::cli, LazyCell::new(|| &*lsty), false))
            .collect()
    }

    /// The lines of what `outcome` says: its note, then what it said.
    /// With `TODOTXT_VERBOSE` not above 0 the lines that report a change
    /// are left out.
    pub(crate) fn told(&self, outcome: &Outcome) -> Vec<Vec<u8>> {
        let said = self.spoken(outcome.said()).into_iter().enumerate();
        let said = said.filter(|(at, _)| {
            !(self.quiet && outcome.reports().binary_search(at).is_ok())
        });
        let said = said.map(|(_, m)| m).collect();
        noted(outcome, said)
            .into_iter()
            .map(|m| visible_bytes(&m).into_owned())
            .collect()
    }

    /// The JSON fields of a finished operation, with extra fields after
    /// `tasks` and before `messages`.
    pub(crate) fn mutation_fields(
        &self,
        outcome: &Outcome,
        after_tasks: &[Field],
        before_messages: &[Field],
    ) -> Vec<Field> {
        let after = outcome.after();
        let mut fields = vec![
            Field::string("action", self.command.name),
            Field::new("tasks", self.objects(after, outcome.tasks())),
        ];
        fields.extend_from_slice(after_tasks);
        fields.extend([
            Field::new(
                "before",
                self.objects(outcome.read(), outcome.before()),
            ),
            Field::new("spawned", self.objects(after, outcome.spawned())),
            Field::new("changed", self.objects(after, outcome.changed())),
            Field::bool("renumbered", outcome.renumbered()),
        ]);
        fields.extend_from_slice(before_messages);
        fields.push(Field::array(
            "messages",
            noted(outcome, self.spoken(outcome.said()))
                .iter()
                .map(|m| Json::bytes(m)),
        ));
        fields
    }

    /// With `--print-id`, the output is the ids of `tasks`, one per line,
    /// and what it said goes to standard error. Every task passed has an
    /// id (the callers make sure); one that does not find its task (an id
    /// lsty may not write) is left out.
    pub(crate) fn print_ids<'a>(
        &self,
        mut output: Output,
        snap: &Snapshot,
        tasks: impl Iterator<Item = &'a Task>,
    ) -> Output {
        if self.has(Opt::PrintId) {
            output.notes = std::mem::take(&mut output.lines);
            output.lines = tasks
                .filter_map(|i| snap.found_id(i))
                .map(|id| visible_bytes(id.bytes()).into_owned())
                .collect();
        }
        output
    }

    fn objects(&self, snap: &Snapshot, ids: &[TaskId]) -> Json {
        let tasks: Vec<_> =
            ids.iter().filter_map(|id| snap.task(*id)).collect();
        self.task_json(snap).objects(&tasks)
    }
}

/// The lines `said` of `outcome`, after its note, which gives no command.
fn noted(outcome: &Outcome, mut said: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    said.splice(0..0, outcome.note().map(Msg::cli));
    said
}

//! The rules for naming tasks: agents use ids, and `--expect` guards
//! each number.

use lsty_core::{
    errs::{After, At, Code, Error, Result, Source, Usage, Verb, Words},
    list::Task,
    ops::{Target, id_hint, parse_some, passing},
};

use crate::{
    commands::Call,
    parse::{Opt, Scope, needs, usage},
};

/// The commands an agent may give a number to, when each number has an
/// `--expect`: `id` any line, the others a line of the done file only.
const BY_NR_WITH_EXPECT: [&str; 4] = ["id", "reopen", "restore", "del"];

/// The references of a command, bound, and the arguments after them.
pub(crate) struct Bound<'a> {
    /// The references of the first argument, with their guards.
    pub targets: Vec<Target>,
    /// The arguments after the references.
    pub rest: &'a [String],
}

impl Call<'_> {
    /// Applies the identity rules and `--expect` to the references of a
    /// command, given in command-line order: the targets first, then the
    /// anchor of `--after` or `--before`. An `id:` reference is not
    /// counted and takes no guard.
    ///
    /// # Errors
    ///
    /// A usage error for an empty guard text, a count of guards that is
    /// not zero or one per number, or an agent's number; `expect_mismatch`
    /// for the first of an agent's numbers whose guard does not hold.
    pub(crate) fn bind<'t>(
        &self,
        refs: impl IntoIterator<Item = &'t mut Target>,
    ) -> Result<()> {
        let expects = self.parsed.opts.all(Opt::Expect);
        let mut nrs: Vec<&mut Target> =
            refs.into_iter().filter(|t| t.id().is_none()).collect();
        for target in nrs.iter_mut().filter(|_| self.places.is_some()) {
            **target = target.clone().placed(|n| self.line_at(n, None))?;
        }
        let exact = !self.ops.actor.is_human();
        check_expects(expects, nrs.len(), exact)?;
        for (target, text) in nrs.iter_mut().zip(expects) {
            target.set_expect(text.as_str(), exact);
        }
        self.check_by_id(&nrs, expects.len())
    }

    /// The tasks of a command: the ones a caller selected, else the typed
    /// `typed`, bound together with `with`, the other references of the
    /// command. Never both.
    ///
    /// # Errors
    ///
    /// A usage error for typed tasks beside a selection, and whatever
    /// [`bind`](Self::bind) refuses.
    pub(crate) fn only<'t>(
        &self,
        mut typed: Vec<Target>,
        with: impl IntoIterator<Item = &'t mut Target>,
    ) -> Result<Vec<Target>> {
        if self.tasks.is_some() && !typed.is_empty() {
            return Err(selected_only());
        }
        let with = with.into_iter().map(|t| &mut *t);
        self.bind(typed.iter_mut().chain(with))?;
        Ok(self.tasks.map_or(typed, <[Target]>::to_vec))
    }

    /// The task at place `n` of the list a caller shows, as a line, of the
    /// `only` file when given.
    fn line_at(&self, n: u32, only: Option<Source>) -> Option<At> {
        let n = usize::try_from(n).ok()?;
        let found = self.places?.iter().find(|(_, place)| **place == n)?;
        Some(*found.0).filter(|at| only.is_none_or(|s| s == at.source))
    }

    /// The position of `reorder`: a line of the todo file, or the place of
    /// a task of the list a caller shows, which is the line that task has;
    /// a place past the last task is past the end, as a line is.
    pub(crate) fn position(&self, n: i64) -> i64 {
        let at = u32::try_from(n)
            .ok()
            .and_then(|n| self.line_at(n, Some(Source::Todo)));
        match (self.places, at) {
            (Some(_), Some(at)) => i64::from(at.nr.get()),
            (Some(_), None) if n >= 1 => i64::MAX,
            _ => n,
        }
    }

    /// Reads the references of the first argument and binds them: the
    /// shape of `due REFS DATE`, `tag REFS TAG…` and the like. Returns
    /// the targets and the arguments after the references.
    ///
    /// # Errors
    ///
    /// A usage error for fewer than `1 + min_rest` arguments (with the
    /// synopsis added as hint), a bad reference, or whatever
    /// [`bind`](Self::bind) refuses.
    pub(crate) fn refs_and_rest(&self, min_rest: usize) -> Result<Bound<'_>> {
        let args = self.parsed.args.as_slice();
        if let Some(tasks) = self.tasks {
            self.bind([])?;
            let targets = tasks.to_vec();
            let rest = Some(args).filter(|a| a.len() >= min_rest);
            return rest.map(|rest| Bound { targets, rest }).ok_or_else(needs);
        }
        let Some((refs, rest)) = args
            .split_first()
            .filter(|(_, rest)| rest.len() >= min_rest)
        else {
            return Err(needs());
        };
        let mut targets = parse_some(refs)?;
        self.bind(&mut targets)?;
        Ok(Bound { targets, rest })
    }

    fn check_by_id(&self, nrs: &[&mut Target], expects: usize) -> Result<()> {
        let name = self.command.name;
        if self.ops.actor.is_human() || !self.command.writes {
            return Ok(());
        }
        if nrs.is_empty() {
            return Ok(());
        }
        if expects == nrs.len() && by_number(name, nrs) {
            return Ok(());
        }
        let targets: Vec<&Target> = nrs.iter().map(|t| &**t).collect();
        let hint = self.ops.load().and_then(|snap| {
            // A line of the todo file takes an id; one of the done file the
            // call that passes for the command, which is the reopening's
            // but for a restore and an id.
            let verb = |t: &Target, task: &Task| {
                let want = match (on_done(t), name) {
                    (false, _) | (true, "id") => Verb::Id,
                    (true, "restore") => Verb::Restore,
                    (true, _) => Verb::Reopen,
                };
                let actor = &self.ops.actor;
                passing(&snap, task, (want, After::None), actor)
                    .unwrap_or(want)
            };
            let call = (name, self.plain_call(&targets));
            id_hint(&snap, &targets, call, verb)
        });
        match hint {
            Err(e) if e.code() == Code::ExpectMismatch => Err(e),
            hint => {
                Err(usage(Usage::AgentsById)
                    .with_hint(hint.unwrap_or_default()))
            }
        }
    }

    /// The arguments after its number, when the call names one task by a
    /// plain line number as its first argument and gives the command no
    /// option but `--expect`: the call a hint can give again with an id in
    /// the number's place.
    fn plain_call(&self, targets: &[&Target]) -> Option<&[String]> {
        let [target] = targets else { return None };
        let (first, rest) = self.parsed.args.split_first()?;
        let own = |o: Opt| matches!(o.scope(), Scope::Own) && o != Opt::Expect;
        let plain = *first == target.handle()
            && self.tasks.is_none()
            && !self.parsed.opts.given().any(own)
            && !rest.iter().any(|w| w.starts_with('-'));
        plain.then_some(rest)
    }
}

fn on_done(target: &Target) -> bool {
    matches!(target.line(), Some((Source::Done, _)))
}

/// Whether an agent may give `command` the numbers `nrs`, each guarded.
fn by_number(command: &str, nrs: &[&mut Target]) -> bool {
    BY_NR_WITH_EXPECT.contains(&command)
        && (command == "id" || nrs.iter().all(|t| on_done(t)))
}

/// The refusal of tasks typed beside a selection.
pub(crate) fn selected_only() -> Error {
    usage(Usage::OnlySelected).with_hint(Words::NoRefs)
}

/// An agent's text is exact, and empty only for a line with no text; a
/// human's matches a part of the line, which nothing empty narrows.
fn check_expects(expects: &[String], nrs: usize, exact: bool) -> Result<()> {
    if !exact && expects.iter().any(|e| e.trim().is_empty()) {
        return Err(usage(Usage::ExpectNeedsText));
    }
    if expects.is_empty() || expects.len() == nrs {
        return Ok(());
    }
    Err(usage(Usage::ExpectCount(expects.len(), nrs)))
}

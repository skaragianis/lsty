//! The hint a message says after a clause, read against the rule of the
//! clause's kind.

use lsty_core::{
    errs::{After, Before, Verb, Words},
    ops::Pass,
};

use super::{
    At, Focus, Keys, Press, Rows, Side, Spot,
    archived::{REOPEN, step_back},
    said::{Clause, Echo, Hinted, Kind, Name, Tagged, Unwritten},
    waits::{cut_held, reopened},
};

impl Side {
    /// How many `<Esc>` lead back to the list in NORMAL: one for the line
    /// that has the keys and one for VISUAL while the list has the focus,
    /// which the `:` line ends with it.
    pub(super) fn escapes(&self) -> usize {
        let line = matches!(self.model.keys_to(), Keys::Line);
        let listed = self.model.focus == Focus::List;
        let visual = self.model.visual.is_some() && listed && !self.on_colon();
        usize::from(line) + usize::from(visual)
    }

    /// The keys a command comes after, `aimed` at the tasks selected or
    /// not. A line and a field take what is typed, so they end first: the
    /// `:` line takes the selection with it, which `gv` gives back to an
    /// aimed command. One that names its tasks would be of the selection:
    /// that ends too, after the panel that has the focus.
    pub(super) fn ends(&self, aimed: bool) -> Before {
        let ends = if aimed { 0 } else { self.selection_ends() };
        match self.model.keys_to() {
            Keys::Line if self.on_colon() => {
                [Before::Esc(1), Before::EscGv][usize::from(aimed)]
            }
            Keys::Line => Before::Esc(ends + 1),
            Keys::List => Before::Esc(ends),
            Keys::Field => Before::Discard,
            Keys::Picker | Keys::Theme | Keys::Output => {
                panic!("a hint under a popup or the output view")
            }
        }
    }

    /// How many `<Esc>` end the selection, when there is one: its own, and
    /// one for the panel that has the focus.
    fn selection_ends(&self) -> usize {
        let panel = usize::from(self.model.focus != Focus::List);
        self.model.visual.as_ref().map_or(0, |_| 1 + panel)
    }
}

/// Whether the hint after `c` is the one the rule of its kind gives, none
/// for a kind with no hint: of a task it would empty, `del` of it alone
/// (core `lifecycle.rs` `emptied`), the step that shows it when only its line
/// names it, none where the message is said over a selection; of a closed
/// one, and of a pass where [`reopens`], as [`reopen_held`] says; fixed
/// [`words`]. Words that claim nothing of the files (`Told`) are not held.
pub(super) fn hint_held(c: &Clause, press: &Press<'_>, now: &Rows) -> bool {
    let want = if let Kind::Is(_) = c.kind {
        return reopen_held(c, press, now, press.seen);
    } else if let Kind::Echo(Echo::Passed { why, .. }) = c.kind {
        if reopens(why) {
            return reopen_held(c, press, now, &[]);
        }
        None
    } else if c.kind == Kind::Emptied {
        // no command names a line of the todo file; a selection keeps the
        // step, which holds no name
        let names = || c.name.iter().cloned().collect();
        let alone = || Hinted::Run(Verb::Del, names(), After::None);
        matches!(c.name, Some(Name::Line(_)))
            .then_some(Hinted::Step(press.escapes))
            .or_else(|| (!press.said.selected).then(alone))
    } else if let Some(words) = words(&c.kind) {
        Some(Hinted::Words(words))
    } else {
        return c.kind == Kind::Told || c.hint.is_none();
    };
    c.hint == want
}

/// Whether the hint after a closed task is the [`step_back`] of it alone,
/// or `reopen` of each line of `call`, those the key acts on, when it is one
/// of them and each would reopen with the others (`Tx::call_step` of a
/// command that calls each; `:dep` calls none). Over a selection the hint
/// is of the call where it can be, and leaves out the tasks a `reopen`
/// names: one of the task alone is then not said at all. A task that would
/// be on a loop once open has a cut of it ([`cut_held`]), none where the todo
/// file holds no link to cut. Of a call that would close a loop, or that is
/// unsure ([`reopened`]), only the task is named. The product need not prove
/// a task passed over beside others on none, which then has no hint.
fn reopen_held(
    c: &Clause,
    press: &Press<'_>,
    now: &Rows,
    call: &[Spot],
) -> bool {
    let line = |n: &Name| press.spot(n, At::After, now).1;
    let Some(task) = c.name.as_ref().map(line) else {
        return false;
    };
    // read off the files the key left, which the person runs it on; a
    // refusal left them as they were
    let files = press.files[1];
    let alone = step_back(files, task, &[task]);
    let held = cut_held(c, press, now, task).filter(|_| alone == REOPEN);
    held.unwrap_or_else(|| {
        let selected = press.said.selected;
        // over a selection each task is left out that `reopen` alone names
        let (apart, names): (_, &[Spot]) = if selected {
            (Some(alone).filter(|&step| step != REOPEN), &[])
        } else {
            (Some(alone), call)
        };
        let apart = runs(c, apart, &[task], line);
        let whole = runs(c, Some(REOPEN), names, line);
        match reopened(files, task, call) {
            Some(true) if selected => whole,
            Some(_) => whole || apart,
            None => apart,
        }
    })
}

/// Whether the hint after `c` runs `step` on the lines `of`, `line` that of
/// a name; whether there is none for no step.
fn runs(
    c: &Clause,
    step: Option<(Verb, After)>,
    of: &[Spot],
    line: impl Fn(&Name) -> Spot,
) -> bool {
    let Some(Hinted::Run(verb, names, after)) = &c.hint else {
        return c.hint.is_none() && step.is_none();
    };
    let names = names.iter().map(line);
    step == Some((*verb, *after)) && names.eq(of.iter().copied())
}

/// The fixed words a refusal of `kind` hints with: on a stamp-like word of
/// a stamp a text edit would make (`Tx::stamp_word_refusal`: `Tx::life_hint`
/// says of a typed text only a done mark changed: the fuzz types none in
/// front of a text, and a done mark that is the task's own word is this one),
/// on one id of an id already had (`idrules.rs` `second_id`: `ops::id` and
/// `--if-absent`, which say the others, run on no key).
fn words(kind: &Kind) -> Option<Words> {
    if *kind == Kind::Unwritten(Unwritten::StampByText) {
        Some(Words::StampWord)
    } else if let Kind::Echo(Echo::Tag {
        tag: Tagged::Id(_, None),
        has: true,
        already: true,
    }) = kind
    {
        Some(Words::OneId)
    } else {
        None
    }
}

/// Whether a pass for `why` hints at reopening its task: an archived or a
/// won't-do one. The passes the keys make are said by `gd` and `:do`, both
/// with `wontdo` false (core `due.rs`, `finish.rs` `already_done`); a typed
/// `:wontdo`, which would repeat a won't-do state, is not typed here.
fn reopens(why: Pass) -> bool {
    [Pass::Archived, Pass::AlreadyWontdo].contains(&why)
}

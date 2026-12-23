//! The hint a message says after a clause, read against the rule of the
//! clause's kind.

use lsty_core::{
    errs::{After, Verb, Words},
    ops::Pass,
};

use super::{
    At, Focus, Keys, Press, Rows, Side,
    said::{Clause, Echo, Hinted, Kind, Name, Tagged, Unwritten},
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

    /// How many `<Esc>` end the selection, which a `:` line would be of: one
    /// for a prompt, one for a panel that has the focus, and its own, which
    /// is that of the `:` line too.
    pub(super) fn ends(&self) -> usize {
        let line = matches!(self.model.keys_to(), Keys::Line);
        let panel = self.model.focus != Focus::List;
        match (&self.model.visual, self.on_colon()) {
            (None, _) => 0,
            (_, true) => 1,
            _ => 1 + usize::from(line) + usize::from(panel),
        }
    }
}

/// Whether the hint after `c` is the one the rule of its kind gives, none
/// for a kind with no hint: of a task it would empty, `del` of it alone
/// (core `lifecycle.rs` `emptied`), the step that shows it when only its line
/// names it; of a closed one, as [`reopen_held`] says; of a pass,
/// `reopen … first` of its task alone where [`reopens`]; none of a task
/// alone where the message is said over a selection (the list leaves the
/// hint out); fixed [`words`]. Words that claim nothing of the files
/// (`Told`) are not held.
pub(super) fn hint_held(c: &Clause, press: &Press<'_>, now: &Rows) -> bool {
    let alone = |verb, after| {
        let names = c.name.iter().cloned().collect();
        (!press.said.selected).then_some(Hinted::Run(verb, names, after))
    };
    let want = if let Kind::Is(_) = c.kind {
        return reopen_held(c, press, now);
    } else if let Kind::Echo(Echo::Passed { why, .. }) = c.kind {
        reopens(why)
            .then(|| alone(Verb::Reopen, After::First))
            .flatten()
    } else if c.kind == Kind::Emptied {
        // no command names a line of the todo file; a selection keeps the
        // step, which holds no name
        matches!(c.name, Some(Name::Line(_)))
            .then_some(Hinted::Step(press.escapes))
            .or_else(|| alone(Verb::Del, After::None))
    } else if let Some(words) = words(&c.kind) {
        Some(Hinted::Words(words))
    } else {
        return c.kind == Kind::Told || c.hint.is_none();
    };
    c.hint == want
}

/// Whether the hint after a closed task's refusal is `reopen … first` of
/// each line the key acts on when it is one of them (`Tx::call_step` of a
/// command that calls each), or of it alone (`:dep`, an edit), or of
/// none where the message is said over a selection (the list leaves its
/// names out).
fn reopen_held(c: &Clause, press: &Press<'_>, now: &Rows) -> bool {
    let line = |n| press.spot(n, At::After, now).1;
    let Some(Hinted::Run(Verb::Reopen, told, After::First)) = &c.hint else {
        return false;
    };
    let said: Vec<_> = told.iter().map(line).collect();
    let task: Vec<_> = c.name.iter().map(line).collect();
    let each = task.iter().all(|t| press.seen.contains(t));
    each && said == press.seen
        || said == task
        || press.said.selected && said.is_empty()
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

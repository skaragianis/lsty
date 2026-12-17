//! The hint a message says after a clause, read against the rule of the
//! clause's kind.

use lsty_core::{
    errs::{After, Verb, Words},
    ops::Pass,
};

use super::{
    Press, Rows, line_named,
    said::{Clause, Echo, Hinted, Kind, Tagged, Unwritten},
};
use crate::press::Command;

/// Whether the hint after `c` is the one the rule of its kind gives, none
/// for a kind with no hint: of a task it would empty, `del` of it alone
/// (core `lifecycle.rs` `emptied`); of a closed one, as [`reopen_held`]
/// says; of a pass, `reopen … first` of its task alone where [`reopens`];
/// none of a task alone where the message is said over a selection (the
/// list leaves the hint out);
/// fixed [`words`]. Words that claim nothing of the files (`Told`) are not
/// held.
pub(super) fn hint_held(c: &Clause, press: &Press<'_>, now: &Rows) -> bool {
    let alone = |verb, after| {
        let names = c.name.iter().cloned().collect();
        (!press.said.selected).then_some(Hinted::Run(verb, names, after))
    };
    let want = if let Kind::Is(_) = c.kind {
        return reopen_held(c, press, now);
    } else if let Kind::Echo(Echo::Passed { why, .. }) = c.kind {
        reopens(why, press)
            .then(|| alone(Verb::Reopen, After::First))
            .flatten()
    } else if c.kind == Kind::Emptied {
        alone(Verb::Del, After::None)
    } else if let Some(words) = words(&c.kind) {
        Some(Hinted::Words(words))
    } else {
        return c.kind == Kind::Told || c.hint.is_none();
    };
    c.hint == want
}

/// Whether the hint after a closed task's refusal is `reopen … first` of
/// each line the key acts on when it is one of them (`Tx::call_hint` of a
/// command that calls each), or of it alone (`:dep`, an edit), or of
/// none where the message is said over a selection (the list leaves its
/// names out).
fn reopen_held(c: &Clause, press: &Press<'_>, now: &Rows) -> bool {
    let line = |n| line_named(n, now, press.files[1], press.name);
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
/// says of a typed text only a done mark changed, which a field keeps out),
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

/// Whether a pass for `why` hints at reopening its task: a done or archived
/// one, unless the key's command repeats its state (`finish.rs`
/// `already_done`).
fn reopens(why: Pass, press: &Press<'_>) -> bool {
    let repeats = if press.runs == Some(Command::Wontdo) {
        Pass::AlreadyWontdo
    } else {
        Pass::AlreadyDone
    };
    let closed = [Pass::Archived, Pass::AlreadyDone, Pass::AlreadyWontdo];
    closed.contains(&why) && why != repeats
}

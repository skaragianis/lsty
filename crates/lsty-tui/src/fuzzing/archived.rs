//! What a note says of a task archived: the done line it went to, which the
//! key wrote, the line of the todo file it left, and the step back from it.

use lsty_core::{
    errs::{After, Verb},
    ops::reopens_empty,
    todotxt::Line,
};

use super::{Files, Held, Press, Spot, has_id, id_at, line_at};

/// The step back a hint names for a closed line nothing stands in the way of.
pub(super) const REOPEN: (Verb, After) = (Verb::Reopen, After::First);

/// Whether a stop names the claim of `was`, the line it read: its first
/// owner, none for the person's own (core `other_holder`). Only a started
/// line is stopped, so its owner is always the one who held it.
pub(super) fn claimed_by(holder: Option<&str>, was: &[u8]) -> bool {
    Held::of(was).owner.as_deref() == holder
}

/// Whether the press sent the line `at` of the files `before` it to the
/// other file: its step paired the line's bytes with a line there. Its task
/// is then named by the line it went to, never by its row before (106).
pub(super) fn sent(press: &Press<'_>, before: &Files, at: Spot) -> bool {
    let line = line_at(before, at);
    line.is_some_and(|l| press.pairs.iter().any(|p| *p.todo == *l))
}

/// The claims of the lines of the other file the press's step paired with
/// the line `to` after it ([`Press::sent`]); none when `to` is no line the
/// press sent.
pub(super) fn sent_from(press: &Press<'_>, to: Spot) -> Option<Vec<Held>> {
    let from: Vec<Held> = press.sent(to).map(Held::of).collect();
    (!from.is_empty()).then_some(from)
}

/// The step that takes the closed line `at` of `files` back when the lines
/// `with` go with it: [`REOPEN`], but `del` where that would leave nothing
/// of the line, and a new `id` first where another line that stays in
/// done.txt has its id, as a `reopen` is then refused.
pub(super) fn step_back(
    files: &Files,
    at: Spot,
    with: &[Spot],
) -> (Verb, After) {
    let id = id_at(files, at).filter(|_| at.0 == 1);
    let mut done = files[1].split(|b| *b == b'\n').enumerate();
    let stays = |id: String| {
        done.any(|(l, line)| !with.contains(&(1, l)) && has_id(line, &id))
    };
    if reopens_empty(&Line::parse(line_at(files, at).unwrap_or_default())) {
        (Verb::Del, After::None)
    } else if id.is_some_and(stays) {
        (Verb::Id, After::First)
    } else {
        REOPEN
    }
}

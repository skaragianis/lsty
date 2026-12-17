//! What a note says of a task archived: the done line it went to, which the
//! key wrote, and the line of the todo file it left.

use super::{Echo, Files, Held, Kind, Press, Spot, line_at};

/// Whether a stop names the claim of `was`, the line it read: its first
/// owner, none for the person's own (core `other_holder`). Only a started
/// line is stopped, so its owner is always the one who held it.
pub(super) fn claimed_by(holder: Option<&str>, was: &[u8]) -> bool {
    Held::of(was).owner.as_deref() == holder
}

/// Whether `kind` echoes a line that archived its task: it says its claim
/// by the line it went to, which the clause that follows names.
pub(super) const fn archives(kind: &Kind) -> bool {
    matches!(kind, Kind::Echo(Echo::Done { archived: true, .. }))
}

/// Whether the press sent the line `at` of the files `before` it to the
/// other file: its step paired the line's bytes with a line there. Its task
/// is then named by the line it went to, never by its row before (106).
pub(super) fn sent(press: &Press<'_>, before: &Files, at: Spot) -> bool {
    let line = line_at(before, at);
    line.is_some_and(|l| press.pairs.iter().any(|p| p.todo == l))
}

/// The claims of the todo lines the press's step paired with the done line
/// `to` after it, read off the bytes the step kept; none when `to` is no
/// line the press sent. Two pairs give one done line's bytes only when
/// the done lines are the same bytes: no file tells them apart.
pub(super) fn sent_from(
    press: &Press<'_>,
    after: &Files,
    to: Spot,
) -> Option<Vec<Held>> {
    let (1, _) = to else { return None };
    let text = line_at(after, to)?;
    let from: Vec<Held> = (press.pairs.iter())
        .filter(|p| p.done == text)
        .map(|p| Held::of(&p.todo))
        .collect();
    (!from.is_empty()).then_some(from)
}

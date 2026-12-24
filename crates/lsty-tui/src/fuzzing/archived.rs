//! What a note says of a task archived: the done line it went to, which the
//! key wrote, the line of the todo file it left, and the step back from it.

use lsty_core::{
    errs::{After, Verb},
    ops::reopens_empty,
    todotxt::Line,
};

use super::{Files, Held, Press, Spot, id_at, line_at, waits::on_file};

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
/// of the line, and a new `id` first where a line that stays in done.txt
/// has its id and a `reopen` is then refused ([`kept_by_twin`]).
pub(super) fn step_back(
    files: &Files,
    at: Spot,
    with: &[Spot],
) -> (Verb, After) {
    let id = id_at(files, at).filter(|_| at.0 == 1);
    if reopens_empty(&Line::parse(line_at(files, at).unwrap_or_default())) {
        (Verb::Del, After::None)
    } else if id.is_some_and(|id| kept_by_twin(files, &id, with)) {
        (Verb::Id, After::First)
    } else {
        REOPEN
    }
}

/// Whether a line with the `id` that stays in done.txt refuses a `reopen` of
/// the lines `with`. None does where each line of done.txt that goes has its
/// very bytes in todo.txt and every other line of the id is a record of
/// another day than it; nor does the half of the one line of todo.txt that
/// goes. No line of done.txt is open here: nothing the fuzz does leaves one.
fn kept_by_twin(files: &Files, id: &str, with: &[Spot]) -> bool {
    let [todo, done] = [0, 1].map(|file| on_file(files, file, id.as_bytes()));
    let line = |at: Spot| Line::parse(line_at(files, at).unwrap_or_default());
    let same = |a: Spot, b: Spot| line_at(files, a) == line_at(files, b);
    let goes = |at: &&Spot| with.contains(at);
    // whether `at` is no record of another day than the line `of`
    let near = |at: Spot, of: Spot| {
        let (at, of) = (line(at), line(of));
        !(at.is_done() && of.is_done()) || at.completed() == of.completed()
    };
    let whole = |of: &Spot| {
        let all = todo.iter().chain(&done).copied();
        let left: Vec<Spot> = all.filter(|&at| near(at, *of)).collect();
        matches!(left[..], [a @ (0, _), b @ (1, _)] if same(a, b))
    };
    // the line of its bytes, else the only copy
    let half = |of: Spot| {
        let copy = |at: &&Spot| **at != of && line(**at).copy_of(&line(of));
        let bytes = done.iter().find(|&&at| same(at, of));
        bytes.copied().or_else(|| {
            let there = done.iter().filter(|&&at| near(at, of));
            let mut copies = todo.iter().chain(there).filter(copy);
            let only = copies.next().filter(|at| at.0 == 1);
            only.filter(|_| copies.next().is_none()).copied()
        })
    };
    let mut from_todo = todo.iter().filter(goes);
    let half = match (from_todo.next(), from_todo.next()) {
        (Some(&one), None) => half(one),
        _ => None,
    };
    let stays = |at: &Spot| !with.contains(at) && Some(*at) != half;
    !done.iter().filter(goes).all(whole) && done.iter().any(stays)
}

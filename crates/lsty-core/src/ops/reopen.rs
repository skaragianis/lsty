//! `reopen`: un-complete done tasks.

use std::cell::OnceCell;

use super::{
    claim::HUMAN_NAME,
    env::{Actor, Env},
    lifecycle::{ClaimOpts, claimed, emptied},
    moves::Fit,
    refs::Target,
    restore::{finish_move_back, move_back},
    result::Outcome,
    run::run,
    staged::Path,
    tokens::is_claim_tag,
    tx::{Tx, gone},
};
use crate::{
    errs::{Back, Fixed, Of, Result, Source},
    list::{State, TaskId},
    todotxt::{Holds, Kind, Line, Parts, Stamp, anchored, needs_date},
};

/// Un-completes each done target; an archived one moves back to the todo
/// file, as `restore` moves it. There is no blocked check.
///
/// # Errors
///
/// `wrong_state` for a task that would be left without a description.
pub fn reopen(
    env: &Env<'_>,
    targets: &[Target],
    opts: ClaimOpts,
) -> Result<Outcome> {
    let targets: Vec<Target> =
        targets.iter().cloned().map(Target::archived).collect();
    // The done file is locked for writing: an archived task leaves it.
    run(env, "reopen", true, |tx| {
        tx.dest = Some(Source::Todo);
        tx.each_task(&targets, opts.into(), |tx, id| {
            reopen_task(tx, env, id, opts)
        })
    })
    .map(|out| out.with_new_id_hints(env))
}

fn reopen_task(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<()> {
    let half = finish_move_back(tx, id)?;
    let source = tx.task(id).ok_or_else(gone)?.source();
    if half.is_none() && source == Source::Done {
        return move_back(tx, env, id, opts);
    }
    let finished = half.is_some();
    let id = half.unwrap_or(id);
    let name = tx.name(id);
    let task = tx.task(id).ok_or_else(gone)?;
    if task.state() != State::Done {
        if !finished {
            tx.say(name.of(Of::Fixed(Fixed::AlreadyOpen)));
        }
        return Ok(());
    }
    let (open, back) = unfinished(tx, env, id, opts)?;
    tx.set_line(id, open, Path::Action);
    tx.did(name.of(Of::Reopened(None, back)));
    Ok(())
}

/// The line of the task `id` without its mark, taken over when the
/// options say so, and what it says about whose claim it is back to.
///
/// # Errors
///
/// `wrong_state` when nothing would be left of the line.
pub(super) fn unfinished(
    tx: &Tx,
    env: &Env<'_>,
    id: TaskId,
    opts: ClaimOpts,
) -> Result<(Line, Option<Back>)> {
    let actor = &env.actor;
    let task = tx.task(id).ok_or_else(gone)?;
    let line = tx.snapshot().line(task);
    if reopens_empty(line) {
        return Err(emptied(tx, id));
    }
    Ok((
        reopened_line(line, env, opts.takeover),
        back_to(actor, line, opts),
    ))
}

/// Whether reopening `line` would leave nothing of it: the line a person
/// can only delete.
pub fn reopens_empty(line: &Line) -> bool {
    let leaves = leaves(line);
    // most lines end this at their first word
    line.texts().all(|t| leaves(&t)) && line.holds() > Holds::Nothing
}

/// Whether `open` is the line that reopening `line` gives, on whatever day
/// it was, spaces aside; or the one a move once gave for a line with no
/// priority or creation date, its first word `(B)` as the priority: whole,
/// or as `fit` asks. Whether a claim started one that is so but for its claim
/// is `Ask::may_fit`'s to ask.
pub(super) fn reopens_to(line: &Line, open: &Line, fit: Fit) -> bool {
    let is = open.parts();
    let own = line.parts().created;
    // Asked first, as they tell most lines apart for the least.
    let dated = own.is_none_or(|own| is.created == Some(own));
    if is.done || !dated {
        return false;
    }
    if !may_reopen_to(line, open, fit) {
        return false;
    }
    let priority = line.restored_priority();
    let word = is
        .priority
        .filter(|_| priority.is_none() && is.created.is_none());
    if priority.or(word) != is.priority || !reopens_dated(own, &is) {
        return false;
    }
    let word = word.map(|p| [b'(', p.letter(), b')']);
    let word = word.iter().map(|w| (Kind::Word, &w[..]));
    fit.of(kept(line), word.chain(open.texts()))
}

/// Whether the first words of the two lines and their ends let `open` be
/// what reopening `line` gives, as `fit` asks.
fn may_reopen_to(line: &Line, open: &Line, fit: Fit) -> bool {
    let mut words = line.first_word().into_iter().zip(open.first_word());
    if open.priority().is_none() && words.any(|(a, b)| a != b) {
        return false;
    }
    // A claim ends most lines: another one shows at once from there.
    let mut ends = kept(line).rev().zip(open.texts().rev());
    fit == Fit::ButClaims || ends.all(|(a, b)| a.1 == b.1)
}

/// The kind and text of each token of `line` that reopening it keeps.
pub(super) fn kept(
    line: &Line,
) -> impl DoubleEndedIterator<Item = (Kind, &[u8])> {
    let leaves = leaves(line);
    line.texts().filter(move |t| !leaves(t))
}

/// Whether the creation date of `open` is `own`, that of the done line, or
/// the one a reopen gives a line without: its text needs one in front.
fn reopens_dated(own: Option<Stamp>, open: &Parts<'_>) -> bool {
    own == open.created || (own.is_none() && needs_date(open))
}

#[cfg(test)]
thread_local! {
    /// How often a fact of a whole line was worked out to tell what
    /// reopening takes off it, so that a test can hold it to once.
    pub(super) static ASKED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Counts one fact of a line worked out (`ASKED`).
fn asked() {
    #[cfg(test)]
    ASKED.set(ASKED.get() + 1);
}

/// Whether reopening takes a token of `line`, its kind and text, off:
/// `wontdo:true`, the `pri:` and `ended:` tags, and the `owner:` of a
/// decision on a task never started, which only says who decided.
fn leaves(line: &Line) -> impl Fn(&(Kind, &[u8])) -> bool {
    // Asked only for a tag it decides, and of the line once.
    let (wontdo, underway) = (OnceCell::new(), OnceCell::new());
    let wontdo = move || {
        *wontdo.get_or_init(|| {
            asked();
            line.has_wontdo()
        })
    };
    let underway = move || {
        *underway.get_or_init(|| {
            asked();
            line.tags().underway
        })
    };
    move |&(kind, text)| {
        kind == Kind::Tag
            && (text.starts_with(b"pri:")
                || text.starts_with(b"ended:")
                || (text == b"wontdo:true" && wontdo())
                || (text.starts_with(b"owner:") && wontdo() && !underway()))
    }
}

/// What a reopened task says about whose claim it is back to.
fn back_to(actor: &Actor, line: &Line, opts: ClaimOpts) -> Option<Back> {
    let tags = line.tags();
    Some(match tags.owner {
        _ if opts.takeover => Back::NowYours,
        _ if !tags.underway => return None,
        Some(owner) => Back::To(owner.to_vec()),
        None if actor.is_human() => Back::YoursAgain,
        None => Back::To(HUMAN_NAME.to_vec()),
    })
}

/// `line` without its mark, completion date and `wontdo:true`, with its
/// priority back and its `pri:` and `ended:` tags gone, and the `owner:` of a
/// decision on a task never started, and a new claim for a `takeover`. A
/// text that starts like a stamp gets today's creation date in front.
fn reopened_line(line: &Line, env: &Env<'_>, takeover: bool) -> Line {
    let parts = Parts {
        done: false,
        priority: line.restored_priority(),
        completed: None,
        ..line.parts()
    };
    let leaves = leaves(line);
    anchored(&parts, env.clock.today_stamp(), |open| {
        let open = open.cut(|t| {
            leaves(&(t.kind, t.text)) || (takeover && is_claim_tag(t))
        });
        if takeover { claimed(&open, env) } else { open }
    })
}

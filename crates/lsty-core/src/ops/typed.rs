//! The line a person typed in place of a task's line.
//! Typing is not lost for a mistake that can be flagged instead, so a
//! bad date or recurrence, a second value for a key and a dependency
//! cycle are written and warned about.

use std::io::Write as _;

use super::{
    claim::{ClaimMode, Guard},
    env::Env,
    grant::{Grant, grant_ids},
    lifecycle::ClaimOpts,
    newline::refuse_break,
    refs::Target,
    result::Outcome,
    run::{Rules, run_with},
    staged::Path,
    stamps::word_read,
    tx::{Tx, gone, wrong_state},
};
use crate::{
    dates::{self, Date},
    errs::{Error, Fixed, Name, Of, Piece, Result, Words, lossy},
    list::TaskId,
    todotxt::{Holds, Kind, Line, Rec, TokenView, is_gap},
};

/// The warning that goes with a text the rules let through, of its task.
pub(super) type Warning = Option<Of>;

/// Writes `draft` over the line `target` names. Each grant gives its id to
/// the task it names, in the same write.
///
/// # Errors
///
/// `expect_mismatch` for a line that is not the one aimed at,
/// `invalid_value` for a line break, `wrong_state` for a line holding less
/// than the task's, or nothing, and a text that changes a stamp, and what the
/// rules refuse: a second `id:`, a taken id, a typed `started:` on a blocked
/// task and a claim of another.
pub fn edit_typed(
    env: &Env<'_>,
    target: &Target,
    draft: &[u8],
    grants: &[Grant],
) -> Result<Outcome> {
    refuse_break(draft, Piece::Task, None)?;
    run_with(env, "edit", false, Rules::WarnCycles, |tx| {
        let id = tx.anchor(target)?;
        tx.mark_primary(id)?;
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Guarded,
            opts: ClaimOpts::default(),
        };
        tx.guarded(guard, id, |tx| stage_typed(tx, env, id, draft))?;
        grant_ids(tx, env, grants)
    })
}

/// Stages the typed line over the task, and says what was done.
fn stage_typed(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    draft: &[u8],
) -> Result<()> {
    let task = tx.task(id).ok_or_else(gone)?;
    let old = tx.snapshot().line(task).clone();
    let name = tx.name(id);
    let parsed = Line::parse(draft);
    if parsed.holds() == Holds::Nothing {
        return Err(no_text(tx, id, &parsed));
    }
    let typed = trim_end(draft);
    let (text, warning) = soft_tags(typed, &old, env.clock.today());
    let new = tx.without_claim(env, id, Line::parse(text))?;
    if new.holds() < old.holds() {
        return Err(no_text(tx, id, &new));
    }
    if new.raw() == old.raw() {
        tx.say(name.of(Of::Fixed(Fixed::Unchanged)));
        return Ok(());
    }
    tx.set_line(id, new.clone(), Path::Typed);
    tx.say(name.clone().of(Of::Line(new.raw().to_vec())));
    tx.say_not_valid(&name, warning);
    tx.say_repeats(&name, &old, &new);
    Ok(())
}

/// The refusal of a text with less than the task held: the stamp word its
/// own word became, else an empty task.
fn no_text(tx: &Tx, id: TaskId, cur: &Line) -> Error {
    let (Some(task), Some(old)) = (tx.task(id), tx.line(id)) else {
        return gone();
    };
    if word_read(old, cur) {
        return tx.stamp_word_refusal(id);
    }
    let said = Fixed::EmptyTask.into();
    wrong_state(tx.snapshot(), task, task.state(), said, Words::Dd)
}

/// `text` without the spaces and tabs at its end.
fn trim_end(text: &[u8]) -> &[u8] {
    let keep = text
        .iter()
        .rposition(|b| !is_gap(*b))
        .map_or(0, |at| at + 1);
    text.get(..keep).unwrap_or_default()
}

/// The tags of `text` that `old` does not hold; a tag `old` holds twice
/// is held for two of the tags of `text`.
fn typed_tags<'a>(text: &'a Line, old: &Line) -> Vec<TokenView<'a>> {
    let mut held: Vec<&[u8]> = old
        .tokens()
        .filter(|t| t.kind == Kind::Tag)
        .map(|t| t.text)
        .collect();
    let mut out = Vec::new();
    for tok in text.tokens().filter(|t| t.kind == Kind::Tag) {
        match held.iter().position(|h| *h == tok.text) {
            Some(at) => {
                held.swap_remove(at);
            }
            None => out.push(tok),
        }
    }
    out
}

/// `text` with the fuzzy dates of the tags typed in it written as ISO
/// dates, and one warning that names every typed value that is not valid.
/// Tags that `old` already holds are left alone.
pub(super) fn soft_tags(
    text: &[u8],
    old: &Line,
    today: Date,
) -> (Vec<u8>, Warning) {
    let line = Line::parse(text);
    let mut out = Vec::with_capacity(text.len());
    let (mut bad, mut dates) = (Vec::new(), true);
    let mut last = 0;
    for tok in typed_tags(&line, old) {
        let date = if tok.is_tag(b"rec") {
            if Rec::parse(tok.value).is_some() {
                continue;
            }
            false
        } else if tok.is_tag(b"due") || tok.is_tag(b"t") {
            let value = lossy(tok.value);
            match dates::resolve(&value, today) {
                Ok(Some(date)) => {
                    out.extend_from_slice(
                        text.get(last..tok.start).unwrap_or_default(),
                    );
                    out.extend_from_slice(tok.key);
                    write!(out, ":{date}").ok();
                    last = tok.start + tok.text.len();
                    continue;
                }
                Ok(_) => continue,
                Err(_) => true,
            }
        } else {
            continue;
        };
        dates &= date;
        bad.push(tok.text.to_vec());
    }
    out.extend_from_slice(text.get(last..).unwrap_or_default());
    let of = if dates { Of::NotDates } else { Of::NotValid };
    (out, (!bad.is_empty()).then(|| of(bad)))
}

impl Tx {
    /// Says the warning of [`soft_tags`] of `name`, if there is one.
    pub(super) fn say_not_valid(&mut self, name: &Name, warning: Warning) {
        if let Some(of) = warning {
            self.say(name.clone().of(of));
        }
    }
}

#[cfg(test)]
mod typed_tests;

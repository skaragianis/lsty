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
    let typed = trim_end(draft);
    let (line, warning) = soft_line(typed, &old, env.clock.today());
    // a gap at the end can make a done mark of a lone `x`
    let bare = (typed.len() < draft.len()).then(|| Line::parse(draft));
    let parsed = bare.as_ref().unwrap_or(&line);
    if parsed.holds() == Holds::Nothing {
        return Err(no_text(tx, id, parsed));
    }
    let new = tx.without_claim(env, id, line)?;
    if new.holds() < old.holds() {
        return Err(no_text(tx, id, &new));
    }
    if new.raw() == old.raw() {
        tx.say(name.of(Of::Fixed(Fixed::Unchanged)));
        return Ok(());
    }
    tx.set_line(id, new.clone(), Path::Line);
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
    if word_read(old, cur, Path::Line) {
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
    let (out, warning) = soft_dates(&Line::parse(text), text, old, today);
    (out.unwrap_or_else(|| text.to_vec()), warning)
}

/// [`soft_tags`] as the line it parses to, `text` parsed once when no date
/// is written out.
fn soft_line(text: &[u8], old: &Line, today: Date) -> (Line, Warning) {
    let line = Line::parse(text);
    let (out, warning) = soft_dates(&line, text, old, today);
    (out.map_or(line, Line::parse), warning)
}

/// [`soft_tags`] of `text`, read as `line`: `None` for the text when no
/// date was written out.
fn soft_dates(
    line: &Line,
    text: &[u8],
    old: &Line,
    today: Date,
) -> (Option<Vec<u8>>, Warning) {
    let mut out = Vec::new();
    let (mut bad, mut dates) = (Vec::new(), true);
    let mut last = 0;
    for tok in typed_tags(line, old) {
        match soft_value(&tok, today) {
            Ok(Some(date)) => {
                out.extend_from_slice(
                    text.get(last..tok.start).unwrap_or_default(),
                );
                out.extend_from_slice(tok.key);
                write!(out, ":{date}").ok();
                last = tok.start + tok.text.len();
            }
            Ok(None) => {}
            Err(date) => {
                dates &= date;
                bad.push(tok.text.to_vec());
            }
        }
    }
    let respelled = last > 0;
    out.extend_from_slice(text.get(last..).unwrap_or_default());
    let of = if dates { Of::NotDates } else { Of::NotValid };
    (respelled.then_some(out), (!bad.is_empty()).then(|| of(bad)))
}

/// What a typed tag gives: the date a fuzzy `due:` or `t:` is written as,
/// if any, or, for a value that is not valid, whether it should be a date.
fn soft_value(
    tok: &TokenView<'_>,
    today: Date,
) -> std::result::Result<Option<Date>, bool> {
    if tok.is_tag(b"rec") {
        return Rec::parse(tok.value).map(|_| None).ok_or(false);
    }
    if !(tok.is_tag(b"due") || tok.is_tag(b"t")) {
        return Ok(None);
    }
    dates::resolve(&lossy(tok.value), today).map_err(|_| true)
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

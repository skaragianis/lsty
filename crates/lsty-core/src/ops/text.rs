//! `append`, `prepend`, `replace` and `del NR TERM`: edits of the text of
//! a task.

use super::{
    claim::{ClaimMode, Guard},
    env::Env,
    lifecycle::{ClaimOpts, hollowed},
    newline::refuse_break,
    refs::Target,
    result::Outcome,
    rules::{edit_text, needs_text},
    run::run,
    staged::Path,
    tokens::first_of_key,
    tx::Tx,
};
use crate::{
    errs::{Code, Error, Fixed, Of, Piece, Result, Usage},
    list::TaskId,
    todotxt::{
        Kind, Line, Parts, Priority, TokenView, exact, inside_span,
        is_claim_key, is_gap, trim, trim_range, typed_parts,
    },
};

/// The marks a sentence goes on after: appended text starting with one
/// of them needs no space before it.
const SENTENCE_MARKS: [u8; 4] = *b",.:;";

/// Adds `text` at the end of each target.
///
/// # Errors
///
/// A usage error for empty text, `invalid_value` for a bad text, `wrong_state`
/// for a text that makes a word of the line a stamp, and whatever the rules
/// refuse. Nothing is written then.
pub fn append(
    env: &Env<'_>,
    targets: &[Target],
    text: &str,
) -> Result<Outcome> {
    let text = edit_text(text, "append", env.clock.today())?;
    run(env, "append", false, |tx| {
        tx.each_edit(targets, &env.actor, |tx, id| {
            let old = tx.line_of(id)?;
            let raw = appended(old, text.as_bytes());
            if turns_to_stamps(old, &raw) {
                return Err(tx.stamp_word_refusal(id));
            }
            write_typed(tx, env, id, raw)
        })
    })
}

/// Puts `text` at the beginning of each target. The done mark, priority
/// and dates it starts with are read as [`replace`] reads them, and its
/// words go before the old ones.
///
/// # Errors
///
/// As [`append`]; also `wrong_state` for a text whose words would read
/// back as stamps.
pub fn prepend(
    env: &Env<'_>,
    targets: &[Target],
    text: &str,
) -> Result<Outcome> {
    let text = edit_text(text, "prepend", env.clock.today())?;
    let typed = typed_parts(text.as_bytes());
    run(env, "prepend", false, |tx| {
        tx.each_edit(targets, &env.actor, |tx, id| {
            let old = tx.line_of(id)?;
            let words = [typed.description, b" ", old.description()];
            let raw = restamped(old, &typed, trim(&words.concat()))
                .ok_or_else(|| tx.stamp_word_refusal(id))?;
            write_typed(tx, env, id, raw)
        })
    })
}

/// Writes `raw` as the typed new line of task `id`, or says it is
/// unchanged.
pub(super) fn write_typed(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    raw: Vec<u8>,
) -> Result<()> {
    let old = tx.line_of(id)?.clone();
    let name = tx.name(id);
    if raw == old.raw() {
        tx.say(name.of(Of::Fixed(Fixed::Unchanged)));
        return Ok(());
    }
    let new = tx.set_edited_on(env, id, Line::parse(raw), Path::Typed)?;
    tx.did(name.clone().of(Of::Line(new.raw().to_vec())));
    tx.say_repeats(&name, &old, &new);
    Ok(())
}

/// Whether `raw` (`old` with a text appended) is refused: `old` held its
/// one word and the line now reads it as a stamp, so it holds less. A line
/// of more words keeps one, so it is not parsed; a line with no word (a
/// date alone) has none to lose, so a text added to it is written.
fn turns_to_stamps(old: &Line, raw: &[u8]) -> bool {
    if !lone_word(old) {
        return false;
    }
    let new = Line::parse(raw);
    hollowed(old, &new) && !old.same_stamps(&new)
}

/// Whether the line has one plain word at most: the only line an appended
/// text can leave with none, when that word reads back as a stamp.
fn lone_word(line: &Line) -> bool {
    line.tokens()
        .filter(|t| t.kind == Kind::Word)
        .nth(1)
        .is_none()
}

/// The text goes after the line, or before the `id:` that ends it, which
/// then stays last.
fn appended(line: &Line, text: &[u8]) -> Vec<u8> {
    let glued = text.first().is_some_and(|c| SENTENCE_MARKS.contains(c));
    line.splice(text, !glued, true)
}

/// Gives each target the new text.
///
/// The text is read once: the done mark, priority and dates it starts
/// with, in the grammar of a line, are its stamps, and a text of stamps
/// alone is refused. Each stamp the text gives replaces the task's own and
/// each it does not give is kept; on a done task with no completion date,
/// a lone date is its completion date. The claim, the id and a done
/// task's priority are kept. A line whose words would read back as other
/// stamps is not written.
///
/// # Errors
///
/// As [`append`], and a usage error for a text of stamps alone; also
/// `wrong_state` for a text that changes the done mark or the id, or
/// whose words would read back as stamps, or that leaves the task with tags
/// alone, and
/// `claimed` for an agent on another actor's claim without `takeover`.
pub fn replace(
    env: &Env<'_>,
    targets: &[Target],
    text: &str,
    opts: ClaimOpts,
) -> Result<Outcome> {
    let text = edit_text(text, "replace", env.clock.today())?;
    let typed = typed_parts(text.as_bytes());
    if typed.description.is_empty() {
        return Err(needs_text("replace"));
    }
    run(env, "replace", false, |tx| {
        let guard = Guard {
            actor: &env.actor,
            mode: ClaimMode::Guarded,
            opts,
        };
        tx.each_guarded(targets, guard, |tx, id| {
            let old = tx.line_of(id)?;
            let raw = replaced(old, &typed)
                .ok_or_else(|| tx.stamp_word_refusal(id))?;
            write_typed(tx, env, id, raw)
        })
    })
}

/// `old` with the stamps and the words of `typed`, and the tokens of
/// `old` it keeps.
fn replaced(old: &Line, typed: &Parts<'_>) -> Option<Vec<u8>> {
    let body = Line::parse(typed.description);
    restamped(
        old,
        typed,
        &[typed.description, &kept_tokens(old, &body)].concat(),
    )
}

/// `old` with the stamps of `typed` and `description`: each stamp typed
/// replaces the old one, the done mark is either's, and a done line with
/// no completion date takes the creation date as one. `None` when the line
/// would not read back with these stamps.
fn restamped(
    old: &Line,
    typed: &Parts<'_>,
    description: &[u8],
) -> Option<Vec<u8>> {
    let own = old.parts();
    let done = typed.done || own.done;
    let mut completed = typed.completed.or(own.completed);
    let mut created = typed.created.or(own.created);
    if done && completed.is_none() {
        completed = created.take();
    }
    exact(&Parts {
        done,
        priority: kept_priority(old, typed.priority),
        completed,
        created,
        description,
    })
}

/// The priority field of the new line: the text's own on an open task,
/// the old one on a done task unless the text asks for another, which
/// the stamp check refuses.
fn kept_priority(old: &Line, own: Option<Priority>) -> Option<Priority> {
    own.filter(|own| !old.is_done() || Some(*own) != old.effective_priority())
        .or_else(|| old.priority())
}

/// The old claim tags (and a done task's `pri:`) the new text lacks,
/// then the old id, each after a space.
fn kept_tokens(old: &Line, next: &Line) -> Vec<u8> {
    let done = old.is_done();
    let keeps = |tok: &TokenView<'_>| {
        tok.kind == Kind::Tag
            && (is_claim_key(tok.key) || (done && tok.key == b"pri"))
            && first_of_key(next, tok.key).is_none()
    };
    let mut kept: Vec<Vec<u8>> = old
        .tokens()
        .filter(keeps)
        .map(|t| t.text.to_vec())
        .collect();
    if let Some(id) = old.tags().id
        && first_of_key(next, b"id").is_none()
    {
        kept.push([b"id:".as_slice(), id].concat());
    }
    kept.iter()
        .flat_map(|t| [b" ", t.as_slice()].concat())
        .collect()
}

/// Removes `term` from the description of each target where it stands as
/// a whole word (or a run of whole words): between the start or end of
/// the description or spaces or tabs.
///
/// # Errors
///
/// A usage error for an empty term, `invalid_value` for a term with a
/// line break, and whatever the rules refuse: `wrong_state` for a task left
/// with tags alone.
pub fn del_term(
    env: &Env<'_>,
    targets: &[Target],
    term: &str,
) -> Result<Outcome> {
    let term = term_text(term)?;
    run(env, "del", false, |tx| {
        tx.each_edit(targets, &env.actor, |tx, id| {
            delete_term(tx, env, id, term)
        })
    })
}

fn term_text(raw: &str) -> Result<&str> {
    let term = raw.trim();
    if term.is_empty() {
        return Err(Error::new(Code::Usage, Usage::DelNeedsTerm));
    }
    refuse_break(term.as_bytes(), Piece::Term, None)?;
    Ok(term)
}

fn delete_term(
    tx: &mut Tx,
    env: &Env<'_>,
    id: TaskId,
    term: &str,
) -> Result<()> {
    let line = tx.line_of(id)?.clone();
    let name = tx.name(id);
    let desc = line.description();
    // white space at the start of the description stays, so the word
    // after it cannot become a priority or a date
    let lead = desc.get(..trim_range(desc).start).unwrap_or_default();
    let Some(kept) = without_term(desc, lead.len(), term.as_bytes()) else {
        tx.say(name.of(Of::HasNoTerm(term.as_bytes().to_vec())));
        return Ok(());
    };
    let raw = [line.head(), lead, &kept].concat();
    let edited = Line::parse(raw);
    if !line.same_stamps(&edited) {
        return Err(tx.stamp_word_refusal(id));
    }
    let new = tx.set_edited(env, id, edited)?;
    tx.did(name.of(Of::Line(new.raw().to_vec())));
    Ok(())
}

/// The offsets where `term` stands in `hay` between the ends or blanks.
/// `term` is not empty. Matches do not overlap.
fn whole_words<'a>(
    hay: &'a [u8],
    term: &'a [u8],
) -> impl Iterator<Item = usize> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        let at = (from..=hay.len().checked_sub(term.len())?).find(|&at| {
            hay.get(at..at + term.len()) == Some(term)
                && at
                    .checked_sub(1)
                    .is_none_or(|b| hay.get(b).copied().is_some_and(is_gap))
                && hay.get(at + term.len()).copied().is_none_or(is_gap)
        })?;
        from = at + term.len();
        Some(at)
    })
}

/// What stays of `desc` after its first `from` bytes (white space that is
/// kept in front) once `term` is gone from every place it is a whole word:
/// the blanks around the removals become one space. `None` when there is
/// no such place. A place that cuts a quoted span stays.
fn without_term(desc: &[u8], from: usize, term: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(desc.len());
    let mut pos = from;
    let mut found = false;
    let cuts = |at: &usize| {
        inside_span(desc, *at) || inside_span(desc, at + term.len())
    };
    for at in whole_words(desc, term).filter(|at| !cuts(at)) {
        found = true;
        out.extend_from_slice(desc.get(pos..at).unwrap_or_default());
        while out.last().copied().is_some_and(is_gap) {
            out.pop();
        }
        out.push(b' ');
        pos = skip_blanks(desc, at + term.len());
    }
    out.extend_from_slice(desc.get(pos..).unwrap_or_default());
    found.then(|| trim(&out).to_vec())
}

fn skip_blanks(bytes: &[u8], from: usize) -> usize {
    let tail = bytes.get(from..).unwrap_or_default();
    from + tail.iter().take_while(|b| is_gap(**b)).count()
}

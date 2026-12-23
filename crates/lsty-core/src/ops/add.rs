//! `add`: create tasks at the end, at the top, or next to another task.

use std::sync::Arc;

use super::{
    dep::wait_for,
    env::{Env, Toggle},
    grant::{Grant, grant_ids},
    idrules::refuse_agent_id,
    ids::Taken,
    ifabsent::{How, OpenWords, Placed},
    newline::{invalid_text, refuse_break},
    refs::{Target, invalid_id},
    result::Outcome,
    rules::{blocked_error, check_rec, expand_first, needs_text},
    run::run,
    seen::Seen,
    staged::{LineRef, Path},
    tokens::is_claim_tag,
    tx::{Tx, gone},
};
use crate::{
    errs::{
        Added, Code, Error, Field, Fixed, Msg, Name, Of, Piece, Refusal,
        Result, Source, TaskWords, Words, lossy,
    },
    list::{FoundId, Snapshot, Task},
    todotxt::{Holds, Id, Line, Parts, Priority, build, typed_parts},
};

/// Where new lines go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// After the last line of the file.
    #[default]
    End,
    /// Before line 1.
    Top,
    /// Directly below the task.
    After(Target),
    /// Directly above the task.
    Before(Target),
    /// Next to a line of a reading, where it stands now; once the line is
    /// gone, directly after the nearest earlier line that still is.
    Beside {
        /// The reading.
        seen: Seen,
        /// The index of the line in the reading.
        at: usize,
        /// Below the line, not above it.
        below: bool,
    },
}

/// Which id the new tasks get.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum IdChoice {
    /// Every new task gets a random id; a task found by `if_absent` gets
    /// one only for an agent.
    #[default]
    Implied,
    /// Every task gets its own random id.
    Random,
    /// The one task gets this id.
    Chosen(Id),
}

impl IdChoice {
    /// The choice of `id` for the one task of `texts`.
    ///
    /// # Errors
    ///
    /// A usage error for several texts, and `invalid_value` for an id lsty
    /// may not write.
    pub fn chosen(id: &str, texts: usize) -> Result<Self> {
        if texts > 1 {
            return Err(Error::new(Code::Usage, Refusal::SharedId)
                .with_hint(Words::IdEachLine));
        }
        Id::new(id).map(Self::Chosen).ok_or_else(|| invalid_id(id))
    }
}

/// The tasks to add.
#[derive(Clone, Debug, Default)]
pub struct AddParams {
    /// One text per new task, in order.
    pub texts: Vec<String>,
    /// Where the lines go.
    pub place: Place,
    /// The priority given with `--pri`.
    pub pri: Option<Priority>,
    /// Whether to write the creation date.
    pub date: Toggle,
    /// Which ids to give.
    pub id: IdChoice,
    /// Skip a text that an open task of the todo file already matches.
    pub if_absent: bool,
    /// Ids to give to tasks the texts wait for, in the same write.
    pub grants: Vec<Grant>,
    /// The task that waits for the new task, in the same write. The new
    /// task gets an id; with this, only one text and not `if_absent`.
    pub blocks: Option<Target>,
}

/// What a new line needs after its text is composed.
#[derive(Debug)]
pub(super) struct NewLine {
    pub(super) line: Line,
    /// The id the line has, or gets.
    pub(super) wanted: Wanted,
}

impl NewLine {
    /// The id a person typed or chose, which lsty may write.
    pub(super) const fn chosen_id(&self) -> Option<&Id> {
        match &self.wanted {
            Wanted::Typed(id) | Wanted::Chosen(id) => Some(id),
            Wanted::Fresh | Wanted::Random | Wanted::Unwritable(_) => None,
        }
    }

    /// The id that names the task: the one in the text, or the one
    /// chosen, or one lsty may not write.
    pub(super) fn key_id(&self) -> Option<&[u8]> {
        match &self.wanted {
            Wanted::Typed(id) | Wanted::Chosen(id) => {
                Some(id.as_str().as_bytes())
            }
            Wanted::Unwritable(raw) => Some(raw),
            Wanted::Fresh | Wanted::Random => None,
        }
    }
}

#[derive(Debug)]
pub(super) enum Wanted {
    /// The id the text carries: nothing to append.
    Typed(Id),
    /// An id the text carries that lsty may not write: the line keeps it,
    /// links nothing, and the id rules refuse it.
    Unwritable(Vec<u8>),
    Chosen(Id),
    /// A random id for a new line, and none for a line found.
    Fresh,
    /// A random id for a new line, and for a line found without one.
    Random,
}

/// Writes one new task per text, as one block, in one write.
///
/// # Errors
///
/// A usage or `invalid_value` error for a text or option that is not
/// accepted, `no_task` or `wrong_state` for the anchor, and whatever the
/// rules of the written lines refuse. Nothing is written then.
pub fn add(env: &Env<'_>, params: &AddParams) -> Result<Outcome> {
    let lines = compose_all(env, params)?;
    run(env, "add", false, |tx| stage(tx, env, params, &lines))
}

fn compose_all(env: &Env<'_>, p: &AddParams) -> Result<Vec<NewLine>> {
    p.check()?;
    p.texts.iter().map(|t| compose(env, p, t)).collect()
}

impl AddParams {
    /// Refuses what no text can fix: no text at all, or `blocks` with
    /// several texts or `if_absent`. `add` checks this first.
    ///
    /// # Errors
    ///
    /// A usage error.
    pub fn check(&self) -> Result<()> {
        if self.texts.is_empty() {
            return Err(needs_text("add"));
        }
        if self.blocks.is_some() && (self.texts.len() > 1 || self.if_absent) {
            return Err(Error::new(Code::Usage, Refusal::AddedAlone));
        }
        Ok(())
    }
}

fn compose(env: &Env<'_>, p: &AddParams, raw: &str) -> Result<NewLine> {
    let text = raw.trim();
    refuse_break(text.as_bytes(), Piece::Task, Some(Words::Addm))?;
    // The stamps typed in front are the task's own, as `replace` reads
    // them; a text of stamps or tags alone has no words.
    let typed = typed_parts(text.as_bytes());
    if typed.holds() < Holds::Text {
        return Err(needs_text("add"));
    }
    if typed.done {
        return Err(invalid_text(Refusal::NewDone.into(), Words::AddThenDo));
    }
    if let (Some(own), Some(given)) = (typed.priority, p.pri)
        && own != given
    {
        return Err(Error::new(Code::Usage, Refusal::HasPriority(own)));
    }
    let today = env.clock.today();
    let stamp = p.date.resolve(env.config.include_creation);
    let created = typed
        .created
        .or_else(|| stamp.then(|| env.clock.today_stamp()));
    let body = expand_first(typed.description, today)?;
    let raw = build(&Parts {
        priority: typed.priority.or(p.pri).or(env.config.default_priority),
        created,
        description: &body,
        ..Parts::default()
    });
    finish(env, p, raw)
}

/// Checks the tags of the composed line and decides which id it gets.
fn finish(env: &Env<'_>, p: &AddParams, raw: Vec<u8>) -> Result<NewLine> {
    let line = Line::parse(raw);
    check_rec(&line)?;
    let agent = !env.actor.is_human();
    if agent {
        refuse_claim_tags(&line)?;
    }
    let typed = line.tags().id;
    refuse_agent_id(
        &env.actor,
        typed.is_some() || matches!(p.id, IdChoice::Chosen(_)),
    )?;
    if let (Some(typed), IdChoice::Chosen(chosen)) = (typed, &p.id)
        && typed != chosen.as_str().as_bytes()
    {
        return Err(mismatch(typed, chosen));
    }
    let wanted = wanted_id(typed, &p.id, agent || p.blocks.is_some());
    Ok(NewLine { line, wanted })
}

/// Which id the line has, or gets appended.
fn wanted_id(typed: Option<&[u8]>, choice: &IdChoice, agent: bool) -> Wanted {
    if let Some(typed) = typed {
        return Id::new(typed).map_or_else(
            || Wanted::Unwritable(typed.to_vec()),
            Wanted::Typed,
        );
    }
    match choice {
        IdChoice::Chosen(chosen) => Wanted::Chosen(chosen.clone()),
        IdChoice::Random => Wanted::Random,
        IdChoice::Implied if agent => Wanted::Random,
        IdChoice::Implied => Wanted::Fresh,
    }
}

/// An id typed in the text that is not the one chosen.
fn mismatch(typed: &[u8], chosen: &Id) -> Error {
    Error::new(
        Code::Usage,
        Refusal::TwoIds(lossy(typed), chosen.to_string()),
    )
}

fn refuse_claim_tags(line: &Line) -> Result<()> {
    let Some(tok) = line.tokens().find(is_claim_tag) else {
        return Ok(());
    };
    let key = lossy(tok.key);
    Err(Error::new(Code::WrongState, Refusal::AgentKey(key))
        .with_hint(if tok.is_tag(b"ended") {
            Words::Ended
        } else {
            Words::AddThenStart
        })
        .with_field("state", Field::Str("todo".to_owned())))
}

fn stage(
    tx: &mut Tx,
    env: &Env<'_>,
    p: &AddParams,
    lines: &[NewLine],
) -> Result<()> {
    grant_ids(tx, env, &p.grants)?;
    let waiting = p.blocks.as_ref().map(|t| tx.anchor(t)).transpose()?;
    let after = insert_point(tx, &p.place)?;
    let named = lines.iter().filter_map(NewLine::key_id);
    let held = tx.edited_ids().into_iter().chain(named.map(<[u8]>::to_vec));
    let mut taken = Taken::new(held);
    let mut open = OpenWords::default();
    let mut placed = Vec::with_capacity(lines.len());
    for line in lines {
        let found = if p.if_absent {
            tx.settle(env, line, (&mut taken, &mut open))?
        } else {
            None
        };
        let one = if let Some(one) = found {
            one
        } else {
            let (raw, id) = with_id(tx, env, line, &mut taken)?;
            // Under `--blocks` only an `Unwritable` id leaves `id` empty,
            // and the id rules refuse that one at commit.
            if let (Some(waiting), Some(id)) = (waiting, &id) {
                wait_for(tx, env, waiting, id)?;
            }
            let line = tx.insert(Source::Todo, after, raw, Path::Line);
            open.enter(tx, line.index);
            Placed {
                line,
                how: How::Added,
            }
        };
        tx.push_primary(one.line);
        placed.push(one);
    }
    drop(open);
    announce(tx, env, &placed)?;
    Ok(())
}

/// A new line as written, and the id it has.
type WithId = (Arc<[u8]>, Option<FoundId>);

/// The line, with the id it is to get appended, and the id it then has:
/// typed, chosen or drawn where no line has it, which the id rules hold
/// to finding the line once written.
fn with_id(
    tx: &Tx,
    env: &Env<'_>,
    line: &NewLine,
    taken: &mut Taken,
) -> Result<WithId> {
    let id = match &line.wanted {
        Wanted::Typed(id) => {
            return Ok((line.line.shared(), Some(FoundId::new(id.clone()))));
        }
        Wanted::Unwritable(_) => return Ok((line.line.shared(), None)),
        Wanted::Fresh => return drawn_id(tx, env, taken, &line.line),
        Wanted::Chosen(id) => id.clone(),
        Wanted::Random => taken.draw(tx.snapshot(), env.ids)?,
    };
    let with = append_id(&line.line, id.as_str().as_bytes())?;
    Ok((with, Some(FoundId::new(id))))
}

/// `line` with a new random id appended, for a line nobody asked an id
/// for, and that id; text that cannot take one (only a prefix-like word)
/// stays as it is, without one.
pub(super) fn drawn_id(
    tx: &Tx,
    env: &Env<'_>,
    taken: &mut Taken,
    line: &Line,
) -> Result<WithId> {
    let id = taken.draw(tx.snapshot(), env.ids)?;
    Ok(match append_id(line, id.as_str().as_bytes()) {
        Ok(with) => (with, Some(FoundId::new(id))),
        Err(_) => (line.shared(), None),
    })
}

/// `line` with the token `id:ID` appended.
pub(super) fn append_id(line: &Line, id: &[u8]) -> Result<Arc<[u8]>> {
    let tag = [b"id:".as_slice(), id].concat();
    match line.append_token(&tag) {
        Ok(with) => Ok(with.shared()),
        Err(_) => Err(word_id_error(line.raw(), id)),
    }
}

fn word_id_error(raw: &[u8], id: &[u8]) -> Error {
    let raw = lossy(raw);
    let id = lossy(id);
    Error::new(Code::InvalidValue, Refusal::CantGiveId(raw, id.clone()))
        .with_hint(Words::PrefixWord)
        .with_field("field", Field::Str("id".to_owned()))
        .with_field("value", Field::Str(id))
}

/// The number of the line the new lines go after; 0 is the top.
pub(super) fn insert_point(tx: &mut Tx, place: &Place) -> Result<usize> {
    match place {
        Place::Top => Ok(0),
        Place::End => Ok(tx.snapshot().todo().lines.len()),
        Place::After(anchor) => anchor_index(tx, anchor).map(|i| i + 1),
        Place::Before(anchor) => anchor_index(tx, anchor),
        Place::Beside { seen, at, below } => {
            Ok(seen.beside(&tx.snapshot().todo().lines, *at, *below))
        }
    }
}

/// The index of the anchor's line.
fn anchor_index(tx: &mut Tx, anchor: &Target) -> Result<usize> {
    let id = tx.anchor(anchor)?;
    let task = tx.task(id).ok_or_else(gone)?;
    Ok(task.nr().index())
}

/// Says what was added or found, and refuses a task that starts while
/// it waits.
fn announce(tx: &mut Tx, env: &Env<'_>, placed: &[Placed]) -> Result<()> {
    let after = tx.snapshot_after(env);
    for one in placed {
        let Some(task) = tx.task_after(&after)(one.line) else {
            continue;
        };
        if one.how == How::Added && after.tags(task).underway && task.blocked()
        {
            return Err(blocked_start(tx, &after, task));
        }
        let name = named(&after, (task, one.line));
        let said = message(one.how, &after, task, &name);
        tx.report(one.how != How::Found, said);
        if one.how == How::Added {
            tx.say_repeats(&name, &Line::parse([]), after.line(task));
        }
    }
    Ok(())
}

fn named(after: &Snapshot, (task, at): (&Task, LineRef)) -> Name {
    let nr = task.nr();
    after.name(task, nr.to_string()).written(nr, at)
}

fn message(how: How, after: &Snapshot, task: &Task, name: &Name) -> Msg {
    let how = match how {
        How::Added => Added::Added,
        How::Found => Added::Found,
        How::Named => Added::Named,
    };
    let id = after.found_id(task).map(FoundId::text);
    name.clone()
        .of(Of::Added(how, id, TaskWords::of(after.line(task))))
}

fn blocked_start(tx: &Tx, after: &Snapshot, task: &Task) -> Error {
    let said = Fixed::NewTaskWaits.into();
    blocked_error(after, task, said, &|b| tx.ref_read(after, b))
        .with_hint(Words::Unstarted)
}

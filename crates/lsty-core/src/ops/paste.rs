//! `paste`: put lines of the clipboard into the list as one block, as
//! moves of lines lsty itself yanked or as copies, in one write.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use super::{
    add::{Place, drawn_id, insert_point},
    env::Env,
    id::with_drawn_id,
    ids::Taken,
    newline::invalid_text,
    relink::{Moved, OldCut, Relink, Waits, relink},
    result::Outcome,
    run::{Rules, run_with},
    spawn::spawn,
    staged::Path,
    tx::Tx,
    typed::{Warning, soft_tags},
};
use crate::{
    errs::{Code, Count, Error, FoundId, Msg, Refusal, Result},
    list::Snapshot,
    todotxt::{Holds, Line, build, one_line, raw_id, trim, typed_parts},
};

/// A line to paste. An own line comes from lsty's own yank; the other
/// kind is foreign text, which becomes one task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteLine {
    /// A line lsty yanked.
    Own {
        /// The line.
        raw: Arc<[u8]>,
        /// The dependents that a delete of the line unlinked.
        relink: Vec<Relink>,
        /// Their older cuts, each where the one after it says.
        older: Vec<OldCut>,
        /// The todo lines that were exactly this line in the reading it was
        /// yanked from, itself included, or 1 when no reading tells; 0 for a
        /// line of the done file. Read only for a line with no id: one with
        /// 0 is a copy. The others of one text count the most that any of
        /// them says, and at least their number: the first as many as that
        /// exceeds the todo lines now holding it are moves, the rest copies.
        had: usize,
    },
    /// Foreign text: the whole of it becomes one task.
    Foreign(Vec<u8>),
}

/// Adds the lines as one block at `place`: an own line whose original is
/// gone is a move (see [`PasteLine::Own`]), any other line a copy. The
/// lines pass the rules of the text a person typed unless they are moves.
///
/// # Errors
///
/// A usage error when there are no lines, `invalid_value` for a copy
/// that cannot be made or a foreign text with no description, `cycle` for
/// a task it would leave on a loop, and `no_task` or `wrong_state` for the
/// anchor of `place`. Nothing is written then.
pub fn paste(
    env: &Env<'_>,
    lines: &[PasteLine],
    place: &Place,
) -> Result<Outcome> {
    run_with(env, "paste", false, Rules::Paste, |tx| {
        stage(tx, env, lines, place)
    })
}

/// A line to paste as written, and its id.
type Read<'l> = (&'l [u8], Option<&'l [u8]>);

/// What the paste itself has taken, and of each pasted own line with no
/// id, how many of its lines may still move: those it had beyond those the
/// todo file holds now; and how many are pasted.
struct Holdings<'a> {
    ids: HashSet<Vec<u8>>,
    left: HashMap<&'a [u8], (usize, usize)>,
}

impl<'a> Holdings<'a> {
    fn of(tx: &Tx, lines: &'a [PasteLine]) -> Self {
        let own = lines.iter().filter_map(|line| match line {
            PasteLine::Own { raw, had, .. } if *had > 0 => {
                Some((&**raw, *had))
            }
            PasteLine::Own { .. } | PasteLine::Foreign(_) => None,
        });
        let mut left: HashMap<&[u8], (usize, usize)> = HashMap::new();
        for (raw, had) in own {
            let (most, n) = left.entry(raw).or_default();
            *n += 1;
            *most = had.max(*most).max(*n);
        }
        for line in &tx.snapshot().todo().lines {
            if let Some((n, _)) = left.get_mut(line.raw()) {
                *n = n.saturating_sub(1);
            }
        }
        Self {
            // a set that grows hashes them all again
            ids: HashSet::with_capacity(lines.len()),
            left,
        }
    }

    /// Whether the line `raw`, or the task its `id` names, is held: a line
    /// with no id that its yank counted in no todo line (`had`) always is.
    fn has(&self, snap: &Snapshot, (raw, id): Read<'_>, had: usize) -> bool {
        match id {
            Some(id) => {
                self.ids.contains(id)
                    || snap.tasks_with_id(id).next().is_some()
            }
            None => {
                had == 0 || self.left.get(raw).is_none_or(|(n, _)| *n == 0)
            }
        }
    }

    /// Notes that the line `raw`, of the id `id`, is now held.
    fn take(&mut self, (raw, id): Read<'_>) {
        match id {
            Some(id) => {
                self.ids.insert(id.to_vec());
            }
            None => {
                if let Some((n, _)) = self.left.get_mut(raw) {
                    *n -= 1;
                }
            }
        }
    }
}

/// Takes from `deps`, the `dep:` ids of a pasted line of the id `id`, those
/// that the list's line with that id has. A `copy` of a line with no id is
/// held as it is, so it adds none; what is no copy is not in the list.
fn keep_added(
    snap: &Snapshot,
    deps: &mut Vec<&[u8]>,
    (id, copy): (Option<&[u8]>, bool),
) {
    match id {
        _ if !copy => {}
        None => deps.clear(),
        Some(id) => {
            if let Some(task) = snap.first_with(id) {
                let have = snap.line(task).tags().deps;
                deps.retain(|dep| !have.contains(dep));
            }
        }
    }
}

/// What staging the lines learns on the way.
struct Pasting<'a> {
    env: &'a Env<'a>,
    after: usize,
    held: Holdings<'a>,
    lines: &'a [PasteLine],
    /// The ids no new task may get, once one is drawn.
    taken: Option<Taken>,
    /// The `dep:` ids the own lines bring, to be found in the list, each with
    /// a line break after it; with `loose`, one more after those of each
    /// line.
    deps: Vec<u8>,
    /// Whether a link may be left off.
    loose: bool,
    /// The own lines that went in, as moves or as copies.
    moved: Vec<Moved<'a>>,
    /// The number of lines a foreign text was joined from, when several.
    joined: usize,
}

fn stage(
    tx: &mut Tx,
    env: &Env<'_>,
    lines: &[PasteLine],
    place: &Place,
) -> Result<()> {
    if lines.is_empty() {
        return Err(Error::new(Code::Usage, Refusal::NothingToPaste));
    }
    let mut p = Pasting {
        env,
        after: insert_point(tx, place)?,
        held: Holdings::of(tx, lines),
        lines,
        taken: None,
        deps: Vec::new(),
        loose: has_loose(lines),
        moved: Vec::new(),
        joined: 0,
    };
    let mut typed = Vec::new();
    let first = tx.todo.rows().len();
    for line in lines {
        let (line, path) = match line {
            PasteLine::Foreign(text) => {
                let (line, warning) = p.foreign(tx, text)?;
                let index = tx.todo.rows().len();
                typed.push((index, line.clone(), warning));
                (line, Path::Text)
            }
            PasteLine::Own {
                raw,
                relink,
                older,
                had,
            } => {
                let line = p.own(tx, (raw, *had), (relink, older))?;
                (line, Path::Action)
            }
        };
        tx.hold_line(line, path);
    }
    for index in tx.todo.place(p.after, first) {
        tx.push_primary(tx.todo.line_ref(index));
    }
    let waits = p.check_deps(tx)?;
    tx.say(p.summary(lines.len()));
    for (index, line, warning) in typed {
        let name = tx.row_name(tx.todo.line_ref(index));
        tx.say_not_valid(&name, warning);
        tx.say_repeats(&name, &Line::parse([]), &line);
    }
    relink(tx, p.moved, waits);
    Ok(())
}

/// Whether a link that the lines give back is loose.
fn has_loose(lines: &[PasteLine]) -> bool {
    lines.iter().any(|line| match line {
        PasteLine::Own { relink, .. } => relink.iter().any(|r| r.loose),
        PasteLine::Foreign(_) => false,
    })
}

/// The ids of the own lines, which no new task may take.
fn own_ids(lines: &[PasteLine]) -> impl Iterator<Item = Vec<u8>> {
    lines.iter().filter_map(|line| match line {
        PasteLine::Own { raw, .. } => raw_id(raw).map(<[u8]>::to_vec),
        PasteLine::Foreign(_) => None,
    })
}

impl<'a> Pasting<'a> {
    /// Refuses a `dep:` of the own lines that finds no one task. The tasks
    /// they wait for, where a link may be left off.
    fn check_deps(&self, tx: &Tx) -> Result<Option<Waits>> {
        let mut waits = self.loose.then(Waits::default);
        for dep in self.deps.split_inclusive(|b| *b == b'\n') {
            let dep = dep.strip_suffix(b"\n").unwrap_or(dep);
            if dep.is_empty() {
                waits.iter_mut().for_each(Waits::end_line);
                continue;
            }
            let met = tx.check_dep_target(dep)?;
            if let Some(waits) = &mut waits {
                let first = || tx.snapshot().first_with(dep);
                let first = || Some(first()?.task_id().index());
                waits.add(met.or_else(first));
            }
        }
        Ok(waits)
    }

    /// An own line, with the todo lines it was yanked from (`had`), goes
    /// in as a copy when the list holds it, and as a move when it does not.
    fn own(
        &mut self,
        tx: &Tx,
        (raw, had): (&'a Arc<[u8]>, usize),
        (relink, older): (&'a [Relink], &'a [OldCut]),
    ) -> Result<Line> {
        let parsed = Line::parse_shared(raw);
        let mut tags = parsed.tags();
        let named = (parsed.raw(), tags.id);
        let copy = self.held.has(tx.snapshot(), named, had);
        keep_added(tx.snapshot(), &mut tags.deps, (tags.id, copy));
        for dep in &tags.deps {
            self.deps.extend_from_slice(dep);
            self.deps.push(b'\n');
        }
        if self.loose {
            self.deps.push(b'\n');
        }
        if copy {
            // A copy is lsty's own line: a text that is one stamp-like word
            // gets today's creation date in front and its id.
            let copied = Line::parse(self.copied(&parsed, &parsed).0);
            let ids = self.env.ids;
            let id = self.taken().draw(tx.snapshot(), ids)?;
            let today = self.env.clock.today_stamp();
            let line = with_drawn_id(&copied, &id, today);
            self.moved.push(Moved {
                id: tags.id.unwrap_or_default().to_vec(),
                copy: Some(FoundId::new(id)),
                relink,
                older,
            });
            return Ok(line);
        }
        self.held.take(named);
        self.moved.push(Moved {
            id: tags.id.unwrap_or_default().to_vec(),
            copy: None,
            relink,
            older,
        });
        Ok(parsed)
    }

    /// The ids no new task may get: most pastes make none.
    fn taken(&mut self) -> &mut Taken {
        self.taken
            .get_or_insert_with(|| Taken::new(own_ids(self.lines)))
    }

    /// `raw` with a new id drawn for it.
    fn drawn(&mut self, tx: &Tx, raw: Vec<u8>) -> Result<Line> {
        let line = Line::parse(raw);
        let (raw, _) = drawn_id(tx, self.env, self.taken(), &line)?;
        Ok(Line::parse(raw))
    }

    /// The line of foreign text: joined into one line, its stamps read as a
    /// typed text's (`typed_parts`), then made a new open task as `spawn`
    /// makes one (a typed creation date gives way to today's); with a new
    /// id; and the warning about its values.
    fn foreign(&mut self, tx: &Tx, text: &[u8]) -> Result<(Line, Warning)> {
        let (text, lines) = join_foreign(text);
        if lines > 1 {
            self.joined = lines;
        }
        let line = Line::parse(build(&typed_parts(&text)));
        let (raw, warning) = self.copied(&line, &Line::parse([]));
        if Line::parse(&raw).holds() < Holds::Text {
            return Err(invalid_text(
                Refusal::EmptyTask.into(),
                Msg::default(),
            ));
        }
        Ok((self.drawn(tx, raw)?, warning))
    }

    /// A new open task made from `line`, with the dates of its tags
    /// written out unless `held` has them already, and the warning about
    /// the values it could not.
    fn copied(&self, line: &Line, held: &Line) -> (Vec<u8>, Warning) {
        let spawned = spawn(self.env, line);
        soft_tags(spawned.raw(), held, self.env.clock.today())
    }

    fn summary(&self, n: usize) -> Count {
        let moves = self.moved.iter().filter(|m| m.copy.is_none()).count();
        Count::Pasted(n, moves, self.joined)
    }
}

/// Foreign text as one line: line breaks and tabs are spaces and the
/// ends are trimmed. Also the number of lines it had.
fn join_foreign(text: &[u8]) -> (Vec<u8>, usize) {
    let text = trim(text);
    let (mut flat, mut lines) = (Vec::with_capacity(text.len()), 1);
    for chunk in text.utf8_chunks() {
        let (one, breaks) = one_line(chunk.valid());
        flat.extend(one.bytes());
        flat.extend(chunk.invalid());
        lines += breaks;
    }
    (flat, lines)
}

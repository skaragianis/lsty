//! `paste`: put lines of the clipboard into the list as one block, as
//! moves of lines lsty itself yanked or as copies, in one write.

use std::collections::HashSet;

use super::{
    add::{Place, drawn_id, insert_point},
    counted,
    env::Env,
    id::with_drawn_id,
    ids::Taken,
    newline::invalid_text,
    relink::{Moved, Relink, relink},
    result::Outcome,
    run::{Rules, run_with},
    spawn::spawn,
    staged::Path,
    tx::Tx,
    typed::soft_tags,
};
use crate::{
    errs::{Code, Error, Result, Source},
    list::Snapshot,
    todotxt::{Line, one_line, trim},
};

/// A line to paste. An own line comes from lsty's own yank; the other
/// kind is foreign text, which becomes one task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteLine {
    /// A line lsty yanked.
    Own {
        /// The line.
        raw: Vec<u8>,
        /// The dependents that a delete of the line unlinked.
        relink: Vec<Relink>,
    },
    /// Foreign text: the whole of it becomes one task.
    Foreign(Vec<u8>),
}

/// Adds the lines as one block at `place`: an own line whose original is
/// gone is a move, any other line a copy. The lines pass the rules of the
/// text a person typed unless they are moves, and a dependency cycle
/// is warned about, not refused.
///
/// # Errors
///
/// A usage error when there are no lines, `invalid_value` for a copy
/// that cannot be made or a foreign text with no description, and
/// `no_task` or `wrong_state` for the anchor of `place`. Nothing is
/// written then.
pub fn paste(
    env: &Env<'_>,
    lines: &[PasteLine],
    place: &Place,
) -> Result<Outcome> {
    run_with(env, "paste", false, Rules::WarnCycles, |tx| {
        stage(tx, env, lines, place)
    })
}

/// What the paste itself has taken, and the pasted own lines that the todo
/// file already holds, to tell a copy from a move.
struct Holdings {
    ids: HashSet<Vec<u8>>,
    raws: HashSet<Vec<u8>>,
}

impl Holdings {
    fn of(tx: &Tx, lines: &[PasteLine]) -> Self {
        let wanted: HashSet<&[u8]> = lines
            .iter()
            .filter_map(|line| match line {
                PasteLine::Own { raw, .. } => Some(raw.as_slice()),
                PasteLine::Foreign(_) => None,
            })
            .collect();
        let raws = tx
            .snapshot()
            .todo()
            .lines
            .iter()
            .filter(|line| !line.blank && wanted.contains(line.raw()))
            .map(|line| line.raw().to_vec())
            .collect();
        Self {
            ids: HashSet::new(),
            raws,
        }
    }

    /// Whether the line, or the task it names, is held.
    fn has(&self, snap: &Snapshot, line: &Line) -> bool {
        match line.tags().id {
            Some(id) => {
                self.ids.contains(id)
                    || snap.tasks_with_id(id).next().is_some()
            }
            None => self.raws.contains(line.raw()),
        }
    }

    /// Notes that the line is now held.
    fn take(&mut self, line: &Line) {
        match line.tags().id {
            Some(id) => self.ids.insert(id.to_vec()),
            None => self.raws.insert(line.raw().to_vec()),
        };
    }
}

/// The `dep:` ids of `line` that the list's line with its id lacks, all of
/// them when the list has none. A copy of a line with no id is held as it
/// is, so it adds none.
fn added_deps(
    snap: &Snapshot,
    line: &Line,
    copy: bool,
) -> impl Iterator<Item = Vec<u8>> {
    let id = line.tags().id;
    let have = id
        .and_then(|id| snap.tasks_with_id(id).next())
        .map_or_else(Vec::new, |task| snap.line(task).tags().deps);
    let skip = copy && id.is_none();
    line.tags()
        .deps
        .into_iter()
        .filter(move |dep| !skip && !have.contains(dep))
        .map(<[u8]>::to_vec)
}

/// What staging the lines learns on the way.
struct Pasting<'a> {
    env: &'a Env<'a>,
    after: usize,
    held: Holdings,
    /// The ids no new task may get.
    taken: Taken,
    /// The `dep:` ids the own lines bring, to be found in the list.
    deps: Vec<Vec<u8>>,
    /// The own lines that went in as moves.
    moved: Vec<Moved<'a>>,
    /// The number of lines a foreign text was joined from, when several.
    joined: usize,
    warns: Vec<Vec<u8>>,
}

fn stage(
    tx: &mut Tx,
    env: &Env<'_>,
    lines: &[PasteLine],
    place: &Place,
) -> Result<()> {
    if lines.is_empty() {
        return Err(Error::new(Code::Usage, "nothing to paste"));
    }
    let mut p = Pasting {
        env,
        after: insert_point(tx, place)?,
        held: Holdings::of(tx, lines),
        taken: Taken::new(tx.edited_ids().into_iter().chain(own_ids(lines))),
        deps: Vec::new(),
        moved: Vec::new(),
        joined: 0,
        warns: Vec::new(),
    };
    let mut typed = Vec::new();
    for line in lines {
        let (raw, path) = p.prepare(tx, line)?;
        let at = tx.insert(Source::Todo, p.after, raw.clone(), path);
        tx.push_primary(at);
        if matches!(line, PasteLine::Foreign(_)) {
            typed.push((at, raw));
        }
    }
    for dep in &p.deps {
        tx.check_dep_target(dep)?;
    }
    tx.say(p.summary(lines.len()));
    for warning in p.warns {
        tx.say(warning);
    }
    for (at, raw) in typed {
        tx.say_repeats(&tx.row_name(at), &Line::parse([]), &raw);
    }
    relink(tx, &p.moved);
    Ok(())
}

/// The ids of the own lines, which no new task may take.
fn own_ids(lines: &[PasteLine]) -> impl Iterator<Item = Vec<u8>> {
    lines.iter().filter_map(|line| match line {
        PasteLine::Own { raw, .. } => {
            Line::parse(raw).tags().id.map(<[u8]>::to_vec)
        }
        PasteLine::Foreign(_) => None,
    })
}

impl<'a> Pasting<'a> {
    /// The text a line goes in as, and the rules it passes.
    fn prepare(
        &mut self,
        tx: &Tx,
        line: &'a PasteLine,
    ) -> Result<(Vec<u8>, Path)> {
        match line {
            PasteLine::Foreign(text) => {
                let raw = self.foreign(text)?;
                let raw = self.drawn(tx, raw)?;
                Ok((raw, Path::Text))
            }
            PasteLine::Own { raw, relink } => self.own(tx, raw, relink),
        }
    }

    /// An own line goes in as a copy when the list holds it, and as a
    /// move when it does not.
    fn own(
        &mut self,
        tx: &Tx,
        raw: &'a [u8],
        relink: &'a [Relink],
    ) -> Result<(Vec<u8>, Path)> {
        let parsed = Line::parse(raw);
        let copy = self.held.has(tx.snapshot(), &parsed);
        self.deps.extend(added_deps(tx.snapshot(), &parsed, copy));
        if copy {
            // A copy is lsty's own line: a text that is one stamp-like word
            // gets today's creation date in front and its id.
            let copied = Line::parse(self.copied(&parsed, &parsed));
            let id = self.taken.draw(tx.snapshot(), self.env.ids)?;
            let today = self.env.clock.today_stamp();
            let line = with_drawn_id(&copied, &id, today);
            return Ok((line.raw().to_vec(), Path::Action));
        }
        self.held.take(&parsed);
        self.moved.push(Moved {
            id: parsed.tags().id.unwrap_or_default().to_vec(),
            relink,
        });
        Ok((raw.to_vec(), Path::Action))
    }

    /// `raw` with a new id drawn for it.
    fn drawn(&mut self, tx: &Tx, raw: Vec<u8>) -> Result<Vec<u8>> {
        let line = Line::parse(raw);
        Ok(drawn_id(tx, self.env, &mut self.taken, &line)?.to_vec())
    }

    /// The line of foreign text: joined into one line, with the priority
    /// in capitals.
    fn foreign(&mut self, text: &[u8]) -> Result<Vec<u8>> {
        let (text, lines) = join_foreign(text);
        if lines > 1 {
            self.joined = lines;
        }
        let text = capital_priority(text);
        let raw = self.copied(&Line::parse(text), &Line::parse([]));
        if !Line::parse(&raw).has_text() {
            return Err(invalid_text("empty task", ""));
        }
        Ok(raw)
    }

    /// A new open task made from `line`, with the dates of its tags
    /// written out unless `held` has them already.
    fn copied(&mut self, line: &Line, held: &Line) -> Vec<u8> {
        let spawned = spawn(self.env, line);
        let today = self.env.clock.today();
        let (raw, warns) = soft_tags(spawned.raw(), held, today);
        self.warns.extend(warns);
        raw
    }

    fn summary(&self, n: usize) -> String {
        let head = format!("pasted {}", counted(n, "task"));
        let moved = counted(self.moved.len(), "task");
        if self.moved.len() == n {
            format!("moved {moved}")
        } else if !self.moved.is_empty() {
            format!("{head} ({moved} moved)")
        } else if self.joined > 0 {
            format!("{head} (joined from {} lines)", self.joined)
        } else {
            head
        }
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

/// The text with a priority of its own, `(b)`, written as `(B)`.
fn capital_priority(mut text: Vec<u8>) -> Vec<u8> {
    if let [b'(', letter, b')', b' ', ..] = text.as_mut_slice() {
        letter.make_ascii_uppercase();
    }
    text
}

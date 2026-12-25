//! What the moves between the todo file and the done file share: pairing
//! a moved line with the copy an interrupted move left behind, and
//! putting a line into the done file.

use std::{mem, sync::Arc};

use super::{
    reopen::kept,
    staged::{LineRef, Path},
    tx::{Tx, gone},
};
use crate::{
    errs::{Clause, File, Name, Nr, Result, Source},
    fsio,
    list::{Snapshot, Task, TaskId},
    todotxt::{Id, Kind, Line, is_claim_key, is_stamp},
};

/// The id that paired a staged line with the copy it went over, if it
/// went over one.
pub(super) type Over = Option<Vec<u8>>;

/// How a line is the one a move writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Fit {
    Whole,
    /// Whose claim each has set aside: a takeover gives a new one.
    ButClaims,
}

#[cfg(test)]
thread_local! {
    /// How many lines were compared token by token, so that a test can hold
    /// a line that only shares an id to less.
    pub(super) static COMPARED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

impl Fit {
    /// Whether the tokens `a`, the kind and text of each, are those of `b`,
    /// as this fit asks.
    pub(super) fn of<'a>(
        self,
        a: impl Iterator<Item = (Kind, &'a [u8])>,
        b: impl Iterator<Item = (Kind, &'a [u8])>,
    ) -> bool {
        #[cfg(test)]
        COMPARED.set(COMPARED.get() + 1);
        let (mut a, mut b) = (a.peekable(), b.peekable());
        loop {
            match (a.peek(), b.peek()) {
                (None, None) => return true,
                (Some(x), Some(y)) if x.1 == y.1 => {
                    a.next();
                    b.next();
                }
                _ if self == Self::Whole => return false,
                (Some(x), _) if is_claim(x) => drop(a.next()),
                (_, Some(y)) if is_claim(y) => drop(b.next()),
                _ => return false,
            }
        }
    }
}

/// The task a move looks for the other half of, its line, and the lines of
/// its id in each file, by their index in the list.
#[derive(Clone, Copy)]
pub(super) struct Sharers<'a> {
    pub(super) snap: &'a Snapshot,
    pub(super) task: &'a Task,
    pub(super) line: &'a Line,
    todo: &'a [usize],
    done: &'a [usize],
}

impl<'a> Sharers<'a> {
    /// Its lines in a file, and what is asked of them.
    pub(super) fn of(self, source: Source, ask: Ask<'a>) -> Lines<'a> {
        Lines {
            snap: self.snap,
            at: source.pick(self.todo, self.done),
            ask,
        }
    }
}

/// The lines of an id in one file, by their index in the list, and what is
/// asked of them.
#[derive(Clone, Copy)]
pub(super) struct Lines<'a> {
    snap: &'a Snapshot,
    at: &'a [usize],
    ask: Ask<'a>,
}

impl<'a> Lines<'a> {
    fn get(self, at: usize) -> Option<(&'a Task, &'a Line)> {
        self.snap.sharer(*self.at.get(at)?)
    }

    fn filed_by(self) -> FiledBy {
        let by = match self.ask {
            Ask::Bytes(_) => By::Bytes,
            Ask::Words(_) => By::Words,
            Ask::Fit(fit, ..) => By::Fit(fit),
        };
        (self.at.first().copied(), by)
    }
}

/// What the lines of an id in a file are filed by (see [`Ask`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum By {
    Bytes,
    Words,
    Fit(Fit),
}

/// The first line of an id in a file, and what its lines there are filed by.
pub(super) type FiledBy = (Option<usize>, By);

/// Which lines of an id are asked for: those with some bytes, those that may
/// be a copy of a line, or those that may have a fit with the line of a task.
#[derive(Clone, Copy)]
pub(super) enum Ask<'a> {
    Bytes(&'a [u8]),
    Words(&'a Line),
    Fit(Fit, &'a Task, &'a Line),
}

impl<'a> Ask<'a> {
    /// The same question of another line.
    fn by(self, (task, line): (&'a Task, &'a Line)) -> Self {
        match self {
            Self::Bytes(_) => Self::Bytes(line.raw()),
            Self::Words(_) => Self::Words(line),
            Self::Fit(fit, ..) => Self::Fit(fit, task, line),
        }
    }

    /// What tells most lines apart for little: the length and the first
    /// date, or the creation date, and the start where the claim counts.
    fn mark(self) -> u64 {
        match self {
            Self::Bytes(raw) => {
                let date = raw.get(5..).and_then(<[u8]>::first_chunk);
                let date = date.map_or(0, |b| u64::from_le_bytes(*b));
                date ^ raw.len() as u64
            }
            Self::Words(_) => 0,
            Self::Fit(fit, task, line) => {
                let day = add(0, line.created_day());
                let start = task.started().filter(|_| fit == Fit::Whole);
                start.map_or(day, |at| add(day, at.as_second().unsigned_abs()))
            }
        }
    }

    /// Whether the mark tells nothing: of the words of a line, and of a line
    /// that a reopen may have given its date, as its text needs one.
    fn unmarked(self) -> bool {
        let line = match self {
            Self::Bytes(_) => return false,
            Self::Words(_) => return true,
            Self::Fit(_, _, line) => line,
        };
        let word = kept(line).find(|t| !is_claim(t));
        word.is_some_and(|t| is_stamp(t.1))
    }

    /// Whether its line may have the fit: no takeover gave an open line that
    /// no claim started.
    fn may_fit(self) -> bool {
        let Self::Fit(Fit::ButClaims, task, line) = self else {
            return true;
        };
        task.source() == Source::Done
            || line.tokens().any(|t| t.is_tag(b"started"))
    }

    /// A hash of all that is compared of a line.
    fn hash(self) -> u64 {
        let (fit, line) = match self {
            Self::Bytes(raw) => return hash(0, raw),
            Self::Words(line) => return line.copy_words().fold(0, hash),
            Self::Fit(fit, _, line) => (fit, line),
        };
        let of = |to, t: (Kind, &[u8])| hash(to, t.1);
        let day = if self.unmarked() {
            0
        } else {
            line.created_day()
        };
        // A line may have the priority of the other as its first word.
        let head = line.restored_priority().map(|p| [b'(', p.letter(), b')']);
        let head = head.iter().fold(add(0, day), |to, head| hash(to, head));
        let words = kept(line).filter(|t| !is_claim(t)).fold(head, of);
        let claims = kept(line).filter(|t| fit == Fit::Whole && is_claim(t));
        claims.fold(words, of)
    }
}

/// The hash `to` with `word` added.
const fn add(to: u64, word: u64) -> u64 {
    (to.rotate_left(5) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// The hash `to` with `text` added.
fn hash(to: u64, text: &[u8]) -> u64 {
    // The last eight bytes, which the words before them may hold in part; a
    // shorter text in two halves that may overlap, or byte by byte.
    let end = if let Some(end) = text.last_chunk() {
        u64::from_le_bytes(*end)
    } else if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk())
    {
        u64::from(u32::from_le_bytes(*a)) << 32
            | u64::from(u32::from_le_bytes(*b))
    } else {
        text.iter().fold(0, |word, &b| word << 8 | u64::from(b))
    };
    let (words, _) = text.as_chunks();
    let words = words.iter().map(|word| u64::from_le_bytes(*word));
    add(words.fold(add(to, text.len() as u64), add), end)
}

/// The lines of an id in one file, filed when the command first asks which
/// of them answer: each later question reads only those that may.
#[derive(Debug, Default)]
pub(super) struct Filed {
    /// How many lines from the first are taken.
    gone: usize,
    /// How many lines were read in vain.
    vain: usize,
    /// Whether they are filed by their hash, and not by their mark.
    hashed: bool,
    runs: Vec<Run>,
    /// The first run of each row: the runs of one key are in one row, in the
    /// order of the file.
    rows: Vec<usize>,
    /// By the first run of a key: where the first line of it is that was not
    /// taken, once that was asked.
    free: Vec<Place>,
}

/// Lines of an id in one file that follow each other and have the same key:
/// where among the lines of the id there the first is, and how many.
#[derive(Debug)]
struct Run {
    key: u64,
    at: usize,
    len: usize,
    /// The next run in its row.
    next: usize,
}

/// How many lines of an id are read for each question, unfiled.
pub(super) const FEW: usize = 6;

impl Filed {
    /// Files the lines from the last on, so that each row is in the order of
    /// the file.
    fn file(&mut self, lines: Lines<'_>) {
        let ask = lines.ask;
        let many = lines.at.len().next_power_of_two();
        let mut rows = vec![usize::MAX; many];
        let mut runs: Vec<Run> = Vec::with_capacity(lines.at.len());
        for at in (0..lines.at.len()).rev() {
            let Some(line) = lines.get(at) else { continue };
            let key = if self.hashed {
                ask.by(line).hash()
            } else {
                ask.by(line).mark()
            };
            if let Some(run) = runs.last_mut().filter(|run| run.key == key) {
                (run.at, run.len) = (at, run.len + 1);
                continue;
            }
            let row = rows.get_mut(row(key, many));
            let next = row.map(|row| mem::replace(row, runs.len()));
            runs.push(Run {
                key,
                at,
                len: 1,
                next: next.unwrap_or(usize::MAX),
            });
        }
        self.free = vec![(0, 0); runs.len()];
        (self.runs, self.rows) = (runs, rows);
    }

    /// The key of the lines that may answer, and the first of them.
    fn first(&mut self, lines: Lines<'_>) -> (u64, Place) {
        let ask = lines.ask;
        // As many lines as there are were read in vain.
        let vain = self.vain > lines.at.len();
        let hash = self.hashed || vain || ask.unmarked();
        if self.runs.is_empty() || hash != self.hashed {
            self.hashed = hash;
            self.file(lines);
        }
        let key = if self.hashed { ask.hash() } else { ask.mark() };
        let row = self.rows.get(row(key, self.rows.len()));
        (key, self.with(key, row.map_or(usize::MAX, |&n| n)))
    }

    /// The first line with `key` from the run `n` of its row on.
    fn with(&self, key: u64, mut n: usize) -> Place {
        while let Some(run) = self.runs.get(n)
            && run.key != key
        {
            n = run.next;
        }
        (n, self.runs.get(n).map_or(0, |run| run.at))
    }

    /// The first two lines that `is` accepts.
    fn two(
        &mut self,
        lines: Lines<'_>,
        is: impl Fn(usize) -> bool,
    ) -> [Option<usize>; 2] {
        // Often the first lines are the ones: none is filed then.
        let few = if self.runs.is_empty() { FEW } else { 0 };
        let mut few = (0..few).filter(|&at| is(at));
        if let two @ [_, Some(_)] = [few.next(), few.next()] {
            return two;
        }
        let (key, mut place) = self.first(lines);
        let mut two = [None; 2];
        while place.0 < self.runs.len() && two[1].is_none() {
            if is(place.1) {
                two[usize::from(two[0].is_some())] = Some(place.1);
            } else {
                self.vain += 1;
            }
            place = self.after(key, place);
        }
        two
    }

    /// The first line that `is` accepts and that is not `taken`.
    fn free(
        &mut self,
        lines: Lines<'_>,
        is: impl Fn(usize) -> bool,
        taken: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        while taken(self.gone) {
            self.gone += 1;
        }
        if self.gone == lines.at.len() {
            return None;
        }
        // Often the first free line is the one: none is filed then.
        if is(self.gone) {
            return Some(self.gone);
        }
        let (key, first) = self.first(lines);
        let known = *self.free.get(first.0)?;
        let place = if known == (0, 0) { first } else { known };
        let mut place = self.untaken(key, place, &taken);
        *self.free.get_mut(first.0)? = place;
        while place.0 < self.runs.len() {
            if is(place.1) {
                return Some(place.1);
            }
            self.vain += 1;
            place = self.untaken(key, self.after(key, place), &taken);
        }
        None
    }

    /// The first line with `key` from `place` on that is not `taken`.
    fn untaken(
        &self,
        key: u64,
        mut place: Place,
        taken: impl Fn(usize) -> bool,
    ) -> Place {
        while place.0 < self.runs.len() && taken(place.1) {
            place = self.after(key, place);
        }
        place
    }

    /// The next line with `key`.
    fn after(&self, key: u64, (n, at): Place) -> Place {
        let run = self.runs.get(n);
        if run.is_some_and(|run| at + 1 < run.at + run.len) {
            return (n, at + 1);
        }
        self.with(key, run.map_or(n, |run| run.next))
    }
}

/// A run, and a line in it by where it is among the lines of the id.
type Place = (usize, usize);

/// The row of a key among as many `rows`, a power of two.
const fn row(key: u64, rows: usize) -> usize {
    (add(0, key) >> 32) as usize & (rows - 1)
}

/// Whether a token, its kind and text, is a claim tag.
fn is_claim(&(kind, text): &(Kind, &[u8])) -> bool {
    let key = text.split(|&b| b == b':').next();
    kind == Kind::Tag && key.is_some_and(is_claim_key)
}

impl Tx {
    /// The file of `source`, named without its folder.
    pub(super) fn file_of(&self, source: Source) -> File {
        fsio::file(source, self.snap.found().path(source))
    }

    /// The text of the `id:` on the line of a task (see `Snapshot::id_text`).
    pub(super) fn id_text(&self, id: TaskId) -> Option<Vec<u8>> {
        let task = self.snap.task(id)?;
        self.snap.id_text(task).map(<[u8]>::to_vec)
    }

    /// The other half of the task `id` in `source`, what a move that
    /// stopped between the files leaves, now taken, and the id that paired
    /// them: the `proven` one, the first free line that is the line as the
    /// move writes it, or else the only other copy of the task in the two
    /// files.
    /// A line without an id has no copy, and nor has a line that only
    /// shares the id. When yet another line has the id, `check_ids` looks
    /// for it in the file the move leaves.
    pub(super) fn copy_in(
        &mut self,
        source: Source,
        id: TaskId,
        proven: impl FnOnce(&mut Self, Sharers<'_>) -> Option<usize>,
    ) -> Option<(TaskId, Vec<u8>)> {
        let snap = Arc::clone(&self.snap);
        let task = snap.task(id).filter(|task| task.shares_id())?;
        let key = snap.id_text(task)?;
        let (todo, done) = snap.sharers(key);
        let lines = todo.len() + done.len();
        // With no line in `source`, no copy elsewhere is asked for.
        if source.pick(todo, done).is_empty() {
            self.crowded.extend((lines > 1).then_some(id));
            return None;
        }
        let line = snap.line(task);
        let all = Sharers {
            snap: &snap,
            task,
            line,
            todo,
            done,
        };
        let proven = (lines > 2).then(|| proven(self, all)).flatten();
        let proven = proven.and_then(|i| snap.sharer(i)).map(|(task, _)| task);
        let found = proven.or_else(|| {
            let is = |other: &Line| {
                !std::ptr::eq(other, line) && other.copy_of(line)
            };
            let two = |of| self.two_of(all.of(of, Ask::Words(line)), is);
            let files = [Source::Todo, Source::Done];
            let mut copies = files.into_iter().flat_map(two).flatten();
            let (only, more) = (copies.next()?, copies.next());
            let (only, _) = snap.sharer(only)?;
            let free = !self.paired.contains(&only.task_id());
            (more.is_none() && only.source() == source && free).then_some(only)
        });
        let found = found.map(Task::task_id);
        if let Some(copy) = found {
            self.paired.extend([id, copy]);
        }
        if lines > 1 + usize::from(found.is_some()) {
            self.crowded.push(id);
            self.crowded.extend(found);
        }
        Some((found?, key.to_vec()))
    }

    /// The first two of the lines that `is` accepts, all of which answer
    /// what is asked, by their index in the list.
    pub(super) fn two_of(
        &mut self,
        lines: Lines<'_>,
        is: impl Fn(&Line) -> bool,
    ) -> [Option<usize>; 2] {
        let is = |at| lines.get(at).is_some_and(|line| is(line.1));
        let two = if !lines.ask.may_fit() {
            [None; 2]
        } else if lines.at.len() <= FEW {
            let mut all = (0..lines.at.len()).filter(|&at| is(at));
            [all.next(), all.next()]
        } else {
            let filed = self.filed.entry(lines.filed_by()).or_default();
            filed.two(lines, is)
        };
        two.map(|at| lines.at.get(at?).copied())
    }

    /// The first of the lines that `is` accepts, all of which answer what is
    /// asked, and that no other line was paired with, by its index in the
    /// list.
    pub(super) fn free_of(
        &mut self,
        lines: Lines<'_>,
        is: impl Fn(&Line) -> bool,
    ) -> Option<usize> {
        let is = |at| lines.get(at).is_some_and(|line| is(line.1));
        let taken = |at| {
            lines.get(at).is_some_and(|line| {
                self.paired.contains(&line.0.task_id())
                    || !lines.ask.by(line).may_fit()
            })
        };
        let mut all = 0..lines.at.len();
        let at = if !lines.ask.may_fit() {
            None
        } else if all.len() <= FEW {
            all.find(|&at| !taken(at) && is(at))
        } else {
            let filed = self.filed.entry(lines.filed_by()).or_default();
            filed.free(lines, is, taken)
        };
        lines.at.get(at?).copied()
    }

    /// Makes `now` the line the operation is about in place of `old`.
    pub(super) fn retarget(&mut self, old: LineRef, now: LineRef) {
        match self.primary.iter().rposition(|p| p.line == old) {
            Some(at) => self.primary[at].line = now,
            None => self.push_primary(now),
        }
    }

    /// Says that a retry has finished what a crash left half done to the
    /// task now at `line`, with the `id:` that paired its copies: by that
    /// id when lsty may write it, else by the line the move wrote, which is
    /// what it says when the id does not find that task once the batch is
    /// written (see `place_names`).
    pub(super) fn say_interrupted(
        &mut self,
        line: LineRef,
        id: Vec<u8>,
    ) -> Result<()> {
        let mut at = self.written_name(line)?;
        if let Some(id) = Id::new(&id) {
            at.typed = ["id:", id.as_str()].concat();
        }
        self.note(Clause::FinishedMove(at, id));
        self.did_last();
        Ok(())
    }

    /// Stages `raw` as the line of the task `id` in `dest`: over the copy
    /// an interrupted move left, or else at the end of the file. The
    /// source line is blanked. Gives the new line and, when it went over a
    /// copy, the id that paired them: the caller notes that line with
    /// [`Tx::write_over`], once for all its moves.
    pub(super) fn send_to(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: impl Into<Arc<[u8]>>,
    ) -> Result<(LineRef, Over)> {
        let old = self.line_ref(id)?;
        let (line, over) = self.stage_in(dest, id, raw.into())?;
        self.retarget(old, line);
        Ok((line, over))
    }

    /// [`Tx::send_to`] without the retargeting.
    pub(super) fn stage_in(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: Arc<[u8]>,
    ) -> Result<(LineRef, Over)> {
        let half = self.copy_in(dest, id, |tx, all| {
            let mine = all.line.raw();
            let bytes = [Some(mine), Some(&*raw).filter(|raw| *raw != mine)];
            let first = bytes.into_iter().flatten().filter_map(|bytes| {
                let is = |line: &Line| line.raw() == bytes;
                tx.free_of(all.of(dest, Ask::Bytes(bytes)), is)
            });
            first.min()
        });
        let (line, over) = match half {
            Some((copy, key)) => {
                self.set(copy, &raw, Path::Action);
                (self.line_ref(copy)?, Some(key))
            }
            None => (self.append(dest, raw, Path::Action), None),
        };
        self.staged_as(id, line);
        Ok((line, over))
    }

    /// Adds `raw`, the line of the task `id`, at the end of `dest`, as the
    /// line the operation is about: for a task without another half there.
    pub(super) fn send_new(
        &mut self,
        dest: Source,
        id: TaskId,
        raw: Arc<[u8]>,
    ) -> Result<LineRef> {
        let old = self.line_ref(id)?;
        let line = self.append(dest, raw, Path::Action);
        self.staged_as(id, line);
        self.retarget(old, line);
        Ok(line)
    }

    /// Makes `line` where the task `id` is now, its own line blanked.
    #[inline]
    fn staged_as(&mut self, id: TaskId, line: LineRef) {
        if let Some(row) = self.file_mut(line.source).row_mut(line.index) {
            row.origin = Some(id);
        }
        self.blank(id);
        self.moved_to(id, line);
    }

    /// A staged line as a message names it: by the line it has in the
    /// file as it will be written.
    pub(super) fn written_name(&self, line: LineRef) -> Result<Name> {
        let at = self.file(line.source).position(line.index);
        Self::named_at(line, at)
    }

    /// The line `line` named as [`Tx::written_name`] does, from its
    /// position `at` in the file as it will be written.
    pub(super) fn named_at(line: LineRef, at: Option<usize>) -> Result<Name> {
        let nr = at.and_then(Nr::from_index).ok_or_else(gone)?;
        let typed = line.source.numbered(nr);
        let name = Name::staged(typed, line.source, None);
        Ok(name.written(nr, line))
    }
}

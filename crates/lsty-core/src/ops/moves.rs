//! What the moves between the todo file and the done file share: pairing
//! a moved line with the copy an interrupted move left behind, and
//! putting a line into the done file.

use std::{
    borrow::Cow,
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    iter::successors,
    mem,
    ops::Range,
    sync::Arc,
};

use super::{
    idrules::leaves_twin,
    reopen::kept,
    restore::half_of,
    staged::{LineRef, Path},
    tx::{Tx, gone},
};
use crate::{
    errs::{Clause, File, Name, Nr, Result, Source},
    fsio,
    list::{Reach, Snapshot, State, Task, TaskId, TaskSet},
    todotxt::{
        Day, Id, Kind, Line, Priority, day_of, is_claim_key, is_stamp,
        needs_date,
    },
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
    pub(super) static COMPARED: Cell<usize> =
        const { Cell::new(0) };
    /// How many texts were hashed to file lines or look them up.
    pub(super) static HASHED: Cell<usize> =
        const { Cell::new(0) };
    /// How many lines were asked while none was filed.
    pub(super) static UNFILED: Cell<usize> =
        const { Cell::new(0) };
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

    /// The texts it compares of some tokens, each its kind and text.
    fn texts<'a>(
        self,
        tokens: impl Iterator<Item = (Kind, &'a [u8])>,
    ) -> impl Iterator<Item = &'a [u8]> {
        let compared = move |t: &_| self == Self::Whole || !is_claim(t);
        tokens.filter(compared).map(|t| t.1)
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
    /// The `task` of `snap` and the lines with its id, `key`.
    fn new(snap: &'a Snapshot, task: &'a Task, key: &[u8]) -> Self {
        let (todo, done) = snap.sharers(key);
        Self {
            snap,
            task,
            line: snap.line(task),
            todo,
            done,
        }
    }

    /// The file the other half of the task is in: the one its line is sent
    /// `to`, or for a move back the other one.
    fn there(self, to: Option<Sent<'_>>) -> Source {
        let back = || self.task.source().pick(Source::Done, Source::Todo);
        to.map_or_else(back, |sent| sent.dest)
    }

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
        #[cfg(test)]
        crate::list::LOOKED.set(crate::list::LOOKED.get() + 1);
        self.snap.sharer(*self.at.get(at)?)
    }

    fn filed_by(self) -> FiledBy {
        let by = match self.ask {
            Ask::Bytes(_) => By::Bytes,
            Ask::Words(..) => By::Words,
            Ask::Fit(fit, _, line) if any_day(line) => By::AnyDay(fit),
            Ask::Fit(fit, ..) => By::Fit(fit),
        };
        (self.at.first().map_or(0, |at| *at), by)
    }
}

/// Whether the open `line` may be one that a reopen gave its creation date:
/// it has none, or its text needs one in front.
fn of_any_day(line: &Line) -> bool {
    line.created_day() == 0 || needs_date(&line.parts())
}

/// Whether reopening the done `line` may have given it its creation date, as
/// its text needs one in front.
fn any_day(line: &Line) -> bool {
    let mut words = kept(line).filter(|t| !is_claim(t));
    line.created_day() == 0 && words.next().is_some_and(|t| is_stamp(t.1))
}

/// What the lines of an id in a file are filed by (see [`Ask`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum By {
    Bytes,
    Words,
    Fit(Fit),
    /// A fit with a line that a reopen may have given its creation date: the
    /// open lines it may have, whatever their date.
    AnyDay(Fit),
}

/// The first line of an id in a file, and what its lines there are filed by.
pub(super) type FiledBy = (usize, By);

/// Which lines of an id are asked for: those with some bytes, those that may
/// be a copy of a line, or those that may have a fit with the line of a task.
#[derive(Clone, Copy)]
pub(super) enum Ask<'a> {
    Bytes(&'a [u8]),
    /// A record of another day than the one given is no copy.
    Words(&'a Line, Option<Day>),
    Fit(Fit, &'a Task, &'a Line),
}

impl Ask<'_> {
    /// Whether `other` may have the fit: no takeover gave a line that no claim
    /// started, and one with the same bytes has the whole fit.
    fn may_fit(self, other: &Line) -> bool {
        !matches!(self, Self::Fit(Fit::ButClaims, ..))
            || other.tokens().any(|t| t.is_tag(b"started"))
    }

    /// Whether `other` may answer, by its day alone.
    fn of_day(self, other: &Line) -> bool {
        !matches!(self, Self::Words(_, day) if other.of_other_day(day))
    }
}

/// The priority that `word` is written as.
fn priority_of(word: &[u8]) -> Option<Priority> {
    match word {
        [b'(', letter, b')'] => Priority::new(*letter),
        _ => None,
    }
}

/// A hash of some texts and, when the first is written as a priority, that
/// and the hash of those after it.
type Hashes = (u64, Option<(Priority, u64)>);

fn hashes<'a>(mut texts: impl Iterator<Item = &'a [u8]>) -> Hashes {
    let Some(first) = texts.next() else {
        return (0, None);
    };
    let all = hash(0, first);
    let Some(word) = priority_of(first) else {
        return (texts.fold(all, hash), None);
    };
    let both = |(all, rest), text| (hash(all, text), hash(rest, text));
    let (all, rest) = texts.fold((all, 0), both);
    (all, Some((word, rest)))
}

/// What tells most open lines apart for little: the day `task` was created,
/// and its start where the claim counts.
fn mark(fit: Fit, task: &Task, day: u64) -> u64 {
    let start = task.started().filter(|_| fit == Fit::Whole);
    let day = add(0, day);
    start.map_or(day, |at| add(day, at.as_second().unsigned_abs()))
}

/// The key of the open lines with a hash of their `texts`, a day and a
/// priority.
fn open_key(texts: u64, day: u64, priority: Option<Priority>) -> u64 {
    add(add(texts, day), priority.map_or(0, |p| p.letter().into()))
}

/// The hash `to` with `word` added.
const fn add(to: u64, word: u64) -> u64 {
    (to.rotate_left(5) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// The hash `to` with `text` added.
fn hash(to: u64, text: &[u8]) -> u64 {
    #[cfg(test)]
    HASHED.set(HASHED.get() + 1);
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
#[derive(Debug)]
pub(super) struct Filed {
    by: By,
    /// How many lines from the first are taken.
    gone: usize,
    /// How many lines were read in vain.
    vain: usize,
    /// Whether they are filed by a hash of all that is compared of them, and
    /// not by what tells most lines apart for little.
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
    fn new(&(_, by): &FiledBy) -> Self {
        Self {
            by,
            gone: 0,
            vain: 0,
            hashed: matches!(by, By::AnyDay(_)),
            runs: Vec::new(),
            rows: Vec::new(),
            free: Vec::new(),
        }
    }

    /// The key of the lines with the bytes `raw`: the length and the first
    /// date, or their hash.
    fn bytes(&self, raw: &[u8]) -> u64 {
        if self.hashed {
            return hash(0, raw);
        }
        let date = raw.get(4..).and_then(<[u8]>::first_chunk);
        let date = date.map_or(0, |b| u64::from_le_bytes(*b));
        date ^ raw.len() as u64
    }

    /// The key a line is filed by. No reopen gave a done line: that answers
    /// by its bytes, and so does one that gets no date from a reopen, where
    /// that is asked for.
    fn key(&self, (task, line): (&Task, &Line)) -> u64 {
        let day = line.created_day();
        let (fit, day) = match self.by {
            By::Words => return line.words().fold(0, hash),
            By::Fit(fit) if !line.is_done() => (fit, day),
            By::AnyDay(fit) if !line.is_done() && of_any_day(line) => {
                (fit, u64::from(day != 0))
            }
            By::Bytes | By::Fit(_) | By::AnyDay(_) => {
                return self.bytes(line.raw());
            }
        };
        if !self.hashed {
            return mark(fit, task, day);
        }
        let texts = fit.texts(line.texts()).fold(0, hash);
        open_key(texts, day, line.priority())
    }

    /// The keys of the lines that may answer. A first word `(B)` may be the
    /// priority of the other line.
    fn keys(&self, ask: Ask<'_>) -> [Option<u64>; 4] {
        let (fit, task, line) = match ask {
            Ask::Bytes(raw) => {
                return [Some(self.bytes(raw)), None, None, None];
            }
            Ask::Words(line, _) => {
                let (all, rest) = hashes(line.words());
                let other = match line.priority() {
                    Some(p) => {
                        let word = hash(0, &[b'(', p.letter(), b')']);
                        Some(line.words().fold(word, hash))
                    }
                    None => rest.map(|(_, rest)| rest),
                };
                return [Some(all), other, None, None];
            }
            Ask::Fit(fit, task, line) => (fit, task, line),
        };
        let bytes = Some(self.bytes(line.raw()));
        let day = line.created_day();
        if !self.hashed {
            return [bytes, Some(mark(fit, task, day)), None, None];
        }
        let (own, (texts, rest)) =
            (line.restored_priority(), hashes(fit.texts(kept(line))));
        let of_day = |day| Some(open_key(texts, day, own));
        if !matches!(self.by, By::AnyDay(_)) {
            return [bytes, of_day(day), None, None];
        }
        let word = rest.filter(|_| own.is_none());
        let word = word.map(|(p, rest)| open_key(rest, 0, Some(p)));
        [bytes, of_day(0), of_day(1), word]
    }

    /// Files the lines from the last on, so that each row is in the order of
    /// the file.
    fn file(&mut self, lines: Lines<'_>) {
        let many = lines.at.len().next_power_of_two();
        let mut rows = vec![usize::MAX; many];
        let mut runs: Vec<Run> = Vec::with_capacity(lines.at.len());
        for at in (0..lines.at.len()).rev() {
            let Some(line) = lines.get(at) else { continue };
            let key = self.key(line);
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

    /// Files the lines, or files them again by their hash, once as many as
    /// there are were read in vain.
    fn ready(&mut self, lines: Lines<'_>) {
        let hash = self.hashed || self.vain > lines.at.len();
        if self.runs.is_empty() || hash != self.hashed {
            self.hashed = hash;
            self.file(lines);
        }
    }

    /// The first line with `key`.
    fn first(&self, key: u64) -> Place {
        let row = self.rows.get(row(key, self.rows.len()));
        self.with(key, row.map_or(usize::MAX, |&n| n))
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

    /// The first two lines that `is` accepts when none need be filed for
    /// them: they are among the first few lines of the day, or it has no
    /// more. That is asked till the lines were passed over for three
    /// questions.
    fn unfiled(
        &mut self,
        lines: Lines<'_>,
        is: &impl Fn(usize) -> bool,
    ) -> Option<[Option<usize>; 2]> {
        let all = lines.at.len();
        if !self.runs.is_empty() || self.vain > 2 * all {
            return None;
        }
        let of_day = |line: (_, &Line)| lines.ask.of_day(line.1);
        let mut few = (0..all).filter(|&at| lines.get(at).is_some_and(of_day));
        let asked = |&at: &usize| {
            #[cfg(test)]
            UNFILED.set(UNFILED.get() + 1);
            is(at)
        };
        let mut first = few.by_ref().take(FEW).filter(asked);
        let two = [first.next(), first.next()];
        let next = two[1].or_else(|| few.next());
        self.vain += next.map_or(all, |at| at.saturating_sub(FEW));
        (next == two[1]).then_some(two)
    }

    /// The first two lines that `is` accepts.
    fn two(
        &mut self,
        lines: Lines<'_>,
        is: impl Fn(usize) -> bool,
    ) -> [Option<usize>; 2] {
        if let Some(two) = self.unfiled(lines, &is) {
            return two;
        }
        self.ready(lines);
        let mut two = [None, None];
        for key in self.keys(lines.ask).into_iter().flatten() {
            two = self.two_by(key, two[0], &is);
            if two[1].is_some() {
                break;
            }
        }
        two
    }

    /// The line `one`, if any, and those with `key` that `is` accepts: the
    /// first two of them.
    fn two_by(
        &self,
        key: u64,
        mut one: Option<usize>,
        is: impl Fn(usize) -> bool,
    ) -> [Option<usize>; 2] {
        let mut place = self.first(key);
        while place.0 < self.runs.len() {
            let found = is(place.1).then_some(place.1);
            if one.is_some() && found.is_some() {
                return [one, found];
            }
            one = one.or(found);
            place = self.after(key, place);
        }
        [one, None]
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
        self.ready(lines);
        let keys = self.keys(lines.ask).into_iter().flatten();
        keys.filter_map(|key| self.free_by(key, &is, &taken)).min()
    }

    /// The first line with `key` that `is` accepts and that is not `taken`.
    fn free_by(
        &mut self,
        key: u64,
        is: impl Fn(usize) -> bool,
        taken: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let first = self.first(key);
        let known = *self.free.get(first.0)?;
        let place = if known == (0, 0) { first } else { known };
        let mut place = self.untaken(key, place, &taken);
        *self.free.get_mut(first.0)? = place;
        while place.0 < self.runs.len() {
            if !taken(place.1) && is(place.1) {
                return Some(place.1);
            }
            self.vain += 1;
            place = self.after(key, place);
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

/// What a move writes: the line of the task in the file it goes to.
#[derive(Clone, Copy)]
pub(super) struct Sent<'a> {
    dest: Source,
    raw: &'a Arc<[u8]>,
}

impl Sent<'_> {
    /// The first free line of the file it goes to that holds the bytes of the
    /// task or those it writes.
    fn proven(self, halves: &mut Halves, all: Sharers<'_>) -> Option<usize> {
        let mine = all.line.raw();
        let bytes = [Some(mine), Some(&**self.raw).filter(|raw| *raw != mine)];
        let first = bytes.into_iter().flatten().filter_map(|bytes| {
            let is = |line: &Line| line.raw() == bytes;
            halves.free_of(all.of(self.dest, Ask::Bytes(bytes)), is)
        });
        first.min()
    }
}

/// Whether a move of `task`, back without `to`, may find its other half: of
/// an open task of the todo file it finds none, as nothing tells a done line
/// of its words from a record of an earlier day.
fn may_have_half(task: &Task, to: Option<Sent<'_>>) -> bool {
    to.is_some() || task.state() == State::Done
}

/// What pairs the lines of an id, each with the other half of its move.
#[derive(Debug, Default)]
pub(super) struct Halves {
    /// Both lines of each pair: a task and the copy of it in the other
    /// file. Neither can be paired again.
    pub(super) paired: TaskSet,
    /// The lines of each id that many lines of a file share, filed by what
    /// was asked of them, while the plan pairs lines.
    pub(super) filed: HashMap<FiledBy, Filed>,
}

impl Halves {
    /// The other half of `task`, which shares its id, as a move back finds
    /// it when no line is paired yet.
    pub(super) fn back<'a>(
        &mut self,
        snap: &'a Snapshot,
        task: &'a Task,
    ) -> Option<&'a Task> {
        if !may_have_half(task, None) {
            return None;
        }
        let all = Sharers::new(snap, task, snap.id_text(task)?);
        self.find(all, None, half_of)
    }

    /// Pairs the task with its other half (see [`Tx::copy_in`]): the half,
    /// and when more lines have the id, whether the half is its very bytes.
    pub(super) fn take<'a>(
        &mut self,
        all: Sharers<'a>,
        to: Option<Sent<'_>>,
        proven: impl FnOnce(&mut Self, Sharers<'_>) -> Option<usize>,
    ) -> (Option<&'a Task>, Option<bool>) {
        let source = all.there(to);
        let lines = all.todo.len() + all.done.len();
        // With no line in `source`, no copy elsewhere is asked for.
        if source.pick(all.todo, all.done).is_empty() {
            return (None, (lines > 1).then_some(false));
        }
        let found = self.find(all, to, proven);
        let copy = found.map(Task::task_id);
        let tasks = all.snap.tasks().len();
        self.paired.pair(all.task.task_id(), copy, tasks);
        let crowded = (lines > 1 + usize::from(copy.is_some())).then(|| {
            // The identical half of a move back may be no twin.
            let same =
                |copy: &Task| all.snap.line(copy).raw() == all.line.raw();
            to.is_none() && found.is_some_and(same)
        });
        (found, crowded)
    }

    /// The half of `task`, which shares its id, that a move of it to the done
    /// file, which writes `raw`, goes over when no line is paired yet.
    pub(super) fn ahead<'a>(
        &mut self,
        snap: &'a Snapshot,
        task: &'a Task,
        raw: &Arc<[u8]>,
    ) -> Option<&'a Task> {
        let all = Sharers::new(snap, task, snap.id_text(task)?);
        let dest = Source::Done;
        let sent = Sent { dest, raw };
        self.find(all, Some(sent), |halves, all| sent.proven(halves, all))
    }

    /// The other half of the task (see [`Tx::copy_in`]).
    fn find<'a>(
        &mut self,
        all: Sharers<'a>,
        to: Option<Sent<'_>>,
        proven: impl FnOnce(&mut Self, Sharers<'_>) -> Option<usize>,
    ) -> Option<&'a Task> {
        let many = all.todo.len() + all.done.len() > 2;
        let proven = many.then(|| proven(self, all)).flatten();
        let proven = proven.and_then(|i| all.snap.sharer(i));
        proven.map(|(task, _)| task).or_else(|| {
            let source = all.there(to);
            let day = all.line.day();
            let day = day.or_else(|| to.map(|sent| day_of(sent.raw)));
            self.only_copy(all, source, day)
        })
    }

    /// The only other copy of the task in the two files, when it is a free
    /// line of `source`. A line there that was done on another day than
    /// `day` is a record of its own; in the other file it counts, as the
    /// half stays unproven.
    fn only_copy<'a>(
        &mut self,
        all: Sharers<'a>,
        source: Source,
        day: Option<Day>,
    ) -> Option<&'a Task> {
        let line = all.line;
        let two = |of| {
            let day = day.filter(|_| of == source);
            let is = |other: &Line| {
                !std::ptr::eq(other, line) && other.copy_of(line)
            };
            self.two_of(all.of(of, Ask::Words(line, day)), is)
        };
        // Two copies in the other file spare the records of `source`.
        let files = [source.pick(Source::Done, Source::Todo), source];
        let mut copies = files.into_iter().flat_map(two).flatten();
        let (only, more) = (copies.next()?, copies.next());
        let (only, _) = all.snap.sharer(only)?;
        let free = !self.paired.contains(only.task_id());
        (more.is_none() && only.source() == source && free).then_some(only)
    }

    /// The first two of the lines that `is` accepts, all of which answer
    /// what is asked, by their index in the list.
    fn two_of(
        &mut self,
        lines: Lines<'_>,
        is: impl Fn(&Line) -> bool,
    ) -> [Option<usize>; 2] {
        let is = |at| {
            let line = lines.get(at).map(|line| line.1);
            line.is_some_and(|line| lines.ask.of_day(line) && is(line))
        };
        let two = if lines.at.len() <= FEW {
            let mut all = (0..lines.at.len()).filter(|&at| is(at));
            [all.next(), all.next()]
        } else {
            let filed = self.filed.entry(lines.filed_by());
            let filed = filed.or_insert_with_key(Filed::new);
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
                self.paired.contains(line.0.task_id())
                    || !lines.ask.may_fit(line.1)
            })
        };
        let mut all = 0..lines.at.len();
        let at = if all.len() <= FEW {
            all.find(|&at| !taken(at) && is(at))
        } else {
            let filed = self.filed.entry(lines.filed_by());
            let filed = filed.or_insert_with_key(Filed::new);
            filed.free(lines, is, taken)
        };
        lines.at.get(at?).copied()
    }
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

    /// The other half of the task `id`, what a move that stopped between
    /// the files leaves, now taken, and the id that paired them: the
    /// `proven` one, the first free line that is the line as the move
    /// writes it, or else the only other copy of the task in the two
    /// files. A line of the file it goes `to` that was done on another day
    /// than the move's is no copy. Without `to` it is a move back, and the
    /// half is in the other file (see [`may_have_half`]).
    /// A line without an id has no copy, and nor has a line that only
    /// shares the id. When yet another line has the id, `check_ids` looks
    /// for it in the file the move leaves.
    pub(super) fn copy_in(
        &mut self,
        id: TaskId,
        to: Option<Sent<'_>>,
        proven: impl FnOnce(&mut Halves, Sharers<'_>) -> Option<usize>,
    ) -> Option<(TaskId, Vec<u8>)> {
        // Asked before the list is held, as most lines share no id.
        let shares = self.snap.task(id)?.shares_id();
        if !shares || !may_have_half(self.snap.task(id)?, to) {
            return None;
        }
        let snap = Arc::clone(&self.snap);
        let task = snap.task(id)?;
        let key = snap.id_text(task)?;
        let all = Sharers::new(&snap, task, key);
        let (found, crowded) = self.halves.take(all, to, proven);
        let copy = found.map(Task::task_id);
        if let Some(half) = crowded {
            self.crowded.push((id, half));
            self.crowded.extend(copy.map(|copy| (copy, half)));
        }
        Some((copy?, key.to_vec()))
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
        let typed = Id::new(&id).map(|id| ["id:", id.as_str()].concat());
        let pos = self.file(line.source).position(line.index);
        let at = Self::named_at(line, pos, typed)?;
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
        let sent = Sent { dest, raw: &raw };
        let half = self
            .copy_in(id, Some(sent), |halves, all| sent.proven(halves, all));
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
        Self::named_at(line, at, None)
    }

    /// The line `line` named as [`Tx::written_name`] does, from its
    /// position `at` in the file as it will be written, typed as `typed`
    /// or else by that line.
    pub(super) fn named_at(
        line: LineRef,
        at: Option<usize>,
        typed: Option<String>,
    ) -> Result<Name> {
        let nr = at.and_then(Nr::from_index).ok_or_else(gone)?;
        let typed = typed.unwrap_or_else(|| line.source.numbered(nr));
        let name = Name::staged(typed, line.source, None);
        Ok(name.written(nr, line))
    }
}

/// Whether a line with the id of `task` stays in the file that a call moving
/// tasks to `dest` takes it out of, which refuses the call, when the lines
/// that `leaves` is true of, `task` one of them, leave with it. Asked of each
/// task of the call: one `Some(true)` refuses it. A `Some(false)` clears no
/// other task, as the last line of an id that leaves answers for all. `keeps`
/// is one for them all.
///
/// A task in `dest` already moves the half an interrupted move left in the
/// other file. `None` where several of an id may each take one: only the
/// call tells which stay.
#[inline]
pub fn held_back(
    (snap, keeps): (&Snapshot, &Keeps),
    task: &Task,
    dest: Source,
    leaves: impl Fn(&Task) -> bool,
) -> Option<bool> {
    let mut later = successors(snap.next_twin(task), |t| snap.next_twin(t))
        .take_while(|t| t.task_id() > task.task_id());
    if later.any(&leaves) {
        return Some(false);
    }
    if task.source() == dest {
        return held_across((snap, keeps), task, leaves);
    }
    if snap.ring(task, false).all(&leaves) {
        return Some(false);
    }
    left_beside((snap, keeps), task, leaves)
}

/// [`held_back`] of a task in `dest` already, by the file that holds its
/// half.
#[inline]
fn held_across(
    (snap, keeps): (&Snapshot, &Keeps),
    task: &Task,
    leaves: impl Fn(&Task) -> bool,
) -> Option<bool> {
    if snap.ring(task, true).all(&leaves) {
        return Some(false);
    }
    if snap.ring(task, false).any(|t| t != task && leaves(t)) {
        return None;
    }
    // no half is a record of another day
    let day = snap.line(task).day();
    let near = |t: &Task| !leaves(t) && !snap.line(t).of_other_day(day);
    let near = snap.ring(task, true).any(near);
    Some(near && half_held((snap, keeps), task, leaves))
}

/// [`held_back`] of the last to leave where a twin stays: not by records of
/// other days, when each line that leaves has its half beside them, nor by the
/// half of a task of the call.
#[cold]
#[inline(never)]
fn left_beside(
    (snap, keeps): (&Snapshot, &Keeps),
    task: &Task,
    leaves: impl Fn(&Task) -> bool,
) -> Option<bool> {
    let mut leaving = snap.ring(task, false).filter(|line| leaves(line));
    let more = leaving.clone().nth(1).is_some();
    let whole = |line| keeps.is_whole(snap, line, more);
    if leaving.all(whole) {
        return Some(false);
    }
    let mut there = snap.ring(task, true).filter(|line| leaves(line));
    match (there.next(), there.next()) {
        (None, _) => Some(true),
        (Some(other), None) => {
            let half = keeps.back(snap, other);
            let stays = |line: &Task| !leaves(line) && Some(line) != half;
            Some(snap.ring(task, false).any(stays))
        }
        (Some(_), Some(_)) => None,
    }
}

/// Whether the half of `task` leaves the other file and a line stays there.
#[cold]
#[inline(never)]
fn half_held(
    (snap, keeps): (&Snapshot, &Keeps),
    task: &Task,
    leaves: impl Fn(&Task) -> bool,
) -> bool {
    let half = keeps.back(snap, task);
    let stays = |line: &Task| !leaves(line) && Some(line) != half;
    half.is_some()
        && snap.ring(task, true).any(stays)
        && !keeps.is_whole(snap, task, false)
}

/// What the hints of a command may read of the lines that share an id, to
/// tell what a reopening leaves. Pairing a line reads it and every line of
/// its id, word by word: each of the two takes its [`weight`] of the room
/// and the pair [`LINE`] more. The first reopening that does not fit closes
/// it for the command. Past it nothing is told: a hint is then to reopen the
/// refused line alone, which may be refused too.
const ROOM: usize = 1024;

/// What a pair of lines read takes of the [`ROOM`] beside their weights.
const LINE: usize = 16;

/// What reading a line takes of the [`ROOM`]: its tokens, as words are
/// compared one by one, and a little for its bytes.
fn weight(line: &Line) -> usize {
    line.tokens().len() + line.raw().len() / 64
}

/// What reopening the lines of a call leaves in the done file.
#[derive(Clone, Copy, Debug)]
pub(super) enum Reopened<'s> {
    /// Nothing that refuses it.
    Runs,
    /// A line with the id of one that left: the first of them.
    Twin(&'s Task),
    /// The ids of the call are on more lines than the room has left.
    NotKnown,
}

impl Keeps {
    /// The lines with the id of `task`, and what judging it takes of the
    /// room: a pair with each of them. `None` when that is more than it has
    /// left past `held`.
    fn price<'s>(
        &self,
        snap: &'s Snapshot,
        task: &'s Task,
        held: usize,
    ) -> Option<(Sharers<'s>, usize)> {
        let all = Sharers::new(snap, task, snap.id_text(task)?);
        let left = ROOM.checked_sub(self.read.get() + held)?;
        let own = LINE + weight(all.line);
        let mut sum = 0;
        for &i in all.todo.iter().chain(all.done) {
            let (_, line) = snap.sharer(i)?;
            sum += own + weight(line);
            if sum > left {
                return None;
            }
        }
        Some((all, sum))
    }

    /// What judging `task` alone takes of the room, to hold back for it while
    /// its call is judged: nothing when the room has not that much left.
    pub(super) fn held_for(&self, snap: &Snapshot, task: &Task) -> usize {
        self.price(snap, task, 0).map_or(0, |(_, price)| price)
    }

    /// Whether the room is closed: no line is priced for a hint any more.
    #[inline]
    pub(super) fn is_spent(&self) -> bool {
        self.read.get() == ROOM
    }
}

/// Whether reopening `task` may leave a line with its id in the done file:
/// only where two lines or more there have it, as only a line that leaves a
/// file leaves another in it.
#[inline]
pub(super) fn may_leave_twin(snap: &Snapshot, task: &Task) -> bool {
    match task.source() {
        Source::Done => task.id_beside(),
        Source::Todo => {
            snap.ring(task, true).next().is_some_and(Task::id_beside)
        }
    }
}

/// What reopening the tasks of `call`, one after the other, leaves in the
/// done file (see [`leaves_twin`]): asked as the reopening asks it, by the
/// pairing it pairs with, within what the room of `keeps` has left past
/// `held`.
#[cold]
#[inline(never)]
pub(super) fn reopens<'s>(
    (snap, keeps): (&'s Snapshot, &Keeps),
    call: impl Iterator<Item = &'s Task>,
    held: usize,
) -> Reopened<'s> {
    let all = snap.tasks().len();
    let mut halves = Halves::default();
    let mut called = TaskSet::default();
    let mut moved = Vec::new();
    for task in call.filter(|task| may_leave_twin(snap, task)) {
        let id = task.task_id();
        // once a task, and the half it was paired with is the same task
        let again = !called.insert(id, all) || halves.paired.contains(id);
        if again || !may_have_half(task, None) {
            continue;
        }
        let Some((sharers, price)) = keeps.price(snap, task, held) else {
            keeps.read.set(ROOM - held);
            return Reopened::NotKnown;
        };
        keeps.read.set(keeps.read.get() + price);
        let (copy, crowded) = halves.take(sharers, None, half_of);
        let pair = [Some(task), copy].into_iter().flatten();
        moved.extend(pair.filter_map(|task| Some((task, crowded?))));
    }
    let left = |task: &Task| {
        let id = task.task_id();
        task.source() == Source::Done
            && (called.contains(id) || halves.paired.contains(id))
    };
    let twins = leaves_twin((snap, keeps), moved, left);
    let first = twins.and_then(|(_, _, others)| others.first().copied());
    first.map_or(Reopened::Runs, Reopened::Twin)
}

/// Which lines are the halves of a stopped move that is whole, as one command
/// asks it: of the lines of an id for the first who ask, of every line at
/// once when more do. And what finds the half of each: none is ever paired.
#[derive(Debug, Default)]
pub struct Keeps {
    walked: Cell<usize>,
    whole: OnceCell<TaskSet>,
    /// What its hints have read of the [`ROOM`].
    read: Cell<usize>,
    halves: RefCell<Option<Halves>>,
    /// What its hints may still walk to tell whether a new id closes a loop.
    pub(super) reach: Reach,
}

impl Keeps {
    /// The other half of `task`, as [`Halves::back`] finds it.
    pub(super) fn back<'a>(
        &self,
        snap: &'a Snapshot,
        task: &'a Task,
    ) -> Option<&'a Task> {
        let mut halves = self.halves.borrow_mut();
        halves.get_or_insert_default().back(snap, task)
    }

    /// Whether another line with the id of `task` keeps `task` in the done
    /// file: none does when a line of the todo file is its whole half, as
    /// reopening it finishes their move, whatever stays.
    pub(super) fn held(&self, snap: &Snapshot, task: &Task) -> bool {
        task.source() == Source::Done
            && task.id_beside()
            && !(task.id_across() && self.is_whole(snap, task, false))
    }

    /// Whether a line of the other file holds the very bytes of `task`, one
    /// of three lines or more with its id, and every other is a record of
    /// another day than these two (see [`Line::of_other_day`]): no twin. When
    /// `more` of the id are asked next, only its first lines are walked: they
    /// tell of an id whose records are of one day.
    pub(super) fn is_whole(
        &self,
        snap: &Snapshot,
        task: &Task,
        more: bool,
    ) -> bool {
        if let Some(whole) = self.whole.get() {
            return whole.contains(task.task_id());
        }
        let lines = snap.id_text(task).map(|id| snap.with_id(id));
        let lines = lines.unwrap_or_default();
        let (before, most) = (self.walked.get(), snap.tasks().len() / 8);
        let room = match before > most {
            true => 0,
            false if more => lines.len().min(3),
            false => lines.len(),
        };
        let day = snap.line(task).day();
        let mut left = lines.iter().take(room);
        let of_day = left.by_ref().filter_map(|&i| snap.sharer(i));
        let mut of_day = of_day.filter(|(_, line)| !line.of_other_day(day));
        let two = of_day.next().zip(of_day.next());
        let third = of_day.next().is_some();
        self.walked.set(before + room - left.len());
        if !third && room < lines.len() {
            let whole = self.whole.get_or_init(|| whole_moves(snap));
            return whole.contains(task.task_id());
        }
        !third && two.is_some_and(|(a, b)| is_move([a, b]))
    }
}

/// Both lines of each whole move (see [`Keeps::is_whole`]).
fn whole_moves(snap: &Snapshot) -> TaskSet {
    // a file is in the order of its days as a rule
    let as_it_is = whole_by_day(snap, |at| Cow::Borrowed(snap.run_at(at)));
    let sorted = |at| {
        let mut lines = snap.run_at(at).to_vec();
        lines.sort_unstable_by_key(|&i| day_at(snap, i));
        Cow::Owned(lines)
    };
    let whole = as_it_is.or_else(|| whole_by_day(snap, sorted));
    whole.unwrap_or_default()
}

/// [`whole_moves`], a day at a time, when the `lines` of each id in each file
/// are in the order of their days.
fn whole_by_day<'s>(
    snap: &'s Snapshot,
    lines: impl Fn(Range<usize>) -> Cow<'s, [usize]>,
) -> Option<TaskSet> {
    let mut whole = TaskSet::default();
    for [todo, done] in snap.shared_runs() {
        if !todo.is_empty() && !done.is_empty() {
            pair_days(snap, [&lines(todo), &lines(done)], &mut whole)?;
        }
    }
    Some(whole)
}

/// Adds to `whole` both lines of each whole move of one id, whose lines in
/// both `files` are given; `None` where they are out of the order of days.
#[expect(clippy::inline_always, reason = "a call of its own costs each day")]
#[inline(always)]
fn pair_days(
    snap: &Snapshot,
    files: [&[usize]; 2],
    whole: &mut TaskSet,
) -> Option<()> {
    let mut next = by_day(snap, files);
    let mut first = next();
    // an open line, before all others, may be a copy of any
    while first.0 != OPEN && first.0 != NO_LINE {
        let (day, a) = first;
        let second = next();
        first = second;
        let mut of_day = 1;
        while first.0 == day {
            of_day += 1;
            first = next();
        }
        if first.0 < day {
            return None;
        }
        let two = (of_day == 2).then_some((a, second.1));
        let two = two.and_then(|(a, b)| snap.sharer(a).zip(snap.sharer(b)));
        if let Some((a, b)) = two.filter(|&(a, b)| is_move([a, b])) {
            let half = Some(b.0.task_id());
            whole.pair(a.0.task_id(), half, snap.tasks().len());
        }
    }
    Some(())
}

/// The day of an open line, and that of no line.
const OPEN: u64 = 0;
const NO_LINE: u64 = u64::MAX;

/// The day of the line at an index of the list, as a number in their order.
fn day_at(snap: &Snapshot, i: usize) -> u64 {
    match snap.sharer(i) {
        Some((_, line)) if line.is_done() => line.completed_day() + 1,
        Some(_) => OPEN,
        None => NO_LINE,
    }
}

/// Gives the lines of an id in both `files`, each after its day, from the
/// first day on.
fn by_day<'a>(
    snap: &'a Snapshot,
    files: [&'a [usize]; 2],
) -> impl FnMut() -> (u64, usize) {
    let mut files = files.map(|lines| {
        let day = |i: Option<&usize>| i.map(|&i| day_at(snap, i));
        let back = day(lines.first()) > day(lines.last());
        let mut lines = lines.iter();
        let mut read = move || {
            let i = if back {
                lines.next_back()
            } else {
                lines.next()
            };
            i.map_or((NO_LINE, 0), |&i| (day_at(snap, i), i))
        };
        (read(), read)
    });
    move || {
        let [todo, done] = &mut files;
        let file = if done.0.0 < todo.0.0 { done } else { todo };
        mem::replace(&mut file.0, (file.1)())
    }
}

/// Whether the two, the first two of their id and day, are the halves of one
/// move.
fn is_move([(a, line), (b, copy)]: [(&Task, &Line); 2]) -> bool {
    a.source() != b.source() && line.raw() == copy.raw()
}

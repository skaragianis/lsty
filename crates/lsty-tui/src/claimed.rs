//! What an undo or a redo says of the claims its own write changed: worked
//! out from the lists it read and left, never said again from its step.

use lsty_core::{
    errs::{self, Clause, Msg, Nr, Of, Phrase, Shown, Source},
    list::{Claim, Snapshot, Task},
    ops::{Change, UndoRecord},
    todotxt::Owner,
};

use crate::history::Pair;

/// A line of a file: which file, and its number.
type Spot = (Source, Nr);

/// A note of a claim, with the place of the task it names.
pub(crate) struct Note {
    source: Source,
    place: errs::Place,
    said: Clause,
    /// The clause of the step it goes before.
    at: Option<usize>,
    /// Its place among the notes, which keep their order.
    seq: usize,
    /// Whether its task's stop says whose claim it was already.
    dropped: bool,
}

impl Note {
    /// Where it stands among the notes: in file order.
    const fn key(&self) -> Spot {
        let (errs::Place::Written(nr) | errs::Place::Read(nr)) = self.place;
        (self.source, nr)
    }

    /// The task it names.
    const fn named(&mut self) -> Option<&mut errs::Name> {
        let Clause::Of(name, _) = &mut self.said else {
            return None;
        };
        Some(name)
    }
}

/// Whether `task` is open and an agent holds it.
fn agents(task: &Task) -> bool {
    task.claim() == Claim::Agent && task.is_open()
}

/// The claim of a task's line: who holds it (its first `owner:`, when it
/// has `started:`, done or not), whether it has `started:`, and whether it
/// is open. A line of the done file without its `x` is open too, but a
/// write moves such a line with its text, so it holds the same claim in
/// either file.
struct Side<'a> {
    holder: Option<Owner<'a>>,
    underway: bool,
    open: bool,
}

impl<'a> Side<'a> {
    fn of(snap: &'a Snapshot, task: &Task) -> Self {
        let line = snap.line(task);
        let claim = task.claim();
        Self {
            holder: (claim == Claim::Agent).then(|| line.holder()).flatten(),
            underway: claim != Claim::None,
            open: !line.is_done(),
        }
    }
}

/// The lists an undo or a redo read and left, its record, and the notes it
/// says.
struct Notes<'a> {
    read: &'a Snapshot,
    left: &'a Snapshot,
    rec: &'a UndoRecord,
    said: Vec<Note>,
}

impl<'a> Notes<'a> {
    /// Says what became of the claim of the task `was` of the list read by
    /// the task `now` of the one left ([`claims`]): none is a line brought
    /// in or taken out whole. A task is named by its line left, else by its
    /// line read.
    fn say(&mut self, was: Option<&'a Task>, now: Option<&'a Task>) {
        let before = was.map(|t| Side::of(self.read, t));
        let after = now.map(|t| Side::of(self.left, t));
        let said = claims(before.as_ref(), after.as_ref());
        if said.iter().all(Option::is_none) {
            return;
        }
        let (snap, task, place) = match (now, was) {
            (Some(t), _) => (self.left, t, errs::Place::Written(t.nr())),
            (None, Some(t)) => (self.read, t, errs::Place::Read(t.nr())),
            (None, None) => return,
        };
        if self.said.capacity() == 0 {
            self.said.reserve_exact(self.room());
        }
        let mut name = snap.name(task, String::new());
        name.place = Some(place);
        // the name goes to the last note, a copy to the one before it
        let copy = said[0].and(said[1]).map(|_| name.clone());
        let names = [copy, Some(name)].into_iter().flatten();
        for (name, (phrase, holder, yours)) in
            names.zip(said.into_iter().flatten())
        {
            let claim = Of::Claim(phrase, holder.keep(), yours, None);
            self.said.push(Note {
                source: task.source(),
                place,
                said: Clause::Of(name, claim),
                at: None,
                seq: self.said.len(),
                dropped: false,
            });
        }
    }

    /// The most notes the write can say: one for each line of the todo
    /// file read that an agent held open, and one for each it left so
    /// held, no more than it wrote there (no done line is open).
    fn room(&self) -> usize {
        let todo = self.rec.files.iter().find(|f| f.source == Source::Todo);
        todo.map_or(0, |f| {
            let read = within(self.read.agents_in(), f.read_range());
            read.len() + self.left.agents_in().len().min(f.changes.len())
        })
    }
}

/// A note of a claim, as [`claims`] tells it: its phrase, its holder,
/// whether the claim is the human's now.
type Told<'s> = Option<(Phrase, &'s Owner<'s>, bool)>;

/// What the line `was` read and the line `now` left say of claims, each
/// with whether it is open: `was claimed by` an open line's holder the line
/// left does not hold (`now yours` when that line is open and underway, by
/// no one), then `is claimed by` the holder of an open line left that the
/// line read did not hold.
fn claims<'s>(
    was: Option<&'s Side<'s>>,
    now: Option<&'s Side<'s>>,
) -> [Told<'s>; 2] {
    let had = was.and_then(|s| Some((s.holder.as_ref()?, s.open)));
    let has = now.and_then(|s| Some((s.holder.as_ref()?, s.open)));
    let kept = had.zip(has).is_some_and(|(x, y)| **x.0 == **y.0);
    let lost = had.filter(|&(_, open)| open && !kept);
    let got = has.filter(|&(_, open)| open && !kept);
    let yours = now.is_some_and(|s| s.open && has.is_none() && s.underway);
    [
        lost.map(|(x, _)| (Phrase::Was, x, yours)),
        got.map(|(y, _)| (Phrase::Is, y, false)),
    ]
}

/// The notes an undo or a redo says of the claims its own write `rec`
/// changed, from the list it `read` to the one it `left`, in file order:
/// each line's as [`claims`] says them. A line brought in whole says none,
/// one taken out whole is read against no line, and one moved to the other
/// file against its line there, as the step's `pairs` pair them
/// ([`moves`]). Lists in which no agent holds an open task cost nothing
/// more.
pub(crate) fn changed(
    rec: &UndoRecord,
    pairs: &[Pair],
    (read, left): (&Snapshot, &Snapshot),
) -> Vec<Note> {
    if read.agents_in().is_empty() && left.agents_in().is_empty() {
        return Vec::new();
    }
    let mut notes = Notes {
        read,
        left,
        rec,
        said: Vec::new(),
    };
    notes.rewritten();
    moves(pairs, &mut notes);
    notes.said.sort_unstable_by_key(|n| (n.key(), n.seq));
    notes.said
}

impl Notes<'_> {
    /// Says the claims of the lines the write rewrote, each against its
    /// line left: every line read that an agent held open, and every line
    /// left within the span of the tasks agents hold. [`moves`] says those
    /// it took out.
    fn rewritten(&mut self) {
        let (read, left, rec) = (self.read, self.left, self.rec);
        let span = |snap: &Snapshot| {
            let held = snap.agents_in();
            let ends = held.first().zip(held.last());
            ends.map(|(lo, hi)| lo.nr()..=hi.nr())
        };
        // no done line is open: none holds a claim
        let Some(f) = rec.files.iter().find(|f| f.source == Source::Todo)
        else {
            return;
        };
        let (was_in, now_in) = (span(read), span(left));
        let rewritten = f.changes.iter().filter_map(|c| {
            let was = c.nr_before.filter(|_| !c.before.is_empty())?;
            let now = c.nr_after.filter(|_| !c.after.is_empty())?;
            let gained = now_in.as_ref().is_some_and(|s| s.contains(&now));
            let held = was_in.as_ref().is_some_and(|s| s.contains(&was));
            (gained || held).then_some((was, now, gained))
        });
        for (was, now, gained) in rewritten {
            let task = read.at(Source::Todo, was);
            if gained || task.is_some_and(agents) {
                self.say(task, left.at(Source::Todo, now));
            }
        }
    }
}

/// The tasks of `tasks` (in file order) on the lines `lo..=hi`.
fn within(tasks: &[Task], range: Option<(Nr, Nr)>) -> &[Task] {
    let Some((lo, hi)) = range else {
        return &[];
    };
    let from = tasks.partition_point(|t| t.nr() < lo);
    let to = tasks.partition_point(|t| t.nr() <= hi);
    tasks.get(from..to).unwrap_or_default()
}

/// A line a write took out whole (`gone`) or put in whole: its file, its
/// text, its number in the list it was in, and whether a move took it.
struct End<'a> {
    source: Source,
    gone: bool,
    text: &'a [u8],
    nr: Nr,
    taken: bool,
}

impl<'a> End<'a> {
    fn of(source: Source, c: &'a Change) -> Option<Self> {
        let (gone, text, nr) = match (c.before.is_empty(), c.after.is_empty())
        {
            (false, true) => (true, &c.before, c.nr_before?),
            (true, false) => (false, &c.after, c.nr_after?),
            _ => return None,
        };
        Some(Self {
            source,
            gone,
            text,
            nr,
            taken: false,
        })
    }

    const fn key(&self) -> (Source, bool, &'a [u8]) {
        (self.source, self.gone, self.text)
    }

    /// Where it is: the line order of [`Ends`].
    const fn spot(&self) -> (bool, Source, Nr) {
        (self.gone, self.source, self.nr)
    }
}

/// The lines a write took out whole or put in whole, as the pairs find
/// them ([`Self::pair`]).
struct Ends<'a> {
    /// In line order, else by text once a pair's lines are not at the
    /// numbers it gives.
    all: Vec<End<'a>>,
    /// Where the lines of each file and way start in line order, the
    /// kinds in that order, and where the last ends.
    bounds: [usize; 5],
    by_text: bool,
}

/// A line of `ends` of a kind and a text: its file, whether it was taken
/// out, its text.
type Key<'k> = (Source, bool, &'k [u8]);

/// Which of the four kinds of [`Ends`] a line of `source` taken out
/// (`gone`) or put in is, in line order.
fn kind(source: Source, gone: bool) -> usize {
    usize::from(gone) * 2 + usize::from(source == Source::Done)
}

impl<'a> Ends<'a> {
    fn new(mut all: Vec<End<'a>>) -> Self {
        // a move's lines are of two kinds, taken out of one file and put
        // in the other, each in file order: already in this order
        all.sort_unstable_by_key(End::spot);
        let mut bounds = [0; 5];
        for e in &all {
            bounds[kind(e.source, e.gone) + 1] += 1;
        }
        let mut sum = 0;
        for b in &mut bounds {
            sum += *b;
            *b = sum;
        }
        Self {
            all,
            bounds,
            by_text: false,
        }
    }

    /// The lines a pair took out of one file and put in the other, each
    /// as its key and the number the pair gives it, none taken by a move
    /// yet: at those numbers, else the first of each text once all are
    /// sorted.
    fn pair(
        &mut self,
        out: (Key<'_>, Option<Nr>),
        put: (Key<'_>, Option<Nr>),
    ) -> Option<(usize, usize)> {
        let none = |((source, gone, _), _): (Key<'_>, _)| {
            let k = kind(source, gone);
            self.bounds[k + 1] == self.bounds[k]
        };
        if none(out) || none(put) {
            return None;
        }
        if !self.by_text {
            if let (Some(i), Some(j)) = (self.at(out), self.at(put)) {
                return Some((i, j));
            }
            // the lines taken first: each text's are then a prefix of it
            self.all.sort_unstable_by_key(|e| (e.key(), !e.taken));
            self.by_text = true;
        }
        Some((self.free(out.0)?, self.free(put.0)?))
    }

    /// Marks the lines `i` and `j` taken.
    fn take(&mut self, i: usize, j: usize) {
        for e in [i, j] {
            self.all[e].taken = true;
        }
    }

    /// The line of `key` at `nr`, `all` being in line order: no move
    /// took it, as no two pairs give a line the same number.
    fn at(&self, (key, nr): (Key<'_>, Option<Nr>)) -> Option<usize> {
        let (source, gone, _) = key;
        let spot = (gone, source, nr?);
        // most often a kind's lines are every line from its first
        let from = self.bounds[kind(source, gone)];
        let first = self.all.get(from)?.nr.index();
        let guess = from + spot.2.index().checked_sub(first)?;
        let i = if self.all.get(guess).is_some_and(|e| e.spot() == spot) {
            guess
        } else {
            self.all.partition_point(|e| e.spot() < spot)
        };
        let found = self.all.get(i)?;
        (found.spot() == spot && found.key() == key).then_some(i)
    }

    /// The first line of `key` no move took, `all` being sorted with the
    /// lines of a text that moves took first.
    fn free(&self, key: Key<'_>) -> Option<usize> {
        let at =
            (self.all).partition_point(|e| (e.key(), !e.taken) < (key, true));
        self.all.get(at).filter(|e| e.key() == key).map(|_| at)
    }
}

/// Says the claims of the lines `rec` took out whole or moved: a line one
/// file lost and the other got, as a pair of the step pairs their texts,
/// against its line in the other file; any other line lost against none.
fn moves(pairs: &[Pair], notes: &mut Notes<'_>) {
    let (read, left) = (notes.read, notes.left);
    let all = (notes.rec.files.iter())
        .flat_map(|f| f.changes.iter().filter_map(|c| End::of(f.source, c)))
        // a line put in matters only as the end of a move
        .filter(|e| e.gone || !pairs.is_empty())
        .collect();
    let mut ends = Ends::new(all);
    for p in pairs {
        let ways =
            [(Source::Todo, Source::Done), (Source::Done, Source::Todo)];
        for (from, to) in ways {
            let line = |s: Source, gone| {
                let text = s.pick(&p.todo[..], &p.done[..]);
                ((s, gone, text), p.lines.map(|(t, d)| s.pick(t, d)))
            };
            let Some((i, j)) = ends.pair(line(from, true), line(to, false))
            else {
                continue;
            };
            ends.take(i, j);
            let task = read.at(from, ends.all[i].nr);
            notes.say(task, left.at(to, ends.all[j].nr));
        }
    }
    for e in ends.all.iter().filter(|e| e.gone && !e.taken) {
        notes.say(read.at(e.source, e.nr), None);
    }
}

/// Puts `notes` (in file order) among `told`, what an undo or a redo says
/// again of its step, each task named by `name`: in the order of their
/// rows, each before the first clause that names a task on a later row,
/// else at the end, so after the clauses of its own task; a task no row
/// shows after those that are. A task whose stop says whose claim it was
/// gets no other note, and a step said as the name of its command alone
/// says only the notes. Room `told` has for the notes is used, not made
/// again.
pub(crate) fn place(
    told: &mut Vec<Msg>,
    mut notes: Vec<Note>,
    name: impl FnMut(&mut errs::Name),
) {
    if notes.is_empty() {
        return;
    }
    if command_alone(told) {
        told.clear();
    }
    stopped(told, &mut notes);
    notes.retain(|n| !n.dropped);
    notes.iter_mut().filter_map(Note::named).for_each(name);
    // a task no row shows after the rest, in file order
    let by_row =
        |n: &Note| (row(&n.said).unwrap_or(usize::MAX), n.key(), n.seq);
    notes.sort_unstable_by_key(by_row);
    anchor(told, &mut notes);
    let end = told.len();
    // the notes before one clause of the step are one message
    let runs = notes.chunk_by(|a, b| a.at == b.at).count();
    // from the back: the clauses after each run move past it first
    told.resize_with(end + runs, Msg::default);
    let (mut from, mut to) = (end, told.len());
    let mut notes = notes.into_iter();
    while let Some(at) = notes.as_slice().last().map(|n| n.at) {
        while from > at.unwrap_or(end) {
            (from, to) = (from - 1, to - 1);
            told.swap(from, to);
        }
        to -= 1;
        let run = notes.as_slice().iter().rev().take_while(|n| n.at == at);
        let len = run.count();
        let clauses = told[to].clauses_mut();
        clauses.reserve_exact(len);
        clauses.extend(notes.by_ref().rev().take(len).map(|n| n.said));
        clauses.reverse();
    }
}

/// Whether `told` is the name of its command alone.
fn command_alone(told: &[Msg]) -> bool {
    matches!(told.first().and_then(Msg::clause), Some(Clause::Command(_)))
}

/// Drops the notes (in file order) of each task `told` says stopped: a
/// stop says whose claim it was.
fn stopped(told: &[Msg], notes: &mut [Note]) {
    for msg in told {
        let Some(Clause::Of(name, Of::Stopped(..))) = msg.clause() else {
            continue;
        };
        let Some(key) = spot(name) else { continue };
        let from = notes.partition_point(|n| n.key() < key);
        let own = notes[from..].iter_mut().take_while(|n| n.key() == key);
        own.for_each(|note| note.dropped = true);
    }
}

/// The row the task a clause names is shown at.
fn row(clause: &Clause) -> Option<usize> {
    let Clause::Of(name, _) = clause else {
        return None;
    };
    let &Shown::Row(at) = name.shown.as_ref()? else {
        return None;
    };
    Some(at)
}

/// Sets where in `told` each of `notes` (in row order) goes: before the
/// first clause that names a task on a later row ([`place`]).
fn anchor(told: &[Msg], notes: &mut [Note]) {
    let mut frontier = 0;
    for (i, msg) in told.iter().enumerate() {
        let Some(at) = msg.clause().and_then(row) else {
            continue;
        };
        // the notes of rows before a later row's clause go before it
        while let Some(note) = notes.get_mut(frontier)
            && row(&note.said).is_some_and(|r| r < at)
        {
            note.at = Some(i);
            frontier += 1;
        }
    }
}

/// The line `name` is on.
fn spot(name: &errs::Name) -> Option<Spot> {
    let (errs::Place::Written(nr) | errs::Place::Read(nr)) = name.place?;
    Some((name.source, nr))
}

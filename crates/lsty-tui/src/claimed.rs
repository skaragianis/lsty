//! What an undo or a redo says of the claims its own write changed: worked
//! out from the lists it read and left, never said again from its step.

use lsty_core::{
    errs::{self, Clause, Msg, Nr, Of, Phrase, Shown, Source},
    list::{Claim, Snapshot, Task},
    ops::{InOrder, UndoRecord},
    todotxt::Owner,
};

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
        let nr = self.place.nr();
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

    /// The notes to make room for: one for each line of the todo file read
    /// that an agent held open, and one for each it left so held, no more
    /// than it wrote there. Only a done line without its `x` can say more.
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
/// file against its line there ([`moves`]). Lists in which no agent holds an
/// open task cost nothing more.
pub(crate) fn changed(
    rec: &UndoRecord,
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
    moves(&mut notes);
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
        // the claim of a done line goes with its text: [`moves`] says it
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

/// Says the claims of the lines `rec` took out whole, and of the done lines
/// it rewrote: each against the line it is in the other file ([`came`]), as
/// the copy of an interrupted move is when an undo takes the task back off
/// it. A line there that stood is judged by its own file's changes
/// ([`Notes::rewritten`]), so it counts only as one that holds the claim
/// still. Of the others, a done line that stands is read against itself, but
/// one a task went onto is gone: a claim the two shared is said of the task,
/// and by nobody when that task was done already.
fn moves(notes: &mut Notes<'_>) {
    let (read, left, rec) = (notes.read, notes.left, notes.rec);
    let came = came(rec);
    let mut came = InOrder::new(&came);
    for (source, c) in rec.changes() {
        let read_here = c.after.is_empty() || source == Source::Done;
        let was = c.nr_before.filter(|_| read_here);
        // a line that had no text is brought in whole
        let Some(was) = was.and_then(|nr| read.at(source, nr)) else {
            continue;
        };
        let other = source.pick(Source::Done, Source::Todo);
        // whether the line, which `side` is of, has the holder this one had
        let shared = |side: &Side<'_>| {
            side.holder.as_deref() == Side::of(read, was).holder.as_deref()
        };
        let now = came.find(&(source, was.nr()), |&(from, ..)| from);
        let now = if let Some(&(_, nr, stood)) = now {
            let now = left.at(other, nr);
            now.filter(|now| !stood || shared(&Side::of(left, now)))
        } else if let Some(from) = c.from {
            let task = read.at(other, from).map(|t| Side::of(read, t));
            if task.as_ref().is_some_and(shared) {
                continue;
            }
            None
        } else {
            c.nr_after.and_then(|nr| left.at(source, nr))
        };
        notes.say(Some(was), now);
    }
}

/// Where each line of `rec` that came from the other file was there, sorted,
/// with its number now and whether it stood here before.
fn came(rec: &UndoRecord) -> Vec<(Spot, Nr, bool)> {
    let mut came: Vec<_> = rec
        .changes()
        .filter_map(|(source, c)| {
            let other = source.pick(Source::Done, Source::Todo);
            Some(((other, c.from?), c.nr_after?, !c.before.is_empty()))
        })
        .collect();
    // most moves keep the order of their lines
    if !came.is_sorted() {
        came.sort_unstable();
    }
    came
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
    let nr = name.place?.nr();
    Some((name.source, nr))
}

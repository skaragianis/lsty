//! What an undo or a redo says again of its step: each task its step
//! names, where it is in the files after, and each change as they hold it.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, VecDeque},
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

use lsty_core::{
    errs::{self, Clause, Msg, Nr, Source},
    lineid,
    list::Snapshot,
    ops::{self, Change, FileRecord, UndoRecord},
    todotxt::File,
};

use crate::{
    history::{Heard, Pair, Way},
    track::{Place, Remap, same, walked},
};

/// Where the lines a record wrote and read stand in the lists the
/// operation after it read and left.
#[derive(Default)]
struct Lines {
    post: Vec<Option<usize>>,
    pre: Vec<Option<usize>>,
}

/// Where each of the `kept` lines is in `file`: where it was, without a
/// diff, when the file is as they were.
fn follow(kept: &[Arc<[u8]>], file: &File) -> Vec<Option<usize>> {
    walked(kept.len());
    if same(&file.lines, kept) {
        return (0..kept.len()).map(Some).collect();
    }
    lineid::remap(kept, &file.lines)
}

/// What an undo or a redo needs to tell its step again, worked out once:
/// where the lines the step's write `rec` read and wrote stand in the
/// lists the write `undone` (the undo or redo itself) read and left,
/// `files`. It tells an undo and a redo alike: the record of the one is
/// the other's.
pub(crate) struct Retelling<'a> {
    way: Way,
    files: (&'a Snapshot, &'a Snapshot),
    remap: Remap,
    maps: [Lines; 2],
}

impl<'a> Retelling<'a> {
    pub(crate) fn new(
        way: Way,
        rec: &UndoRecord,
        undone: &UndoRecord,
        files: (&'a Snapshot, &'a Snapshot),
    ) -> Self {
        let (read, left) = files;
        let remap = Remap::new(read, left, Some(undone));
        let maps = [Source::Todo, Source::Done].map(|source| {
            let file = rec.files.iter().find(|f| f.source == source);
            file.map_or_else(Lines::default, |f| {
                let post = follow(f.post(), read.file(source));
                let pre = follow(f.pre(), left.file(source));
                let put = undone.files.iter().find(|f| f.source == source);
                let mut lines = Lines { post, pre };
                through(&mut lines, (f, put), (source, &remap));
                lines
            })
        });
        Self {
            way,
            files,
            remap,
            maps,
        }
    }

    /// Moves the names of `msg`, said of the step, to the list the undo or
    /// redo left: a task there by the line it has (the lines the step read
    /// stand where they did, as the file is now), or, when the undo or redo
    /// removed it, by its line in the list it read. Another writer may have
    /// moved lines since, so each is followed.
    pub(crate) fn turn(&self, msg: &mut Msg) {
        // A moved task is at the row it was moved from, not the one it left.
        msg.turn_names(|name, held| {
            name.map_places(|source, p| {
                self.turned(source, p, held).unwrap_or(p)
            });
        });
    }

    /// What of `said`, said of the step, the undo or redo says again, with
    /// the tasks it finds no more put in `missing` and room for `more`.
    pub(crate) fn told(
        &self,
        said: &[Heard],
        missing: &mut Missing,
        more: usize,
    ) -> Vec<Msg> {
        let mut told = Vec::with_capacity(said.len() + more);
        told.extend(
            (said.iter())
                .filter(|h| self.way == Way::Redo || !h.redo_only)
                .filter_map(|h| self.refound(&h.msg, missing))
                .map(|msg| self.said_now(self.claim_now(msg).into_owned())),
        );
        told
    }

    /// `msg`, said of the step, without the id of a task the undo or redo
    /// removed unless the list read finds that very task by an id: another
    /// line with the id may stand there in the list left. It is the copy
    /// that is said that loses it; the step keeps its own, which a later
    /// undo or redo asks again.
    pub(crate) fn said_now(&self, mut msg: Msg) -> Msg {
        let read = self.files.0;
        msg.each_name(&mut |name| {
            if let Some(errs::Place::Read(nr)) = name.place
                && read
                    .at(name.source, nr)
                    .and_then(|task| read.found_text(task))
                    .is_none()
            {
                name.id = None;
            }
        });
        msg
    }

    /// Where `place`, in the `source` file of the step, is in the list
    /// the undo or redo left, or, `held` or gone there, in the one it read.
    fn turned(
        &self,
        source: Source,
        place: errs::Place,
        held: bool,
    ) -> Option<errs::Place> {
        let lines = source.pick(&self.maps[0], &self.maps[1]);
        let to = |lines: &[Option<usize>], nr: Nr| {
            Nr::from_index(lines.get(nr.index()).copied().flatten()?)
        };
        Some(match place {
            errs::Place::Read(nr) => errs::Place::Written(to(&lines.pre, nr)?),
            errs::Place::Written(nr) => {
                let was = to(&lines.post, nr)?;
                let kept = self.remap.track(Place { source, nr: was });
                kept.filter(|_| !held)
                    .map_or(errs::Place::Read(was), |now| {
                        errs::Place::Written(now.nr)
                    })
            }
        })
    }

    /// `msg`, a clause of the step said again (its names turned), with
    /// whose claim a reopened task is back to said as its task's line in
    /// the list left says it ([`ops::claim_after`]).
    pub(crate) fn claim_now<'m>(&self, msg: Cow<'m, Msg>) -> Cow<'m, Msg> {
        let Some((name, place)) = msg.claimed() else {
            return msg;
        };
        let line = match place {
            errs::Place::Written(nr) => {
                self.files.1.file(name.source).lines.get(nr.index())
            }
            errs::Place::Read(_) => None,
        };
        match ops::claim_after(&msg, line) {
            Cow::Borrowed(_) => msg,
            Cow::Owned(now) => Cow::Owned(now),
        }
    }

    /// `msg`, with each task it names by an id that another writer may
    /// have put on another line since (see [`Snapshot::by_id`]) named as
    /// that id finds it now. A move finished names its task in the list
    /// left by the id its line has as read, one lsty may not write too, and
    /// is said no more when that id finds no single task there. A clause of
    /// what a task waits for names each task in the list that holds the
    /// `dep:`: the list left when the undo or redo gives it back, else the
    /// one read, tracked to its line in the list left as [`Self::turn`]
    /// does. A task its id finds no single task for is left out, and a
    /// clause left naming none is said no more, but that a task stopped,
    /// with whose claim it was, is said all the same, naming what its line
    /// waits for in the list left ([`Self::blockers`]). When the write
    /// gives the `dep:` back, what an edit says of such an id (`no task
    /// id:b`, or the lines that share it) goes to `missing`, to say once
    /// after every clause, as an edit does; when it takes the `dep:` off,
    /// the waiting line as it leaves it is said in its place, once for all
    /// its clauses, as the undo of an edit says its line (`undid: 3 C`).
    /// Any other message is said as it is, not copied.
    pub(crate) fn refound<'m>(
        &self,
        said: &'m Msg,
        missing: &mut Missing,
    ) -> Option<Cow<'m, Msg>> {
        match said.clause() {
            Some(Clause::FinishedMove(task, id)) => {
                let mut task = task.clone();
                let found = refind(&mut task, id, self.files.1);
                let msg = Clause::FinishedMove(task, id.clone()).into();
                found.then_some(Cow::Owned(msg))
            }
            Some(Clause::Of(waiter, errs::Of::Stopped(_, holder))) => {
                let names = self.blockers(waiter);
                let stopped = errs::Of::Stopped(names, holder.clone());
                let msg = waiter.clone().of(stopped);
                Some(Cow::Owned(msg))
            }
            Some(Clause::Of(waiter, of @ errs::Of::Waits(..))) => {
                let mut of = of.clone();
                let kept = self.relinked((waiter, &mut of), missing);
                kept.then(|| Cow::Owned(waiter.clone().of(of)))
            }
            _ => Some(Cow::Borrowed(said)),
        }
    }

    /// The tasks that block `waiter` in the list left, each named there:
    /// what its `dep:`s find open, the first line of an id two share.
    fn blockers(&self, waiter: &errs::Name) -> Vec<errs::Name> {
        let left = self.files.1;
        let Some(errs::Place::Written(nr)) = waiter.place else {
            return Vec::new();
        };
        let Some(task) = left.at(waiter.source, nr) else {
            return Vec::new();
        };
        let name = |b: &lsty_core::list::Task| {
            let mut name = left.name(b, b.handle());
            name.place = Some(errs::Place::Written(b.nr()));
            name
        };
        let mut names = Vec::with_capacity(left.blockers(task).len());
        names.extend(left.blockers_of(task).map(name));
        names
    }

    /// Whether the clause `of` of what `waiter` waits for is still said
    /// (see [`Self::refound`]); each id it names that finds no single task,
    /// or the waiting line said in its place, goes to `missing`.
    fn relinked(
        &self,
        (waiter, of): (&errs::Name, &mut errs::Of),
        missing: &mut Missing,
    ) -> bool {
        let (read, left) = self.files;
        let errs::Of::Waits(waits, names, by) = of else {
            return true;
        };
        let Some(taken) = takes(self.way, *waits) else {
            return true;
        };
        // a `dep:` edit moves no line: a task in the list read is on the
        // same line in the list left
        let snap = if taken { read } else { left };
        let by = by.as_deref();
        names.retain_mut(|name| {
            found_in(name, by, snap, (!taken).then_some(&mut *missing))
        });
        if !names.is_empty() {
            return true;
        }
        let line = taken.then(|| missing.line_of(left, waiter)).flatten();
        line.map(|line| *of = errs::Of::Line(line)).is_some()
    }
}

/// What is said, once each, in place of the clauses of a step whose ids
/// find no single task now: what an edit says of each id, or the line of
/// the task that waited for them, the last one said at `line`: a step says
/// the clauses of one task together.
#[derive(Default)]
pub(crate) struct Missing {
    ids: HashSet<Box<[u8]>, BuildHasherDefault<Quick>>,
    said: Vec<Msg>,
    line: Option<Place>,
}

/// Hashes a text by one multiplication for each eight bytes: the standard
/// hash would cost a redo of a `dep:` on thousands of missing ids more than
/// the rest of what it says of them, and a yank more than all else it does.
#[derive(Default)]
pub(crate) struct Quick(u64);

impl Quick {
    const fn mix(&mut self, word: u64) {
        let mixed = self.0.rotate_left(5) ^ word;
        self.0 = mixed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

impl Hasher for Quick {
    /// A map takes the place from the low bits, which the last words
    /// reach only from the high ones.
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }

    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let word = rest.iter().fold(0, |w, &b| w << 8 | u64::from(b));
            self.mix(word);
        }
    }
}

impl Missing {
    /// Adds what an edit says of `id`, which finds no single task in `snap`,
    /// unless it is said: that no line has it, or how many share it.
    fn add(&mut self, snap: &Snapshot, id: &[u8]) {
        if !self.ids.insert(id.into()) {
            return;
        }
        if let Some(first) = snap.first_with(id) {
            self.said.extend(snap.warnings_for([first]));
        } else if let Err(e) = snap.by_id(id) {
            self.said.push(e.said().clone());
        }
    }

    /// The line `waiter` has in `snap`, where the list shows it, unless it
    /// is the last one said.
    fn line_of(
        &mut self,
        snap: &Snapshot,
        waiter: &errs::Name,
    ) -> Option<Vec<u8>> {
        let Some(errs::Place::Written(nr)) = waiter.place else {
            return None;
        };
        let source = waiter.source;
        let at = Some(Place { source, nr });
        if self.line == at {
            return None;
        }
        self.line = at;
        Some(snap.line(snap.at(source, nr)?).raw().to_vec())
    }

    /// What is said, in the order the ids came.
    pub(crate) fn said(self) -> Vec<Msg> {
        self.said
    }
}

/// Names `name` as its id, else `by` (an id lsty may not write), finds it
/// in `snap`, and tells whether it does; when it does not, what an edit
/// says of the id goes to `missing`, if there is one. A name with neither
/// stays as it is.
fn found_in(
    name: &mut errs::Name,
    by: Option<&[u8]>,
    snap: &Snapshot,
    missing: Option<&mut Missing>,
) -> bool {
    let own = name.id.take().map(|id| Cow::Owned(id.text().into_bytes()));
    let Some(id) = own.or_else(|| by.map(Cow::Borrowed)) else {
        return true;
    };
    let found = refind(name, &id, snap);
    if let Some(missing) = missing.filter(|_| !found) {
        missing.add(snap, &id);
    }
    found
}

/// Names `name` as `id` finds it in `snap`, and tells whether it does:
/// asked for each clause of a step, so without the error of
/// [`Snapshot::by_id`], which lists every line that shares the id.
fn refind(name: &mut errs::Name, id: &[u8], snap: &Snapshot) -> bool {
    let Some(task) = snap.first_with(id).filter(|t| t.found()) else {
        return false;
    };
    name.typed = task.handle();
    name.id = snap.found_id(task);
    name.source = task.source();
    name.place = Some(errs::Place::Written(task.nr()));
    name.shown = None;
    true
}

/// Whether the write `way` takes off the `dep:` a clause that it `waits`
/// says of, so that `read` holds it; `None` when it neither takes one off
/// nor gives one back.
const fn takes(way: Way, waits: errs::Waits) -> Option<bool> {
    match (way, waits) {
        (Way::Redo, errs::Waits::Now) | (Way::Undo, errs::Waits::NoLonger) => {
            Some(false)
        }
        (Way::Undo, errs::Waits::Now) | (Way::Redo, errs::Waits::NoLonger) => {
            Some(true)
        }
        _ => None,
    }
}

/// Refines where each line the record `rec` read is in the list its undo
/// `put` left (`lines.pre`, found by text): a line the operation kept or
/// changed goes where `remap` takes the line it wrote; one it took out, to
/// the line the undo put back for it, the nth put back for the nth taken
/// out of the same text, so a twin another writer added is never taken for
/// it.
fn through(
    lines: &mut Lines,
    (rec, put): (&FileRecord, Option<&FileRecord>),
    (source, remap): (Source, &Remap),
) {
    walked(rec.pre().len());
    let added = put.into_iter().flat_map(|p| &p.changes);
    let added = added.filter(|c| c.before.is_empty() && !c.after.is_empty());
    let added: Vec<_> = added
        .filter_map(|c| Some((&*c.after, c.nr_after?.index())))
        .collect();
    let taken = |c: &&Change| {
        matches!(c.kind, ops::ChangeKind::Removed | ops::ChangeKind::Blanked)
    };
    let mut out = rec.changes.iter().filter(taken).collect::<Vec<_>>();
    out.sort_by_key(|c| c.nr_before);
    // Most lines come back in the order they were taken out, so only the
    // rest is looked up by text.
    let pairs = out.iter().zip(&added);
    let same = pairs.take_while(|(c, (text, _))| c.before == *text).count();
    let mut back = HashMap::<&[u8], VecDeque<usize>>::new();
    for &(text, now) in added.iter().skip(same) {
        back.entry(text).or_default().push_back(now);
    }
    let mut paired = added.iter().take(same);
    for (i, to) in rec.pre_to_post().into_iter().enumerate() {
        let was =
            to.and_then(|p| lines.post.get(p.index()).copied().flatten());
        let Some(was) = was.and_then(Nr::from_index) else {
            continue;
        };
        if let Some(now) = remap.track(Place { source, nr: was }) {
            lines.pre[i] = Some(now.nr.index());
        }
    }
    for change in out {
        let put_back = paired.next().map(|&(_, now)| now).or_else(|| {
            back.get_mut(change.before.as_slice())
                .and_then(VecDeque::pop_front)
        });
        if let (Some(now), Some(nr)) = (put_back, change.nr_before) {
            lines.pre[nr.index()] = Some(now);
        }
    }
}

/// Lines of text.
type Texts<'a> = Vec<&'a [u8]>;

/// Where the todo lines that moved to the done file stood.
pub(crate) struct Origins<'a> {
    /// The todo texts paired with a done text that have places left, the
    /// first of them last.
    todo_of: HashMap<&'a [u8], Texts<'a>>,
    /// The places of the todo lines the record emptied, by their text, in
    /// file order. A place is taken once.
    emptied: HashMap<&'a [u8], VecDeque<Place>>,
}

impl<'a> Origins<'a> {
    pub(crate) fn new(rec: &'a UndoRecord, pairs: &'a [Pair]) -> Self {
        let mut todo_of: HashMap<&[u8], Texts<'_>> = HashMap::new();
        for pair in pairs.iter().rev() {
            todo_of.entry(&*pair.done).or_default().push(&*pair.todo);
        }
        let mut emptied: HashMap<&[u8], VecDeque<Place>> = HashMap::new();
        let mut empty = |nr: Option<Nr>, text| {
            let source = Source::Todo;
            let at = nr.map(|nr| Place { source, nr });
            emptied.entry(text).or_default().extend(at);
        };
        let todo = rec.file(Source::Todo);
        let gone = todo.into_iter().flat_map(|f| &f.changes);
        gone.filter(|c| c.after.is_empty())
            .for_each(|c| empty(c.nr_before, &*c.before));
        Self { todo_of, emptied }
    }

    /// The place of the first todo line the record emptied that was
    /// paired with the done line `text`, if no line took it before.
    pub(crate) fn of(&mut self, text: &[u8]) -> Option<Place> {
        let todos = self.todo_of.get_mut(text)?;
        loop {
            walked(1);
            let places = self.emptied.get_mut(todos.last()?);
            let place = places.and_then(VecDeque::pop_front);
            if place.is_some() {
                return place;
            }
            // a text with no place left has none for a later line either
            todos.pop();
        }
    }
}

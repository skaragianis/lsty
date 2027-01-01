//! Yank and paste: the last yank, what a delete of a yanked line did to
//! its dependents, and the keys that put lines on the clipboard and
//! take them from it.

use std::{
    cell::{LazyCell, OnceCell},
    collections::{BTreeMap, HashMap, hash_map::Entry},
    iter, mem,
    ops::Deref,
    sync::Arc,
};

use lsty_core::{
    errs::{self, Clause, Count, Notice, Nr, Source},
    keys::Action,
    list::{Snapshot, Task, TaskId},
    ops::{
        self, Change, ChangeKind, Env, FileRecord, Landing, PasteLine, Place,
        Relink, Seen, Stand, UndoRecord, may_name,
    },
    todotxt::{raw_deps, trim, wanted_id},
};

use crate::{
    actions::Stands,
    again::Again,
    hints::dim,
    history::{StepId, Way},
    messages::{Tone, notice},
    model::Model,
    msg::Cmd,
    press::decide,
    track::{Moves, Remap, Stepped, Wrote, same, walked},
};

pub(crate) mod follow;
mod kept;
mod level;
mod links;
pub(crate) mod owed;
pub(crate) mod texts;

use follow::id_words;
use kept::{Kept, Marks, Turn, Turns};
use level::Level;
use links::{Cutting, Hashed, Links, Retaken, find_again};
use owed::{Cut, Early, Owed, own_words};
use texts::{FEW, Map, Set, Texts, room};

/// A line of the last yank.
#[derive(Clone, Debug)]
struct YankLine {
    raw: Arc<[u8]>,
    /// The todo lines that were exactly this one in the reading it was
    /// yanked from, itself included, or before a dropped step that held it
    /// ([`Self::lost`]); 0 for a line of the done file ([`PasteLine::Own`]).
    had: u32,
    /// Of one a dropped step held, and no paste took since, how many lines
    /// of both files would read so were none lost, as far as was asked.
    lost: Option<Level>,
}

impl YankLine {
    /// The file it was of.
    const fn file(&self) -> Source {
        if self.had == 0 {
            Source::Done
        } else {
            Source::Todo
        }
    }
}

/// What a paste gave a line it put in: links a cut had left off. The undo
/// of the paste leaves them off again, by that cut and not by the paste.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    pub(crate) paste: StepId,
    /// The id the line went in with, a copy's its own.
    pub(crate) id: Arc<[u8]>,
    marks: Marks,
    /// The other ids the links named before the line went in with `id`.
    was: Vec<Arc<[u8]>>,
}

/// What the steps of the history tell of a link that is cut anew.
#[derive(Debug, Default)]
pub(crate) struct Past {
    /// What the pastes that stand gave the lines they put in.
    pub(crate) given: Vec<Given>,
    /// The steps whose undo or redo was refused for a loop.
    pub(crate) looped: Vec<StepId>,
    /// The [`Step::stamp`](crate::history::Step::stamp) of each step that was
    /// dropped and held a line.
    dropped: Map<StepId, u32>,
    /// The pastes that put back what one cut took, each with the step of it.
    pastes: Map<StepId, StepId>,
}

impl Past {
    /// The [`Step::stamp`](crate::history::Step::stamp) of the dropped step
    /// whose lines the paste `step` put back.
    pub(crate) fn put_back(&self, step: StepId) -> Option<u32> {
        let cut = self.pastes.get(&step)?;
        self.dropped.get(cut).copied()
    }
}

/// A write of the list, as the dependents ask it where their lines went.
/// Each question walks the changes once, when the first dependent asks it,
/// however many do.
struct Write<'a> {
    file: Option<&'a FileRecord>,
    changes: &'a [Change],
    step: Stepped,
    /// It stopped before all its files were written.
    stopped: bool,
    /// The lines it took out, in order, as a record lists them, each with
    /// its rank among those with its text.
    taken: OnceCell<Vec<(&'a Change, usize)>>,
    /// The blank lines it filled, by the text, then in order.
    filled: OnceCell<Vec<&'a Change>>,
    /// The texts it put on more lines than it took them from, by length,
    /// then in order: most are passed over without a comparison.
    more: OnceCell<Vec<&'a [u8]>>,
    /// The links it took off: each line that lost one is parsed, and most
    /// writes need none.
    off: OnceCell<Unlinked<'a>>,
    /// The lines it left that may wait for a task, by their number.
    linked: OnceCell<BTreeMap<Nr, &'a [u8]>>,
    /// The ids those may wait for.
    awaited: OnceCell<Set<&'a [u8]>>,
}

impl<'a> Write<'a> {
    fn new(record: &'a UndoRecord, step: Stepped) -> Self {
        Self {
            file: todo_of(record),
            changes: todo_changes(record),
            step,
            stopped: record.unwritten.is_some(),
            taken: OnceCell::new(),
            filled: OnceCell::new(),
            more: OnceCell::new(),
            off: OnceCell::new(),
            linked: OnceCell::new(),
            awaited: OnceCell::new(),
        }
    }

    fn off(&self) -> &Unlinked<'a> {
        self.off.get_or_init(|| {
            // A new write takes off only links to the lines it takes out: of
            // a few lines, no other link of a long line is looked at.
            let few = 8;
            let ids = LazyCell::new(|| {
                let out = self.changes.iter().filter(|c| took_out(c));
                let all = out.clone().nth(few).is_none();
                let ids = out.flat_map(|c| id_words(&c.before));
                all.then(|| ids.collect::<Vec<_>>())
            });
            let all = self.step.rewound();
            let wanted = |id: &[u8]| {
                all || ids.as_ref().is_none_or(|ids| ids.contains(&id))
            };
            let off = self.file.map(|file| unlinked_by_id(file, wanted));
            off.unwrap_or_default()
        })
    }

    /// Whether it cut a task from one that waits for it.
    fn cuts(&self) -> bool {
        // A write that takes lines out takes off only links to those.
        self.changes.iter().any(took_out) && !self.off().is_empty()
    }

    /// The lines it left that may wait for a task, by their number.
    fn linked(&self) -> &BTreeMap<Nr, &'a [u8]> {
        self.linked.get_or_init(|| {
            let after = |c: &'a Change| Some((c.nr_after?, &c.after[..]));
            let left = self.changes.iter().filter_map(after);
            left.filter(|(_, raw)| may_wait(raw)).collect()
        })
    }

    /// Whether a line it left may wait for `id`.
    fn awaits(&self, id: &[u8]) -> bool {
        let awaited = self.awaited.get_or_init(|| {
            let mut ids = Vec::new();
            let mut note = |id| {
                ids.push(id);
                false
            };
            for raw in self.linked().values() {
                may_name(raw, &mut note);
            }
            ids.dedup();
            // sized at once: a set that grows hashes them all again
            ids.into_iter().collect()
        });
        awaited.contains(id)
    }

    /// The changes, walked for one question of all dependents.
    fn walk(&self) -> impl Iterator<Item = &'a Change> + use<'a> {
        walked(self.changes.len());
        self.changes.iter()
    }

    /// The text of the line `nr`, if it took that out, and its rank among
    /// the lines it took out with that text.
    fn taken(&self, nr: Nr) -> Option<(&'a [u8], usize)> {
        let taken = self.taken.get_or_init(|| {
            let mut taken: Vec<_> = self
                .walk()
                .filter(|c| took_out(c))
                .map(|c| (c, 0))
                .collect();
            debug_assert!(
                taken.is_sorted_by_key(|(c, _)| c.nr_before),
                "a record lists the lines read in order"
            );
            let mut next: HashMap<&[u8], usize> = HashMap::new();
            for (c, rank) in &mut taken {
                let next = next.entry(&c.before).or_default();
                *rank = *next;
                *next += 1;
            }
            taken
        });
        let at = taken.binary_search_by_key(&Some(nr), |(c, _)| c.nr_before);
        let (c, rank) = taken[at.ok()?];
        Some((&c.before, rank))
    }

    /// The `rank`-th of the lines it filled from blank with `text`, not one
    /// it changed back to that text; as it put back every line that the step
    /// took out, there is one.
    fn filled(&self, text: &[u8], rank: usize) -> Option<Nr> {
        let filled = self.filled.get_or_init(|| {
            let mut filled: Vec<_> =
                self.walk().filter(|c| c.before.is_empty()).collect();
            filled.sort_unstable_by_key(|c| (&c.after, c.nr_after));
            filled
        });
        let first = filled.partition_point(|c| c.after[..] < *text);
        let found = filled.get(first + rank);
        debug_assert!(
            found.is_some_and(|c| c.after == text),
            "an undo or redo puts back every line taken out"
        );
        found?.nr_after
    }

    /// Whether it put `text` on more lines than it took it from: one of
    /// those may be a dependent with that text, back.
    fn brings(&self, text: &[u8]) -> bool {
        let more = self.more.get_or_init(|| {
            let mut counts: Map<&[u8], isize> = Map::default();
            for c in self.walk() {
                *counts.entry(&c.after).or_default() += 1;
                *counts.entry(&c.before).or_default() -= 1;
            }
            counts.retain(|_, n| *n > 0);
            let mut more: Vec<_> = counts.into_keys().collect();
            more.sort_unstable_by_key(|t| (t.len(), *t));
            more
        });
        more.binary_search_by_key(&(text.len(), text), |t| (t.len(), *t))
            .is_ok()
    }
}

/// Whether `change` took its line out: blanked it or removed it.
fn took_out(change: &Change) -> bool {
    matches!(change.kind, ChangeKind::Blanked | ChangeKind::Removed)
}

/// Whether the write may have taken a link off the line of `change`.
fn unlinks(change: &Change) -> bool {
    change.kind == ChangeKind::Changed && may_wait(&change.before)
}

/// For each id, the lines a write took `dep:` of it from.
type Unlinked<'a> = Map<&'a [u8], Off>;

/// The links to one task that a write took off: most have one, which needs
/// no room of its own.
enum Off {
    One([Relink; 1]),
    More(Vec<Relink>),
}

impl Off {
    /// Adds `link`, where a task has about `most` of them.
    fn push(&mut self, link: Relink, most: usize) {
        match self {
            Self::One([first]) => {
                // room at once: one that grows moves each again
                let mut all = Vec::with_capacity(most.max(2));
                all.extend([first.clone(), link]);
                *self = Self::More(all);
            }
            Self::More(all) => all.push(link),
        }
    }
}

impl Deref for Off {
    type Target = [Relink];

    fn deref(&self) -> &[Relink] {
        match self {
            Self::One(one) => one,
            Self::More(all) => all,
        }
    }
}

/// The last yank.
#[derive(Clone, Debug, Default)]
pub(crate) struct Yank {
    lines: Vec<YankLine>,
    /// What the clipboard was given, once the lines are others.
    text: Option<Vec<u8>>,
    /// The dependents deletes of the lines unlinked, by the id they waited
    /// for.
    links: Cut,
    /// Of one with no lines, which steps took links of it off again.
    again: Vec<Retaken>,
    owed: Vec<Owed>,
    /// The steps settled whose cuts a [`follow::Trail`] has, until the yank
    /// takes those in (`History::give`).
    takes: Vec<StepId>,
    /// The dropped steps that lost lines of it, in turn: the stamp of each,
    /// and the last one that a step had then. Of a step with a later one than
    /// the first of those, [`YankLine::lost`] counts what it did.
    lost_by: Vec<(u32, u32)>,
    early: Early,
    /// The step whose delete it was yanked with, when that may have cut a
    /// link and no other line had the id of one of its lines, until it owes
    /// a step ([`Model::hold_dropped`]): only a step owed puts a line in or
    /// lets one go, so these are the lines the delete took out.
    cut: Option<StepId>,
}

impl Yank {
    /// The yank of the tasks `ids`, in the order given, and its text.
    fn of(snap: &Snapshot, ids: &[TaskId]) -> (Self, Vec<u8>) {
        let tasks: Vec<&Task> =
            ids.iter().filter_map(|id| snap.task(*id)).collect();
        let raws: Vec<&[u8]> =
            tasks.iter().map(|task| snap.line(task).raw()).collect();
        // The yanked todo lines, by their text, each a count of its twins:
        // a line of the done file is not one of them.
        let of_todo = |task: &Task| task.source() == Source::Todo;
        let mut texts = Texts::with_room(tasks.len());
        let all = tasks.iter().zip(&raws);
        for (_, raw) in all.filter(|(task, _)| of_todo(task)) {
            texts.put(raw);
        }
        let mut had = vec![0; texts.all.len()];
        let list = snap.todo().lines.iter();
        for at in list.filter_map(|line| texts.place(line.raw())) {
            had[at] += 1;
        }
        let twins = |task, raw| {
            let at = texts.place(raw).filter(|_| of_todo(task));
            at.and_then(|at| had.get(at)).map_or(0, |n| *n)
        };
        let lines = (tasks.iter().zip(&raws))
            .map(|(task, raw)| YankLine {
                raw: snap.line(task).shared(),
                had: twins(task, raw),
                lost: None,
            })
            .collect();
        let yank = Self {
            lines,
            ..Self::default()
        };
        (yank, raws.join(&b'\n'))
    }

    /// Whether `read` is the text the clipboard was given: that of its lines,
    /// until a step owed changes those. Told without making it.
    fn is(&self, read: &[u8]) -> bool {
        if let Some(text) = &self.text {
            return text == read;
        }
        let mut lines = self.lines.iter().enumerate();
        let rest = lines.try_fold(read, |rest, (i, line)| {
            let end: &[u8] = if i == 0 { b"" } else { b"\n" };
            rest.strip_prefix(end)?.strip_prefix(&line.raw[..])
        });
        rest.is_some_and(<[u8]>::is_empty)
    }

    /// Whether it is what a step cut, followed until the step is dropped: it
    /// has no lines yet.
    const fn followed(&self) -> bool {
        self.lines.is_empty()
    }

    /// The dependents of each id. Those of the steps owed are none of
    /// them: no write, reading or turn meets a step still owed.
    fn all(&mut self) -> impl Iterator<Item = (&Arc<[u8]>, &mut Links)> {
        self.links.iter_mut()
    }

    /// Notes that the undo or redo of `step` was refused for a loop: a paste
    /// leaves off those of the links it cut or took that would be on one.
    fn loosen(&mut self, step: StepId) {
        self.all().for_each(|(_, links)| links.loosen(step));
    }

    /// The lines as lines to paste, with the dependents nothing took.
    fn to_paste(&self) -> Vec<PasteLine> {
        let mut lines: Vec<_> = (self.lines.iter())
            .map(|line| PasteLine::Own {
                raw: Arc::clone(&line.raw),
                relink: Vec::new(),
                older: Vec::new(),
                had: line.had as usize,
            })
            .collect();
        for links in self.links.values() {
            if let Some(PasteLine::Own { relink, older, .. }) =
                lines.get_mut(links.line)
            {
                (*relink, *older) = links.to_paste();
            }
        }
        lines
    }

    /// Every dependent it keeps.
    fn kept(&mut self) -> impl Iterator<Item = &mut Kept> {
        self.all().flat_map(|(_, links)| &mut links.kept)
    }

    /// Turns what the step of `write` did to the dependents it holds, and
    /// notes those that `write` gave their link back.
    fn follow(&mut self, write: &Write<'_>) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        // A new step has none to turn, and the yank may hold many.
        if write.step.rewound() {
            self.rewound(write.step.id(), || write.off());
        }
        self.gave_back(write);
    }

    /// Keeps the dependents `off` that the step `step` cut from the ids it
    /// took out, each id's with the first line of the yank that has it,
    /// whatever became of its words since.
    fn cut(&mut self, step: StepId, off: &Unlinked<'_>, past: &Past) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        let mut cutting = Cutting::new(step, off, past);
        cutting.again(&mut self.links, self.lines.is_empty());
        for (line, yanked) in self.lines.iter().enumerate() {
            // A long yank has many lines past the last one cut.
            if cutting.left == 0 {
                break;
            }
            cutting.line(&mut self.links, line, &yanked.raw);
        }
    }

    /// Turns what `step` did to the dependents it holds.
    pub(crate) fn turn(&mut self, step: StepId) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        self.all().for_each(|(_, links)| links.rewound(step));
    }

    /// Turns what `step`, undone or redone, did to the dependents it holds,
    /// and finds those that the write took the link `off` again.
    fn rewound<'a>(
        &mut self,
        step: StepId,
        off: impl Fn() -> &'a Unlinked<'a> + Copy,
    ) {
        for (id, links) in self.all() {
            links.rewound(step);
            links.found_again(id, off, step);
        }
    }

    /// Notes with each dependent a paste would be given that `write` left
    /// its line with the link, by any id that has named: it is the file's
    /// again, and the person's to take off.
    fn gave_back(&mut self, write: &Write<'_>) {
        let step = write.step.id();
        let back = Some(Turn { step, on: true });
        for (id, links) in self.all() {
            let Links {
                names, kept, older, ..
            } = links;
            let free = kept.iter_mut();
            let free = free.filter(|k| k.all_turns(older).any(Turns::usable));
            let mut free = free.peekable();
            if free.peek().is_none() {
                continue;
            }
            // Most writes leave no such line, and many yanks may ask.
            let mut all = iter::once(id).chain(&*names);
            if !all.any(|id| write.awaits(id)) {
                continue;
            }
            let named =
                |dep: &[u8]| **id == *dep || names.iter().any(|n| **n == *dep);
            let gave = |kept: &&mut Kept| {
                let now = kept.nr().and_then(|nr| write.linked().get(&nr));
                now.is_some_and(|raw| waits_for(raw, named))
            };
            let gave: Vec<_> = free.filter(gave).collect();
            for kept in gave {
                kept.each(older, Turns::usable, |turns| turns.back = back);
            }
        }
    }

    /// The paste `paste` of the yank, which made `record`, takes the
    /// dependents it was given, whether it wrote them or not. Gives what
    /// it gave each line.
    fn took(&mut self, record: &UndoRecord, paste: StepId) -> Vec<Given> {
        debug_assert!(self.settled(), "a yank follows only once settled");
        let file = todo_of(record);
        let went = went(&self.lines, &self.links, todo_changes(record));
        let (mut all, mut marks) = (Vec::new(), Vec::new());
        for (own, links) in &mut self.links {
            let cut = links.took(paste, &mut marks);
            let Some((&id, cut)) = went.get(&**own).zip(cut) else {
                continue;
            };
            let Some((most, apart)) = links.marked(id, file, &marks) else {
                continue;
            };
            let marks = Marks { cut, most, apart };
            let mut was = links.names.clone();
            let id = if *id == **own {
                Arc::clone(own)
            } else {
                was.push(Arc::clone(own));
                let id = Arc::from(id);
                links.names.push(Arc::clone(&id));
                id
            };
            all.push(Given {
                paste,
                id,
                marks,
                was,
            });
        }
        all
    }

    /// Follows them through an outside edit, which `landing` compares. What
    /// it did not keep or surely take out is lost: not written on any more.
    pub(crate) fn read(&mut self, landing: &Landing) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        let stand = |at| landing.stand(at);
        self.kept().for_each(|kept| kept.read(stand));
    }

    /// Notes that a dependent which is on no line may stand in the done file,
    /// where a write that stopped left what it was to change.
    fn unsure(&mut self) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        let stand = |at: Option<_>| at.map_or(Stand::Lost, Stand::At);
        self.kept().for_each(|kept| kept.read(stand));
    }

    /// Follows them through `write`, which `remap` follows.
    fn written(&mut self, remap: &Remap, write: &Write<'_>) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        self.kept().for_each(|kept| kept.written(remap, write));
    }
}

/// The text of `lines`.
fn joined(lines: &[YankLine]) -> Vec<u8> {
    let raws: Vec<_> = lines.iter().map(|l| &l.raw[..]).collect();
    raws.join(&b'\n')
}

/// For each id of `cut`, the id its dependents wait for once a paste of
/// `lines` wrote `changes`: its own when a line went in as a move, else the
/// last copy's.
fn went<'a>(
    lines: &'a [YankLine],
    cut: &Cut,
    changes: &'a [Change],
) -> Map<&'a [u8], &'a [u8]> {
    let mut went = room(cut.len());
    if cut.is_empty() {
        return went;
    }
    let added = changes.iter().filter(|c| c.kind == ChangeKind::Added);
    for (line, put) in lines.iter().zip(added) {
        let own = wanted_id(&line.raw, |id| cut.contains_key(id));
        let own = own.filter(|&own| went.get(own).is_none_or(|&id| id != own));
        if let Some(own) = own
            && let Some(id) = wanted_id(&put.after, |_| true)
        {
            went.insert(own, id);
        }
    }
    went
}

/// The changes `record` made to the todo file.
fn todo_changes(record: &UndoRecord) -> &[Change] {
    todo_of(record).map_or(&[], |f| &f.changes)
}

/// The todo file as `record` holds it, when it was written.
fn todo_of(record: &UndoRecord) -> Option<&FileRecord> {
    record.file(Source::Todo)
}

/// Whether the line `raw` may wait for a task. Most writes touch no line
/// that does, and to parse each to be sure is what costs.
fn may_wait(raw: &[u8]) -> bool {
    raw.windows(4).any(|w| w == b"dep:")
}

/// Has each of `yanks` with lines keep the dependents that `write` unlinked
/// from an id of them it took out, next to those it holds of other steps.
/// First a new step or a redo gives those it cut again their new name; an
/// undo cuts none again. What the undo of a paste unlinks is off by the cut
/// that the paste took it from, as `past` says.
fn keep<'y>(
    yanks: impl Iterator<Item = &'y mut Yank>,
    write: &Write<'_>,
    past: &Past,
) {
    if write.cuts() {
        let mut yanks: Vec<_> = yanks.collect();
        keep_in(&mut yanks, write, past, &mut Vec::new());
    }
}

/// Does what [`keep`] says for `yanks`. `read` is what the last cut before
/// `write` read, and then what this one did.
fn keep_in(
    yanks: &mut [&mut Yank],
    write: &Write<'_>,
    past: &Past,
    read: &mut Vec<Hashed>,
) {
    if !write.cuts() {
        return;
    }
    let step = write.step.id();
    let undo = matches!(write.step, Stepped::Rewound(_, Way::Undo));
    if !undo {
        let cutting = Cutting::new(step, write.off(), past);
        find_again(yanks, &cutting, read);
    }
    for yank in yanks.iter_mut().filter(|y| !(undo && y.followed())) {
        yank.cut(step, write.off(), past);
    }
}

/// Whether the line `raw` waits for an id that is `named`.
fn waits_for(raw: &[u8], named: impl Fn(&[u8]) -> bool + Copy) -> bool {
    raw_deps(raw).any(named)
}

/// The ids that are `wanted` which `from` waits on and `to` does not.
pub(crate) fn lost_deps<'a>(
    from: &'a [u8],
    to: &[u8],
    wanted: impl Fn(&[u8]) -> bool,
) -> impl Iterator<Item = &'a [u8]> {
    // Most lines wait for nothing once they lost one.
    let to = if may_wait(to) { to } else { &[] };
    let still: Set<_> = raw_deps(to).filter(|d| wanted(d)).collect();
    let lost = raw_deps(from);
    let mut lost = lost.filter(move |d| wanted(d) && !still.contains(d));
    // Most lines wait for one.
    let first = lost.next();
    let mut had = Set::default();
    let more = lost.filter(move |d| Some(*d) != first && had.insert(*d));
    first.into_iter().chain(more)
}

/// For each id that is `wanted`, the lines that the write of `file` took
/// `dep:` of it from, each text shared with the record.
fn unlinked_by_id(
    file: &FileRecord,
    wanted: impl Fn(&[u8]) -> bool,
) -> Unlinked<'_> {
    let mut by_id = Unlinked::default();
    let out = file.changes.iter().filter(|c| took_out(c)).count();
    let stay = file.changes.len() - out;
    let changed = |c: &&Change| c.kind == ChangeKind::Changed;
    let lines = file.changes.iter().filter(changed).filter_map(|c| {
        let before = file.pre().get(c.nr_before?.index())?;
        if !may_wait(before) {
            return None;
        }
        let nr = c.nr_after?;
        Some((before, file.post().get(nr.index())?, nr))
    });
    // many lines in a row are often one text, which is read once
    let mut read: Option<[&[u8]; 3]> = None;
    for (before, after, nr) in lines {
        let mut put = |id| {
            if by_id.is_empty() {
                // room at once: a map that grows hashes each again
                by_id.reserve(out.min(stay));
            }
            let link = Relink {
                nr: Some(nr),
                lost: false,
                loose: false,
                before: Arc::clone(before),
                after: Arc::clone(after),
                older: None,
            };
            match by_id.entry(id) {
                Entry::Vacant(of) => drop(of.insert(Off::One([link]))),
                Entry::Occupied(mut of) => {
                    of.get_mut().push(link, stay / out.max(1));
                }
            }
        };
        let same = |[b, a, _]: &[&[u8]; 3]| *b == &**before && *a == &**after;
        if let Some([.., id]) = read.filter(same) {
            put(id);
            continue;
        }
        let mut ids = 0;
        for id in lost_deps(before, after, &wanted) {
            put(id);
            ids += 1;
            read = (ids == 1).then_some([&**before, &**after, id]);
        }
    }
    by_id
}

/// What a paste puts in.
struct Pasting {
    lines: Vec<PasteLine>,
    /// The lines are the last yank's.
    used: bool,
    /// The clipboard could not be read.
    fell: bool,
}

impl Model {
    /// `yank`: copies the tasks to the clipboard and keeps them as the
    /// last yank. In VISUAL mode the selection ends.
    pub(crate) fn yank(&mut self, count: usize) -> Vec<Cmd> {
        if self.refused(Action::Yank, count) {
            return Vec::new();
        }
        let ids = self.tasks_of(count);
        let (yank, text) = Yank::of(&self.snap, &ids);
        let n = yank.lines.len();
        self.ending(&ids, |m| {
            m.clip = Some(yank);
            m.hist.either = None;
            m.message.say(Count::Yanked(n));
            true
        });
        self.copy_out(text)
    }

    /// Puts `text` on the clipboard: the terminal is asked to, and the
    /// programs that write it are run; a failure of those is noted.
    pub(crate) fn copy_out(&mut self, text: Vec<u8>) -> Vec<Cmd> {
        if let Err(e) = self.deps.clipboard.write(&text) {
            self.note(e.said().clone());
            self.message.tone = self.message.tone.max(Tone::Warning);
        }
        vec![Cmd::Copy(text)]
    }

    /// `delete`: yanks the tasks it deletes, once the delete is written, if
    /// only in part, then the lines only a step it dropped still held.
    pub(crate) fn delete_tasks(&mut self, count: usize) -> Vec<Cmd> {
        if dim(decide(Action::Delete, self, &self.summary(count))) {
            self.act(Action::Delete, count);
            return Vec::new();
        }
        let ids = self.tasks_of(count);
        let (yank, text) = Yank::of(&self.snap, &ids);
        // whether each has its id alone, asked only where a line of the list
        // waits: no other delete takes a link off
        let shares =
            |id: &TaskId| self.snap.task(*id).is_some_and(Task::shares_id);
        let lone = self.snap.any_waits() && !ids.iter().any(shares);
        // the write needs its room
        drop(ids);
        // the write is refused, or it is the first since a step was dropped
        self.settle_owed();
        let was = self.clip.replace(yank);
        let other = self.hist.either.take();
        if self.act(Action::Delete, count) {
            // What the copy says comes after why a delete stopped, and its
            // hint.
            self.show_read();
            let cut = self.hist.undo.last().filter(|_| lone);
            if let Some(yank) = &mut self.clip {
                yank.cut = cut.map(|step| step.id);
            }
            self.hold_dropped(true);
            return self.copy_out(text);
        }
        debug_assert!(
            was.as_ref().is_none_or(Yank::settled),
            "a yank made room only once settled"
        );
        (self.clip, self.hist.either) = (was, other);
        Vec::new()
    }

    /// Keeps, with the lines of the last yank that the write `step`
    /// blanked, the dependents that it unlinked; an undo or a redo turns
    /// what its step did to those kept.
    pub(crate) fn keep_links(&mut self, wrote: &Wrote<'_>) {
        let by = Write::new(wrote.record, wrote.step);
        let past = mem::take(&mut self.hist.past);
        for yank in self.yanks() {
            yank.follow(&by);
        }
        keep(self.yanks(), &by, &past);
        self.hist.past = past;
        if wrote.stands.as_ref().is_some_and(Stands::holds_more) {
            self.yanks().for_each(Yank::unsure);
        }
    }

    /// Has the yanks count the files that the write `wrote` changed.
    pub(crate) fn count_wrote(&mut self, wrote: &Wrote<'_>) {
        let of = |file| wrote.record.unwritten != Some(file);
        for yank in self.yanks() {
            yank.recount(wrote.record, of, wrote.back);
        }
    }

    /// Notes that the undo or redo of `step` was refused for a loop.
    pub(crate) fn loosen(&mut self, step: StepId) {
        self.hist.past.looped.push(step);
        self.yanks().for_each(|yank| yank.loosen(step));
    }

    /// Has the yanks follow `wrote`, if they do, to `left`, which is not
    /// shown.
    pub(crate) fn follow_unshown(
        &mut self,
        wrote: Option<&Wrote<'_>>,
        left: Snapshot,
    ) {
        let Some(wrote) = wrote else { return };
        let remap = Remap::written(wrote.record);
        let by = Write::new(wrote.record, wrote.step);
        self.yanks().for_each(|yank| yank.written(&remap, &by));
        self.keep_links(wrote);
        self.live.unshown = Some(left);
    }

    /// Reads the yanks from the list a write left that was not shown to
    /// `now`, the first reading after it.
    pub(crate) fn read_unshown(&mut self, now: Option<&Snapshot>) {
        if let Some(left) = self.live.unshown.take() {
            let landing = Landing::of(&left, now.unwrap_or(&self.snap));
            self.yanks().for_each(|yank| yank.read(&landing));
            self.live.landed = true;
        }
    }

    /// The last yank, and what the steps cut that is followed as one.
    pub(crate) fn yanks(&mut self) -> impl Iterator<Item = &mut Yank> {
        self.clip.iter_mut().chain(self.hist.kept())
    }

    /// Follows the kept dependents to their lines in a new reading, unless
    /// they stand there already.
    pub(crate) fn remap_clip(&mut self, moves: &Moves<'_>) {
        if self.live.landed {
            return;
        }
        if let Some((record, step)) = moves.wrote {
            let write = Write::new(record, step);
            self.yanks().for_each(|y| y.written(&moves.remap, &write));
        } else if let Some(landing) = &moves.landing {
            self.yanks().for_each(|yank| yank.read(landing));
        }
    }

    /// Has the yanks follow the write `by`, which stopped and which a
    /// reading not shown yet shows whole, when the todo file shown is the
    /// one it wrote over; else that reading is an outside edit to them.
    /// Tells which.
    pub(crate) fn finish_links(&mut self, by: Stepped) -> bool {
        // its record is in the history that holds these
        let taken = self.hist.kept().map(mem::take);
        let mut followed: Vec<_> = taken.collect();
        let (hist, shown) = (&self.hist, &self.snap.todo().lines);
        let over = |r: &&UndoRecord| {
            todo_of(r).is_some_and(|file| same(shown, file.pre()))
        };
        let record = hist.record_of(by).filter(over);
        if let Some(record) = record {
            let (remap, write) =
                (Remap::written(record), Write::new(record, by));
            for yank in self.clip.iter_mut().chain(&mut followed) {
                yank.written(&remap, &write);
                yank.follow(&write);
            }
            let yanks = self.clip.iter_mut().chain(&mut followed);
            keep(yanks, &write, &hist.past);
        }
        let whole = record.is_some();
        for (kept, yank) in self.hist.kept().zip(followed) {
            *kept = yank;
        }
        whole
    }

    /// Turns back what an undo or redo of `step` that stopped, given up and
    /// undone, did to the last yank: each dependent it put back is out again.
    pub(crate) fn unmake_links(&mut self, step: StepId) {
        for yank in self.yanks() {
            yank.turn(step);
            let by = |k: &&mut Kept| k.was.as_ref().map(|out| out.step);
            for kept in yank.kept().filter(|k| by(k) == Some(step)) {
                (kept.link.nr, kept.link.lost) = (None, false);
                kept.out = kept.was.take();
            }
        }
    }

    /// Lets go of where each dependent was before a write that stopped, once
    /// the step of that write is none that may be unmade any more. Gives the
    /// last it let go of: the line of the dependent, then the step and what
    /// it wrote there.
    pub(crate) fn end_unmaking(&mut self) -> Option<impl std::fmt::Debug> {
        let still = self.hist.ended()?;
        let kept = self.yanks().flat_map(Yank::kept_or_owed);
        let gone = |k: &mut Kept| k.was.take_if(|o| !still.contains(&o.step));
        kept.filter_map(|k| Some((k.link.nr, gone(k)?))).last()
    }

    /// `paste_below` and `paste_above`: puts the clipboard's lines next
    /// to the task under the cursor, in one write.
    pub(crate) fn paste_tasks(&mut self, action: Action) -> Vec<Cmd> {
        self.find_whole();
        let read = self.deps.clipboard.read().ok();
        let (ours, own) = self.settle_yank(read.as_deref());
        self.put_in(action, read, (ours, own));
        if !own {
            return Vec::new();
        }
        let text = self.clip.as_ref().map(|yank| joined(&yank.lines));
        text.map_or_else(Vec::new, |text| self.copy_out(text))
    }

    fn put_in(
        &mut self,
        action: Action,
        read: Option<Vec<u8>>,
        whose: (bool, bool),
    ) {
        let Some(source) = self.paste_source(read, whose) else {
            let none = errs::Refusal::NothingToPaste.into();
            return self.warn(Clause::Fail(none));
        };
        let place = self.paste_place(action);
        // The links go by the numbers of the list the yanks were followed to.
        let aim = self.live.unshown.as_ref().unwrap_or(&self.snap);
        let result = self.attempt(|env| {
            let env = Env {
                aim: Some(aim),
                ..env.clone()
            };
            ops::paste(&env, &source.lines, &place)
        });
        let (outcome, clock) = match result {
            Ok(done) => done,
            Err(e) => return self.fail(&e),
        };
        let first = self.first_touched(&outcome);
        if let (true, Some(yank)) = (source.used, &mut self.clip) {
            // back by this write, which is not to count them as more
            yank.lines.iter_mut().for_each(|line| line.lost = None);
        }
        self.adopt_then((outcome, clock), false, |m, wrote| {
            if let (true, Some(yank), Some((record, step))) =
                (source.used, &mut m.clip, wrote)
            {
                let given = yank.took(record, step);
                m.hist.gave(given);
                let cut = yank.cut.map(|cut| (step, cut));
                m.hist.past.pastes.extend(cut);
            }
        });
        self.again = Some(Again::Task { action, count: 0 });
        if source.fell {
            self.note(notice(Notice::Unreadable));
            self.message.tone = self.message.tone.max(Tone::Warning);
        }
        self.cursor_to(first);
    }

    /// Where the lines go: next to the task under the cursor, or about
    /// where it was, or at the end of the todo file when there is none to
    /// go next to. The task is only a position, so nothing it became can
    /// refuse a paste.
    fn paste_place(&self, action: Action) -> Place {
        let task = self.cursor_task();
        let Some(task) = task.filter(|t| t.source() != Source::Done) else {
            return Place::End;
        };
        Place::Beside {
            seen: Seen::of(&self.snap),
            at: task.nr().index(),
            below: action != Action::PasteAbove,
        }
    }

    /// What is pasted: the lines of the last yank when the clipboard is
    /// `ours`, or is to hold them as its `own` anew ([`Self::settle_yank`]),
    /// or the foreign text it holds. `None` when there is nothing to paste.
    fn paste_source(
        &self,
        read: Option<Vec<u8>>,
        (ours, own): (bool, bool),
    ) -> Option<Pasting> {
        if ours || own {
            return self.clip.as_ref().map(|y| Pasting {
                lines: y.to_paste(),
                used: true,
                fell: read.is_none() && !own,
            });
        }
        let text = read.filter(|text| !trim(text).is_empty())?;
        Some(Pasting {
            lines: vec![PasteLine::Foreign(text)],
            used: false,
            fell: false,
        })
    }
}

//! Yank and paste: the last yank, what a delete of a yanked line did to
//! its dependents, and the keys that put lines on the clipboard and
//! take them from it.

use std::{
    cell::{LazyCell, OnceCell},
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    iter,
    sync::Arc,
};

use lsty_core::{
    errs::{self, Clause, Count, Notice, Nr, Source},
    keys::Action,
    list::{Snapshot, Task, TaskId},
    ops::{
        self, Change, ChangeKind, FileRecord, Landing, PasteLine, Place,
        Relink, Seen, Stand, UndoRecord, may_name,
    },
    todotxt::{Line, trim, wanted_id},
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

mod follow;
pub(crate) mod owed;

use follow::id_words;
use owed::{Early, Owed};

/// A line of the last yank.
#[derive(Clone, Debug)]
struct YankLine {
    raw: Box<[u8]>,
    /// The todo lines that were exactly this one in the reading it was
    /// yanked from, itself included, or 1 for one a dropped step held; 0 for
    /// a line of the done file ([`PasteLine::Own`]).
    had: usize,
    /// A dropped step held it, and no paste took it since.
    lost: bool,
}

/// What a paste gave a line it put in: links a cut had left off. The undo
/// of the paste leaves them off again, by that cut and not by the paste.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    pub(crate) paste: StepId,
    /// The id the line went in with, a copy's its own.
    pub(crate) id: Vec<u8>,
    /// The cut that left them off; of several, the last, which an undo
    /// turns first.
    cut: StepId,
    /// The ids the links named before the line went in with `id`.
    was: Vec<Vec<u8>>,
}

/// The dependents that deletes of lines of the yank with one id unlinked,
/// followed through later writes. They go in with the line `line`, the
/// first of the id a delete took out, so that twins of it hold them once.
#[derive(Clone, Debug, Default)]
struct Links {
    line: usize,
    /// The other ids the links have named: those before a paste put the
    /// line in as a copy, and those of its copies.
    names: Vec<Vec<u8>>,
    kept: Vec<Kept>,
}

impl Links {
    /// Keeps `new`, the dependents a step unlinked. One whose cut nothing
    /// took yet is the same dependent, cut again: the new cut takes the
    /// older link, as a paste does, until it is undone.
    fn cut(&mut self, new: impl ExactSizeIterator<Item = Kept>) {
        let mut older: HashMap<Nr, &mut Kept> = (self.kept.iter_mut())
            .filter(|k| k.uncut())
            .filter_map(|k| Some((k.link.nr?, k)))
            .collect();
        let mut kept = Vec::with_capacity(new.len());
        for new in new {
            let nr = new.link.nr.filter(|_| new.paste.is_none());
            if let Some(old) = nr.and_then(|nr| older.remove(&nr)) {
                // one taken by its own cut would never end `to_paste`
                debug_assert_ne!(old.cut.step, new.cut.step);
                old.paste = Some(new.cut);
            }
            kept.push(new);
        }
        self.kept.reserve_exact(kept.len());
        self.kept.append(&mut kept);
    }

    /// Whether the step `step`, which may be the last, cut or took some, or
    /// gave a link back.
    fn by(&self, step: StepId) -> bool {
        self.kept.iter().rev().any(|kept| kept.by(step))
    }

    /// Keeps `new`, the dependents the undo of the paste of `from` unlinked,
    /// as those of the cut that paste took them from.
    fn unpasted(&mut self, new: &[Relink], from: &Given) {
        self.names.extend(from.was.clone());
        self.kept.extend(new.iter().cloned().map(|link| Kept {
            link,
            cut: Turn {
                step: from.cut,
                on: true,
            },
            paste: Some(Turn {
                step: from.paste,
                on: false,
            }),
            back: None,
            out: None,
            was: None,
        }));
    }

    /// Finds the dependents that the undo or redo `step` took the link `off`
    /// again, where an outside edit had lost them: the write names their
    /// lines anew. One surely gone comes last, on a line no other has.
    fn found_again<'a>(
        &mut self,
        id: &[u8],
        off: impl Fn() -> &'a Unlinked,
        step: StepId,
    ) {
        let ours = self.kept.iter_mut();
        let ours = ours.filter(|k| k.usable() && k.by(step));
        let (mut lost, held): (Vec<_>, Vec<_>) =
            ours.partition(|k| k.link.nr.is_none());
        // Most writes lose none.
        if lost.is_empty() {
            return;
        }
        let mut held: HashSet<_> = held.iter().map(|k| k.link.nr).collect();
        let mut free: HashMap<_, VecDeque<_>> = HashMap::new();
        let off = off();
        let names = self.names.iter().map(Vec::as_slice);
        let took = iter::once(id).chain(names).filter_map(|id| off.get(id));
        for link in took.flatten().filter(|l| held.insert(l.nr)) {
            free.entry(&link.after).or_default().push_back(link.nr);
        }
        lost.sort_by_key(|k| !k.link.lost);
        for kept in lost {
            let on = free.get_mut(&kept.link.after);
            if let Some(nr) = on.and_then(VecDeque::pop_front) {
                (kept.link.nr, kept.link.lost) = (nr, false);
                kept.out = None;
            }
        }
    }

    /// The links a paste is given, each with the older links of its
    /// dependent that later cuts took, last cut first.
    fn to_paste(&self) -> impl Iterator<Item = Relink> {
        let taken: HashMap<(StepId, Nr), &Kept> = (self.kept.iter())
            .filter_map(|k| Some(((k.paste?.step, k.link.nr?), k)))
            .collect();
        let usable = self.kept.iter().filter(|k| k.usable());
        usable.map(move |kept| {
            let mut link = kept.to_paste();
            let (mut at, mut by) = (&mut link, kept);
            while let Some(&old) =
                (by.link.nr).and_then(|nr| taken.get(&(by.cut.step, nr)))
            {
                at = at.older.insert(Box::new(old.link.clone()));
                by = old;
            }
            link
        })
    }
}

/// A dependent a delete unlinked, as the delete found and left it, with
/// the writes that touched it, each by its step: an undo or a redo of a
/// step turns what it did. It is pasted while the cut that unlinked it
/// stands and no paste that took it does, nor a later cut that did, nor a
/// step that gave the link back.
#[derive(Clone, Debug)]
struct Kept {
    link: Relink,
    cut: Turn,
    /// The paste, or the later cut, that took it.
    paste: Option<Turn>,
    /// The other step after the cut that gave the link back.
    back: Option<Turn>,
    /// Where it is while a write of the list has its line out.
    out: Option<Box<Out>>,
    /// Where it was before an undo or redo that stopped put it back: there
    /// it is again once that write is given up and undone.
    was: Option<Box<Out>>,
}

/// A step and whether what it did stands: each undo or redo of it turns
/// that.
#[derive(Clone, Copy, Debug)]
struct Turn {
    step: StepId,
    on: bool,
}

/// A dependent whose line the step `step` took out. The next undo or redo
/// of that step puts it back on a line it writes as `text`: the `rank`-th
/// of the lines it took out with that text. That rewind puts back every
/// line the step took out, or nothing, since an undo or redo is refused
/// whole.
#[derive(Clone, Debug)]
struct Out {
    step: StepId,
    text: Vec<u8>,
    rank: usize,
    /// An outside edit came while it was out, which may have put it
    /// elsewhere.
    edited: bool,
    /// The steps whose write, undo or redo may have brought it back, each
    /// until it is turned again; one the history drops stays.
    brought: Vec<StepId>,
}

impl Kept {
    /// Whether a paste is given it.
    fn usable(&self) -> bool {
        self.uncut() && !self.back.is_some_and(|b| b.on)
    }

    /// Whether the cut stands and nothing took it, whoever has the link now.
    fn uncut(&self) -> bool {
        self.cut.on && !self.paste.is_some_and(|p| p.on)
    }

    /// The link as a paste takes it: while its line is out (on no line),
    /// gone, or changed since when an outside edit came meanwhile.
    fn to_paste(&self) -> Relink {
        let mut link = self.link.clone();
        if let Some(out) = &self.out {
            link.lost |= out.edited || !out.brought.is_empty();
        }
        link
    }

    /// Whether the step `step` cut it, took it or gave it back.
    fn by(&self, step: StepId) -> bool {
        self.cut_or_took(step) || self.back.is_some_and(|b| b.step == step)
    }

    /// Whether the step `step` cut it or took it.
    fn cut_or_took(&self, step: StepId) -> bool {
        self.cut.step == step || self.paste.is_some_and(|p| p.step == step)
    }

    /// Turns what the step `step` did, at an undo or a redo of it.
    fn rewound(&mut self, step: StepId) {
        for turn in iter::once(&mut self.cut)
            .chain(&mut self.paste)
            .chain(&mut self.back)
        {
            turn.on ^= turn.step == step;
        }
    }

    /// Follows it through what another hand did: `stand` tells where the todo
    /// line at an index is since, and what one on no line is.
    fn read(&mut self, stand: impl Fn(Option<usize>) -> Stand) {
        if let Some(out) = &mut self.out {
            out.edited |= stand(None) == Stand::Lost;
            return;
        }
        let link = &mut self.link;
        match stand(link.nr.map(Nr::index)) {
            Stand::At(index) => link.nr = Nr::from_index(index),
            s @ (Stand::Gone | Stand::Lost) => {
                link.lost |= s == Stand::Lost;
                link.nr = None;
            }
        }
    }

    /// Follows it through `write`, a write of the list, which `remap`
    /// follows.
    fn written(&mut self, remap: &Remap, write: &Write<'_>) {
        // that of an earlier write of the step says nothing of this one
        self.was.take_if(|out| out.step == write.step.id());
        if let Some(out) = &mut self.out {
            if write.step.id() != out.step {
                out.passed(write);
            } else if let Some(back) = write.filled(&out.text, out.rank) {
                self.link.nr = Some(back);
                self.was = self.out.take().filter(|_| write.stopped);
            }
            return;
        }
        let Some(nr) = self.link.nr else {
            return;
        };
        let at = crate::track::Place {
            source: Source::Todo,
            nr,
        };
        self.link.nr = remap.track(at).map(|at| at.nr);
        if self.link.nr.is_none() {
            self.out = Out::of(write, nr).map(Box::new);
        }
    }
}

impl Out {
    /// The dependent `write` took out from the line `nr`, if it did.
    fn of(write: &Write<'_>, nr: Nr) -> Option<Self> {
        let (text, rank) = write.taken(nr)?;
        Some(Self {
            step: write.step.id(),
            text: text.to_vec(),
            rank,
            edited: false,
            brought: Vec::new(),
        })
    }

    /// Follows it through `write`, a write of the list other than the undo
    /// or redo that puts it back. What the undo of a later step than the
    /// one that took it out gives back stood while it was out, so it is not
    /// this line.
    fn passed(&mut self, write: &Write<'_>) {
        let id = write.step.id();
        let undo = write.step == Stepped::Rewound(id, Way::Undo);
        let later = undo && id > self.step;
        if write.step.rewound()
            && let Some(at) = self.brought.iter().position(|by| *by == id)
        {
            self.brought.remove(at);
        } else if !later && write.brings(&self.text) {
            self.brought.push(id);
        }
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
    off: OnceCell<Unlinked>,
    /// The lines it left that may wait for a task, by their number.
    linked: OnceCell<BTreeMap<Nr, &'a [u8]>>,
    /// The ids those may wait for.
    awaited: OnceCell<HashSet<&'a [u8]>>,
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

    fn off(&self) -> &Unlinked {
        self.off.get_or_init(|| {
            // A new write takes off only links to the lines it takes out: of
            // a few ids, no other link of a long line is looked at.
            let few = 8;
            let out = LazyCell::new(|| {
                let out = self.changes.iter().filter(|c| took_out(c));
                let ids = out.flat_map(|c| id_words(&c.before));
                ids.take(few + 1).collect::<Vec<_>>()
            });
            let all = self.step.rewound();
            let wanted =
                |id: &[u8]| all || out.len() > few || out.contains(&id);
            let off = self.file.map(|file| unlinked_by_id(file, wanted));
            off.unwrap_or_default()
        })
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
            let mut counts: HashMap<&[u8], isize> = HashMap::new();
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
type Unlinked = HashMap<Vec<u8>, Vec<Relink>>;

/// The last yank: the text put on the clipboard and its lines.
#[derive(Clone, Debug, Default)]
pub(crate) struct Yank {
    text: Vec<u8>,
    lines: Vec<YankLine>,
    /// The dependents deletes of the lines unlinked, by the id they waited
    /// for.
    links: HashMap<Vec<u8>, Links>,
    owed: Vec<Owed>,
    early: Early,
    /// The step whose delete it was yanked with, when that may have cut a
    /// link and no other line had the id of one of its lines, until it owes
    /// a step ([`Model::hold_dropped`]): only a step owed puts a line in or
    /// lets one go, so these are the lines the delete took out.
    cut: Option<StepId>,
}

impl Yank {
    /// The yank of the tasks `ids`, in the order given.
    fn of(snap: &Snapshot, ids: &[TaskId]) -> Self {
        let tasks: Vec<&Task> =
            ids.iter().filter_map(|id| snap.task(*id)).collect();
        let raws: Vec<&[u8]> =
            tasks.iter().map(|task| snap.line(task).raw()).collect();
        // The yanked todo lines, by their text, each a count of its twins:
        // a line of the done file is not one of them.
        let counted = |task: &Task| {
            (task.source() == Source::Todo).then(|| snap.line(task).raw())
        };
        let mut had: HashMap<&[u8], usize> = (tasks.iter())
            .filter_map(|task| counted(task))
            .map(|raw| (raw, 0))
            .collect();
        for line in &snap.todo().lines {
            if let Some(n) = had.get_mut(line.raw()) {
                *n += 1;
            }
        }
        let lines = (tasks.iter().zip(&raws))
            .map(|(task, raw)| YankLine {
                raw: (*raw).into(),
                had: counted(task).map_or(0, |raw| had[raw]),
                lost: false,
            })
            .collect();
        Self {
            text: raws.join(&b'\n'),
            lines,
            ..Self::default()
        }
    }

    /// Lets go of the dependents the step `step` cut or took: they closed
    /// the loop its undo or redo was refused for.
    pub(crate) fn forget(&mut self, step: StepId) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        for (_, links) in self.all() {
            links.kept.retain(|kept| !kept.cut_or_took(step));
        }
    }

    /// The dependents of each id. Those of the steps owed are none of
    /// them: no write, reading or turn meets a step still owed.
    fn all(&mut self) -> impl Iterator<Item = (&Vec<u8>, &mut Links)> {
        self.links.iter_mut()
    }

    /// The lines as lines to paste, with the dependents nothing took.
    fn to_paste(&self) -> Vec<PasteLine> {
        let mut lines: Vec<_> = (self.lines.iter())
            .map(|line| PasteLine::Own {
                raw: line.raw.to_vec(),
                relink: Vec::new(),
                had: line.had,
            })
            .collect();
        for links in self.links.values() {
            if let Some(PasteLine::Own { relink, .. }) =
                lines.get_mut(links.line)
            {
                let free = links.kept.iter().filter(|k| k.usable());
                relink.reserve_exact(free.count());
                relink.extend(links.to_paste());
            }
        }
        lines
    }

    /// Every dependent it keeps.
    fn kept(&mut self) -> impl Iterator<Item = &mut Kept> {
        self.all().flat_map(|(_, links)| &mut links.kept)
    }

    /// Keeps the dependents that `write` unlinked from an id with lines of
    /// the yank among those it took out, next to those it holds of other
    /// steps. An undo or a redo turns what its step did to those it holds of
    /// it, and keeps none again; a new step did nothing to them yet. What
    /// the undo of a paste unlinks is off by the cut that the paste took it
    /// from, as `given` says.
    fn keep(&mut self, write: &Write<'_>, given: &[Given]) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        let step = write.step.id();
        // A new step has none to turn, and the yank may hold many.
        if write.step.rewound() {
            self.rewound(step, || write.off());
        }
        self.gave_back(write);
        // A write that takes lines out takes off only links to those.
        if write.changes.iter().any(took_out) {
            self.cut(step, write.off(), given);
        }
    }

    /// Keeps the dependents `off` that the step `step` cut from the ids it
    /// took out, each id's with the first line of the yank that has it,
    /// whatever became of its words since.
    fn cut(&mut self, step: StepId, off: &Unlinked, given: &[Given]) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        let ours = given.iter().filter(|g| g.paste == step);
        let given: HashMap<_, _> = ours.map(|g| (&g.id, g)).collect();
        let mut left = off.len();
        for (line, yanked) in self.lines.iter().enumerate() {
            // A long yank has many lines past the last one cut.
            if left == 0 {
                break;
            }
            let id = wanted_id(&yanked.raw, |id| off.contains_key(id));
            let Some((id, new)) = id.and_then(|id| off.get_key_value(id))
            else {
                continue;
            };
            let links =
                self.links.entry(id.clone()).or_insert_with(|| Links {
                    line,
                    names: Vec::new(),
                    kept: Vec::new(),
                });
            // a twin before it may have just taken them
            if links.by(step) {
                continue;
            }
            left -= 1;
            if let Some(from) = given.get(id) {
                links.unpasted(new, from);
            } else {
                links.cut(new.iter().cloned().map(|link| Kept {
                    link,
                    cut: Turn { step, on: true },
                    paste: None,
                    back: None,
                    out: None,
                    was: None,
                }));
            }
        }
    }

    /// Turns what `step` did to the dependents it holds.
    pub(crate) fn turn(&mut self, step: StepId) {
        debug_assert!(self.settled(), "a yank follows only once settled");
        self.kept().for_each(|kept| kept.rewound(step));
    }

    /// Turns what `step`, undone or redone, did to the dependents it holds,
    /// and finds those that the write took the link `off` again.
    fn rewound<'a>(
        &mut self,
        step: StepId,
        off: impl Fn() -> &'a Unlinked + Copy,
    ) {
        for (id, links) in self.all() {
            links.kept.iter_mut().for_each(|k| k.rewound(step));
            links.found_again(id, off, step);
        }
    }

    /// Notes with each dependent a paste would be given that `write` left
    /// its line with the link, by any id that has named: it is the file's
    /// again, and the person's to take off.
    fn gave_back(&mut self, write: &Write<'_>) {
        let step = write.step.id();
        for (id, Links { names, kept, .. }) in self.all() {
            let mut free = kept.iter_mut().filter(|k| k.usable()).peekable();
            if free.peek().is_none() {
                continue;
            }
            // Most writes leave no such line, and many yanks may ask.
            let mut all = iter::once(id).chain(&*names);
            if !all.any(|id| write.awaits(id)) {
                continue;
            }
            let named =
                |dep: &[u8]| id == dep || names.iter().any(|n| n == dep);
            let gave = |kept: &&mut Kept| {
                let now = kept.link.nr.and_then(|nr| write.linked().get(&nr));
                now.is_some_and(|raw| waits_for(raw, named))
            };
            for kept in free.filter(gave) {
                kept.back = Some(Turn { step, on: true });
            }
        }
    }

    /// The paste `paste` of the yank, which wrote `changes`, takes the
    /// dependents it was given, whether it wrote them or not. Gives what
    /// it gave each line.
    fn took(&mut self, changes: &[Change], paste: StepId) -> Vec<Given> {
        debug_assert!(self.settled(), "a yank follows only once settled");
        self.lines.iter_mut().for_each(|line| line.lost = false);
        let mut went = self.went(changes);
        let mut all = Vec::new();
        for (own, links) in &mut self.links {
            let ours = |k: &&mut Kept| k.usable() || k.by(paste);
            let cuts = links.kept.iter_mut().filter(ours).map(|kept| {
                kept.paste = Some(Turn {
                    step: paste,
                    on: true,
                });
                kept.cut.step
            });
            let Some(cut) = cuts.max() else {
                continue;
            };
            all.extend(went.remove(own).map(|id| {
                let was = iter::once(own).chain(&links.names);
                let was = was.cloned().collect();
                links.names.push(id.clone());
                Given {
                    paste,
                    id,
                    cut,
                    was,
                }
            }));
        }
        all
    }

    /// For each id the yank holds links of, the id its dependents wait for
    /// once a paste wrote `changes`: its own when a line went in as a move,
    /// else the last copy's.
    fn went(&self, changes: &[Change]) -> HashMap<Vec<u8>, Vec<u8>> {
        let mut went = HashMap::new();
        if self.links.is_empty() {
            return went;
        }
        let added = changes.iter().filter(|c| c.kind == ChangeKind::Added);
        for (line, put) in self.lines.iter().zip(added) {
            let own = wanted_id(&line.raw, |id| self.links.contains_key(id));
            let own =
                own.filter(|&own| went.get(own).is_none_or(|id| id != own));
            if let Some(own) = own
                && let Some(id) = wanted_id(&put.after, |_| true)
            {
                went.insert(own.to_vec(), id.to_vec());
            }
        }
        went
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

/// Whether the line `raw` waits for an id that is `named`.
fn waits_for(raw: &[u8], named: impl Fn(&[u8]) -> bool + Copy) -> bool {
    may_name(raw, named) && Line::parse(raw).deps().any(named)
}

/// The ids that are `wanted` which `from` waits on and `to` does not.
pub(crate) fn lost_deps(
    from: &[u8],
    to: &[u8],
    wanted: impl Fn(&[u8]) -> bool,
) -> Vec<Vec<u8>> {
    if !may_name(from, &wanted) {
        return Vec::new();
    }
    let from = Line::parse(from);
    let to = may_name(to, &wanted).then(|| Line::parse(to));
    let still = to.iter().flat_map(Line::deps).filter(|d| wanted(d));
    let mut still: HashSet<_> = still.collect();
    (from.deps())
        // asked first: a full set grows before it finds one it has
        .filter(|d| wanted(d) && !still.contains(d) && still.insert(d))
        .map(<[u8]>::to_vec)
        .collect()
}

/// For each id that is `wanted`, the lines that the write of `file` took
/// `dep:` of it from, each text shared with the record.
fn unlinked_by_id(
    file: &FileRecord,
    wanted: impl Fn(&[u8]) -> bool,
) -> Unlinked {
    let mut by_id: Unlinked = HashMap::new();
    let lines = file.changes.iter().filter(|c| unlinks(c)).filter_map(|c| {
        let before = file.pre().get(c.nr_before?.index())?;
        let nr = c.nr_after?;
        Some((before, file.post().get(nr.index())?, nr))
    });
    for (before, after, nr) in lines {
        for id in lost_deps(before, after, &wanted) {
            by_id.entry(id).or_default().push(Relink {
                nr: Some(nr),
                lost: false,
                before: Arc::clone(before),
                after: Arc::clone(after),
                older: None,
            });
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
        let yank = Yank::of(&self.snap, &ids);
        let (text, n) = (yank.text.clone(), yank.lines.len());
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
        let yank = Yank::of(&self.snap, &ids);
        let text = yank.text.clone();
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
        let given = std::mem::take(&mut self.hist.given);
        if let Some(yank) = &mut self.clip {
            yank.keep(&by, &given);
        }
        for yank in self.hist.kept() {
            yank.keep(&by, &given);
        }
        self.hist.given = given;
        if wrote.stands.as_ref().is_some_and(Stands::holds_more) {
            self.yanks().for_each(Yank::unsure);
        }
    }

    /// The last yank, and what the steps cut that is followed as one.
    fn yanks(&mut self) -> impl Iterator<Item = &mut Yank> {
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
        let taken = self.hist.kept().map(std::mem::take);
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
                yank.keep(&write, &hist.given);
            }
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
        let settled = self.settle_yank(read.as_deref());
        self.put_in(action, read, settled);
        if !settled {
            return Vec::new();
        }
        let text = self.clip.as_ref().map(|y| y.text.clone());
        text.map_or_else(Vec::new, |text| self.copy_out(text))
    }

    fn put_in(&mut self, action: Action, read: Option<Vec<u8>>, own: bool) {
        let Some(source) = self.paste_source(read, own) else {
            let none = errs::Refusal::NothingToPaste.into();
            return self.warn(Clause::Fail(none));
        };
        let place = self.paste_place(action);
        let result =
            self.attempt(|env| ops::paste(env, &source.lines, &place));
        let (outcome, clock) = match result {
            Ok(done) => done,
            Err(e) => return self.fail(&e),
        };
        let first = self.first_touched(&outcome);
        self.adopt_then((outcome, clock), false, |m, wrote| {
            if let (true, Some(yank), Some((record, step))) =
                (source.used, &mut m.clip, wrote)
            {
                let given = yank.took(todo_changes(record), step);
                m.hist.gave(given);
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

    /// What is pasted: the lines of the last yank, whatever the clipboard
    /// holds when it is its `own` anew, or the foreign text of the
    /// clipboard. `None` when there is nothing to paste.
    fn paste_source(
        &self,
        read: Option<Vec<u8>>,
        own: bool,
    ) -> Option<Pasting> {
        let yanked = |fell| {
            self.clip.as_ref().map(|y| Pasting {
                lines: y.to_paste(),
                used: true,
                fell,
            })
        };
        if own {
            return yanked(false);
        }
        let Some(text) = read else {
            return yanked(true);
        };
        if self.clip.as_ref().is_some_and(|y| y.text == text) {
            return yanked(false);
        }
        if trim(&text).is_empty() {
            return None;
        }
        Some(Pasting {
            lines: vec![PasteLine::Foreign(text)],
            used: false,
            fell: false,
        })
    }
}

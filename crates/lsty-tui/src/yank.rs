//! Yank and paste: the last yank, what a delete of a yanked line did to
//! its dependents, and the keys that put lines on the clipboard and
//! take them from it.

use std::{
    cell::{LazyCell, OnceCell},
    collections::{HashMap, HashSet, VecDeque},
};

use lsty_core::{
    errs::{self, Clause, Count, Notice, Nr, Source},
    keys::Action,
    list::{Snapshot, Task, TaskId},
    ops::{
        self, Change, ChangeKind, Landing, PasteLine, Place, Relink, Seen,
        Stand,
    },
    todotxt::{Line, trim},
};

use crate::{
    hints::dim,
    history::{Again, StepId, Way},
    insert::first_touched,
    messages::{Tone, notice},
    model::Model,
    msg::Cmd,
    press::decide,
    track::{Moves, Remap, Stepped, walked},
};

/// A line of the last yank, and the dependents a delete of it unlinked.
#[derive(Clone, Debug)]
struct YankLine {
    raw: Vec<u8>,
    /// The todo lines that were exactly this one in the reading it was
    /// yanked from, itself included; 0 for a line of the done file
    /// ([`PasteLine::Own`]).
    had: usize,
    /// The dependents a delete unlinked, followed through later writes.
    links: Vec<Kept>,
}

impl YankLine {
    /// Finds the dependents that the undo or redo `step` took the link `off`
    /// again, where an outside edit had lost them: the write names their
    /// lines anew. One surely gone comes last, on a line no other has.
    fn found_again(&mut self, names: &Names, off: &Unlinked, step: StepId) {
        let ours = self.links.iter_mut().filter(|k| k.by(step));
        let (mut lost, held): (Vec<_>, Vec<_>) =
            ours.partition(|k| k.link.nr.is_none());
        // Most writes lose none, and a name is parsed.
        if lost.is_empty() {
            return;
        }
        let mut held: HashSet<_> = held.iter().map(|k| k.link.nr).collect();
        let mut free: HashMap<_, VecDeque<_>> = HashMap::new();
        let names = names_of(&self.raw, names);
        let took = names.iter().filter_map(|id| off.get(id));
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
}

/// What a paste gave a line it put in: links a cut had left off. The undo
/// of the paste leaves them off again, by that cut and not by the paste.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    pub(crate) paste: StepId,
    /// The id the line went in with, a copy's its own.
    id: Vec<u8>,
    /// The cut that left them off; of several, the last, which an undo
    /// turns first.
    cut: StepId,
    /// The ids the links named before the line went in with `id`.
    was: Vec<Vec<u8>>,
}

/// A dependent a delete unlinked, as the delete found and left it. The
/// last step that stands and changed its link decides: a paste is given it
/// while that is the cut, and not once a later step took it (a paste) or
/// gave the link back. An undo or a redo of either step turns that.
#[derive(Clone, Debug)]
struct Kept {
    link: Relink,
    cut: Turn,
    /// The step after the cut that took it or gave the link back.
    back: Option<Turn>,
    /// Where it is while a write of the list has its line out.
    out: Option<Box<Out>>,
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
        self.cut.on && !self.back.is_some_and(|b| b.on)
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
        std::iter::once(&self.cut)
            .chain(&self.back)
            .any(|turn| turn.step == step)
    }

    /// Turns what the step `step` did, at an undo or a redo of it.
    fn rewound(&mut self, step: StepId) {
        for turn in std::iter::once(&mut self.cut).chain(&mut self.back) {
            turn.on ^= turn.step == step;
        }
    }

    /// Follows it through an outside edit, which `landing` compares.
    fn read(&mut self, landing: &Landing) {
        if let Some(out) = &mut self.out {
            out.edited |= landing.stand(None) == Stand::Lost;
            return;
        }
        let link = &mut self.link;
        match landing.stand(link.nr.map(Nr::index)) {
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
        if let Some(out) = &mut self.out {
            if write.step.id() != out.step {
                out.passed(write);
            } else if let Some(back) = write.filled(&out.text, out.rank) {
                self.link.nr = Some(back);
                self.out = None;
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
    changes: &'a [Change],
    step: Stepped,
    /// The lines it took out, in order, as a record lists them, each with
    /// its rank among those with its text.
    taken: OnceCell<Vec<(&'a Change, usize)>>,
    /// The blank lines it filled, by the text, then in order.
    filled: OnceCell<Vec<&'a Change>>,
    /// The texts it put on more lines than it took them from, by length,
    /// then in order: most are passed over without a comparison.
    more: OnceCell<Vec<&'a [u8]>>,
}

impl<'a> Write<'a> {
    const fn new(changes: &'a [Change], step: Stepped) -> Self {
        Self {
            changes,
            step,
            taken: OnceCell::new(),
            filled: OnceCell::new(),
            more: OnceCell::new(),
        }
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

/// The other ids the links of a line have named, by its own: those before a
/// paste put it in as a copy, and those of its copies.
type Names = HashMap<Vec<u8>, Vec<Vec<u8>>>;

/// For each id, the lines a write took `dep:` of it from.
type Unlinked = HashMap<Vec<u8>, Vec<Relink>>;

/// The last yank: the text put on the clipboard and its lines.
#[derive(Clone, Debug)]
pub(crate) struct Yank {
    text: Vec<u8>,
    lines: Vec<YankLine>,
    names: Names,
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
                raw: raw.to_vec(),
                had: counted(task).map_or(0, |raw| had[raw]),
                links: Vec::new(),
            })
            .collect();
        Self {
            text: raws.join(&b'\n'),
            lines,
            names: HashMap::new(),
        }
    }

    /// The lines as lines to paste, with the dependents nothing took.
    fn to_paste(&self) -> Vec<PasteLine> {
        self.lines
            .iter()
            .map(|line| {
                let free = line.links.iter().filter(|k| k.usable());
                let mut relink = Vec::with_capacity(free.clone().count());
                relink.extend(free.map(Kept::to_paste));
                PasteLine::Own {
                    raw: line.raw.clone(),
                    relink,
                    had: line.had,
                }
            })
            .collect()
    }

    /// Keeps with the blanked lines of `changes`, the write `step`, that
    /// are in the yank, the dependents that the changes unlinked, next to
    /// those it holds of other steps. An undo or a redo turns what its step
    /// did to those it holds of it, and keeps none again; a new step did
    /// nothing to them yet. What the undo of a paste unlinks is off by the
    /// cut that the paste took it from, as `given` says.
    fn keep(&mut self, changes: &[Change], step: Stepped, given: &[Given]) {
        let unlinked = unlinked_by_id(changes);
        // A new step has none to turn, and the yank may hold many.
        if step.rewound() {
            for line in &mut self.lines {
                line.links.iter_mut().for_each(|k| k.rewound(step.id()));
                line.found_again(&self.names, &unlinked, step.id());
            }
        }
        self.gave_back(changes, step.id());
        // Most writes unlink none, and each line they took out is parsed.
        if unlinked.is_empty() {
            return;
        }
        let mut queued = queued(changes, &unlinked);
        let ours = given.iter().filter(|g| g.paste == step.id());
        let given: HashMap<_, _> = ours.map(|g| (&g.id, g)).collect();
        let fresh =
            |l: &&mut YankLine| !l.links.iter().any(|k| k.by(step.id()));
        for line in self.lines.iter_mut().filter(fresh) {
            let next = queued
                .get_mut(line.raw.as_slice())
                .and_then(VecDeque::pop_front);
            let Some(links) = next else {
                continue;
            };
            let from = id_of(&line.raw).and_then(|id| given.get(&id));
            if let Some(from) = from {
                let names = self.names.entry(from.id.clone()).or_default();
                names.extend(from.was.clone());
            }
            line.links.extend(links.iter().map(|link| Kept {
                link: link.clone(),
                cut: Turn {
                    step: from.map_or_else(|| step.id(), |g| g.cut),
                    on: true,
                },
                back: from.map(|g| Turn {
                    step: g.paste,
                    on: false,
                }),
                out: None,
            }));
        }
    }

    /// Notes with each dependent a paste would be given that `changes`, the
    /// write `step`, left its line with the link, by any id that has named:
    /// it is the file's again, and the person's to take off.
    fn gave_back(&mut self, changes: &[Change], step: StepId) {
        let linked = changes.iter().filter(|c| may_wait(&c.after));
        let wrote: HashMap<_, _> =
            linked.map(|c| (c.nr_after, &c.after)).collect();
        if wrote.is_empty() {
            return;
        }
        for line in &mut self.lines {
            let names = LazyCell::new(|| names_of(&line.raw, &self.names));
            let gave = |kept: &&mut Kept| {
                let now = wrote.get(&kept.link.nr);
                now.is_some_and(|raw| waits_for(raw, &names))
            };
            let free = line.links.iter_mut().filter(|k| k.usable());
            for kept in free.filter(gave) {
                kept.back = Some(Turn { step, on: true });
            }
        }
    }

    /// The paste `paste` of the yank, which wrote `changes`, takes the
    /// dependents it was given, whether it wrote them or not. Gives what
    /// it gave each line.
    fn took(&mut self, changes: &[Change], paste: StepId) -> Vec<Given> {
        let added = changes.iter().filter(|c| c.kind == ChangeKind::Added);
        let mut all = Vec::new();
        for (line, put) in self.lines.iter_mut().zip(added) {
            let ours = |k: &&mut Kept| k.usable() || k.by(paste);
            let cuts = line.links.iter_mut().filter(ours).map(|kept| {
                kept.back = Some(Turn {
                    step: paste,
                    on: true,
                });
                kept.cut.step
            });
            // Most lines have none, and an id is parsed.
            let Some(cut) = cuts.max() else {
                continue;
            };
            let ids = id_of(&line.raw).zip(id_of(&put.after));
            all.extend(ids.map(|(own, id)| {
                let was = names_of(&line.raw, &self.names);
                self.names.entry(own).or_default().push(id.clone());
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

    /// Follows the kept dependents to their lines in a new reading. What an
    /// outside edit did not keep or surely take out is lost: not written
    /// on any more.
    fn follow(&mut self, moves: &Moves<'_>) {
        let write = moves
            .wrote
            .map(|(record, step)| Write::new(todo_changes(record), step));
        let links = self.lines.iter_mut().flat_map(|l| &mut l.links);
        for kept in links {
            if let Some(write) = &write {
                kept.written(&moves.remap, write);
            } else if let Some(landing) = &moves.landing {
                kept.read(landing);
            }
        }
    }
}

/// The changes `record` made to the todo file.
fn todo_changes(record: &ops::UndoRecord) -> &[Change] {
    let todo = record.files.iter().find(|f| f.source == Source::Todo);
    todo.map_or(&[], |f| &f.changes)
}

/// The unlinked dependents of lines, by the text the lines had.
type Queued<'a> = HashMap<&'a [u8], VecDeque<&'a Vec<Relink>>>;

/// The dependents that `changes` unlinked from each blanked or removed line,
/// by the text it had, in the order of the changes.
fn queued<'a>(changes: &'a [Change], unlinked: &'a Unlinked) -> Queued<'a> {
    let mut queued = Queued::new();
    for change in changes.iter().filter(|c| took_out(c)) {
        if let Some(links) =
            id_of(&change.before).and_then(|id| unlinked.get(&id))
        {
            queued
                .entry(change.before.as_slice())
                .or_default()
                .push_back(links);
        }
    }
    queued
}

/// The id of the line `raw`, when it has one.
fn id_of(raw: &[u8]) -> Option<Vec<u8>> {
    Line::parse(raw).tags().id.map(<[u8]>::to_vec)
}

/// The ids the links of the line `raw` have named, `others` next to its own.
fn names_of(raw: &[u8], others: &Names) -> Vec<Vec<u8>> {
    let own = id_of(raw);
    let others = own.as_ref().and_then(|id| others.get(id));
    let others = others.into_iter().flatten().cloned();
    others.chain(own.clone()).collect()
}

/// Whether the line `raw` may wait for a task. Most writes touch no line
/// that does, and to parse each to be sure is what costs.
fn may_wait(raw: &[u8]) -> bool {
    raw.windows(4).any(|w| w == b"dep:")
}

/// Whether the line `raw` waits for one of `ids`.
fn waits_for(raw: &[u8], ids: &[Vec<u8>]) -> bool {
    let line = Line::parse(raw);
    let deps = line.tags().deps;
    ids.iter().any(|id| deps.contains(&id.as_slice()))
}

/// The ids that `from` waits on and `to` does not.
pub(crate) fn lost_deps(from: &[u8], to: &[u8]) -> Vec<Vec<u8>> {
    let (from, to) = (Line::parse(from), Line::parse(to));
    let (had, still) = (from.tags(), to.tags());
    let (had, still) = (had.distinct_deps(), still.distinct_deps());
    had.iter()
        .filter(|d| !still.contains(d))
        .map(|d| d.to_vec())
        .collect()
}

/// For each id, the lines that the changes took `dep:` of it from.
fn unlinked_by_id(changes: &[Change]) -> Unlinked {
    let mut by_id: Unlinked = HashMap::new();
    let unlinks =
        |c: &&Change| c.kind == ChangeKind::Changed && may_wait(&c.before);
    for change in changes.iter().filter(unlinks) {
        for id in lost_deps(&change.before, &change.after) {
            by_id.entry(id).or_default().push(Relink {
                nr: change.nr_after,
                lost: false,
                before: change.before.clone(),
                after: change.after.clone(),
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

    /// `delete`: yanks the tasks it deletes, once the delete is written.
    pub(crate) fn delete_tasks(&mut self, count: usize) -> Vec<Cmd> {
        if dim(decide(Action::Delete, self, &self.summary(count))) {
            self.act(Action::Delete, count);
            return Vec::new();
        }
        let yank = Yank::of(&self.snap, &self.tasks_of(count));
        let text = yank.text.clone();
        let was = self.clip.replace(yank);
        if self.act(Action::Delete, count) {
            return self.copy_out(text);
        }
        self.clip = was;
        Vec::new()
    }

    /// Keeps, with the lines of the last yank that the write `step`
    /// blanked, the dependents that it unlinked; an undo or a redo turns
    /// what its step did to those kept.
    pub(crate) fn keep_links(
        &mut self,
        record: &ops::UndoRecord,
        step: Stepped,
    ) {
        if let Some(yank) = &mut self.clip {
            yank.keep(todo_changes(record), step, &self.hist.given);
        }
    }

    /// Follows the kept dependents to their lines in a new reading.
    pub(crate) fn remap_clip(&mut self, moves: &Moves<'_>) {
        if let Some(yank) = &mut self.clip {
            yank.follow(moves);
        }
    }

    /// `paste_below` and `paste_above`: puts the clipboard's lines next
    /// to the task under the cursor, in one write.
    pub(crate) fn paste_tasks(&mut self, action: Action) {
        let Some(source) = self.paste_source() else {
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
        let first = first_touched(&outcome);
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

    /// What is pasted: the lines of the last yank, or the foreign text
    /// of the clipboard. `None` when there is nothing to paste.
    fn paste_source(&self) -> Option<Pasting> {
        let read = self.deps.clipboard.read().ok();
        let yanked = |fell| {
            self.clip.as_ref().map(|y| Pasting {
                lines: y.to_paste(),
                used: true,
                fell,
            })
        };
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

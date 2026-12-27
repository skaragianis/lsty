//! Yank and paste: the last yank, what a delete of a yanked line did to
//! its dependents, and the keys that put lines on the clipboard and
//! take them from it.

use std::{
    cell::{LazyCell, OnceCell},
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::Arc,
};

use lsty_core::{
    errs::{self, Clause, Count, Notice, Nr, Source},
    keys::Action,
    list::{Snapshot, Task, TaskId},
    ops::{
        self, Change, ChangeKind, FileRecord, Landing, PasteLine, Place,
        Relink, Seen, Stand, UndoRecord,
    },
    todotxt::{Kind, Line, is_structural, trim},
};

use crate::{
    actions::Stands,
    hints::dim,
    history::{Again, History, StepId, Way, lost_text},
    messages::{Tone, notice},
    model::Model,
    msg::Cmd,
    press::decide,
    text::{shared, shared_end},
    track::{Moves, Remap, Stepped, Wrote, same, walked},
};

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

/// Up to this many texts are compared one by one: most differ in length, and
/// a hash of each line then costs more.
pub(crate) const FEW: usize = 48;

/// Texts that differ, each with its place.
#[derive(Default)]
struct Texts<'a> {
    all: Vec<&'a [u8]>,
    /// The places by text, once they are more than [`FEW`].
    hashed: HashMap<&'a [u8], usize>,
}

impl<'a> Texts<'a> {
    fn place(&self, raw: &[u8]) -> Option<usize> {
        if self.hashed.is_empty() {
            self.all.iter().position(|text| *text == raw)
        } else {
            self.hashed.get(raw).copied()
        }
    }

    /// The place of `raw`, which is put in unless it is there.
    fn put(&mut self, raw: &'a [u8]) -> usize {
        let next = self.all.len();
        let at = if self.hashed.is_empty() {
            self.place(raw).unwrap_or(next)
        } else {
            *self.hashed.entry(raw).or_insert(next)
        };
        if at == next {
            self.all.push(raw);
            if next == FEW {
                self.hashed = self.all.iter().copied().zip(0..).collect();
            }
        }
        at
    }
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
#[derive(Clone, Debug)]
struct Links {
    line: At,
    /// The ids the links have named: the line's own, those before a paste
    /// put it in as a copy, and those of its copies.
    names: Vec<Vec<u8>>,
    kept: Vec<Kept>,
}

/// Where in the yank the line of some links stands.
#[derive(Clone, Debug)]
enum At {
    Line(usize),
    /// A line only steps still owed held, by its text; it is looked for once
    /// those of so many inputs are settled.
    Owed(Box<[u8]>, usize),
}

/// The steps an input dropped, of which the yank has not worked out yet
/// which of the lines they held are lost.
#[derive(Clone, Debug)]
struct Owed {
    held: Vec<Held>,
    /// Of the list they were dropped on, the lines that may be one of their
    /// own or of the yank; `None` while that list is the one shown.
    near: Option<Vec<Arc<[u8]>>>,
    /// The input cut the yank: all of its lines stay.
    cut: bool,
}

impl Owed {
    /// The text of each line held.
    fn texts<'a>(
        &'a self,
        hist: &'a History,
    ) -> impl Iterator<Item = &'a [u8]> {
        self.held.iter().flat_map(|held| held.texts(hist))
    }
}

/// What a dropped step held.
#[derive(Clone, Debug)]
enum Held {
    /// A write that stopped before it replaced the file, whole: what it left
    /// in neither file is read out of it when a paste asks.
    Stopped(UndoRecord, Source),
    /// The same of a step kept half undone, while it is to be undone.
    Half(StepId, Source),
    Step(Lines),
}

/// The lines a step held, each with the line the step wrote in its place, of
/// which only what differs is kept.
#[derive(Clone, Debug)]
struct Lines {
    all: Vec<Lens>,
    /// The lines written, the first and the rest, of which the run that
    /// differs from the one before in its own bytes is kept once.
    first: Written,
    rest: Vec<Written>,
}

#[derive(Clone, Debug)]
struct Lens {
    file: Source,
    had: Vec<u8>,
    /// Of the line written: the bytes it shares with the start and with the
    /// end of the one held, and which of those kept has the ones between.
    start: u32,
    end: u32,
    /// `None` for one that has the words of no line held.
    wrote: Option<u32>,
}

/// A line written, and how many bytes at its start and end are not its own.
#[derive(Clone, Debug, Default)]
struct Written {
    text: Vec<u8>,
    start: u32,
    end: u32,
}

#[cfg(test)]
thread_local! {
    /// How many lines of dropped steps were looked for in a list, so that a
    /// test can hold a refused undo to none.
    pub(crate) static SOUGHT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Counts `lines` of dropped steps looked for (`SOUGHT`).
fn sought(
    #[cfg_attr(
        not(test),
        expect(unused_variables, reason = "counted in tests")
    )]
    lines: usize,
) {
    #[cfg(test)]
    SOUGHT.with(|n| n.set(n.get() + lines));
}

impl Written {
    fn own(&self) -> &[u8] {
        &self.text[self.start as usize..self.text.len() - self.end as usize]
    }
}

impl Held {
    /// What the step `rec` held; `None` when it lost no text.
    fn of(rec: UndoRecord) -> Option<Self> {
        if let Some(file) = rec.unwritten {
            return lost_text(&rec, file).then_some(Self::Stopped(rec, file));
        }
        // asked first: to take a step apart costs more than to ask it
        let any = !rec.tags_only()
            && rec.own().any(|(_, c)| !trim(&c.before).is_empty());
        any.then(|| Self::Step(Lines::of(rec)))
    }

    /// The lines a write that stopped left in neither file, each with the
    /// file it was in or was to go to.
    fn lost<'a>(
        &'a self,
        hist: &'a History,
    ) -> impl Iterator<Item = (Source, &'a [u8])> {
        let stopped = match self {
            Self::Stopped(rec, file) => Some((rec, *file)),
            Self::Half(step, file) => hist.to_undo(*step).zip(Some(*file)),
            Self::Step(_) => None,
        };
        let lost = stopped.map(|(rec, file)| rec.lost(file));
        lost.into_iter().flatten()
    }

    /// The text of each line held.
    fn texts<'a>(
        &'a self,
        hist: &'a History,
    ) -> impl Iterator<Item = &'a [u8]> {
        let step = match self {
            Self::Step(lines) => &lines.all[..],
            Self::Stopped(..) | Self::Half(..) => &[],
        };
        let lost = self.lost(hist).map(|(_, had)| had);
        lost.chain(step.iter().map(|l| &l.had[..]))
    }
}

impl Lines {
    fn of(rec: UndoRecord) -> Self {
        // a bulk replace of one text, on each line, wrote other words
        let one = {
            let mut own = rec.own().map(|(_, c)| c);
            own.next().and_then(|first| {
                let had = first_word(&first.before)?;
                let other = first_word(&first.after)? != had;
                let one = other && own.all(|c| c.before == first.before);
                one.then(|| had.to_vec())
            })
        };
        let most = rec.files.iter().map(|f| f.changes.len()).sum();
        let mut lines = Self {
            all: Vec::with_capacity(most),
            first: Written::default(),
            rest: Vec::new(),
        };
        for (file, had, wrote) in rec.into_own() {
            let other = |had: &Vec<u8>| {
                first_word(&wrote).is_some_and(|word| word != had)
            };
            if one.as_ref().is_some_and(other) {
                lines.all.push(Lens {
                    file,
                    had,
                    start: 0,
                    end: 0,
                    wrote: None,
                });
            } else {
                lines.put(file, had, wrote);
            }
        }
        lines
    }

    fn put(&mut self, file: Source, had: Vec<u8>, wrote: Vec<u8>) {
        let len = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let start = shared(&had, &wrote);
        let end = shared_end(&had[start..], &wrote[start..]);
        let new = &wrote[start..wrote.len() - end];
        let (start, end) = (len(start), len(end));
        // a bulk edit gives each line the same text
        let same = new == self.rest.last().unwrap_or(&self.first).own();
        let wrote = Written {
            text: wrote,
            start,
            end,
        };
        if self.all.is_empty() {
            self.first = wrote;
        } else if !same {
            if self.rest.is_empty() {
                let left = self.all.capacity() - self.all.len();
                self.rest.reserve_exact(left);
            }
            self.rest.push(wrote);
        }
        self.all.push(Lens {
            file,
            had,
            start,
            end,
            wrote: Some(len(self.rest.len())),
        });
    }

    /// The lines that only the step holds: those its undo would have put
    /// back that `here`, the list, lacks, unless a line it itself wrote has
    /// their words.
    fn lost(self, here: &HashSet<&[u8]>) -> Vec<(Source, Vec<u8>)> {
        sought(self.all.len());
        // a cut wrote none: the words of its lines are then not read
        let wrote = LazyCell::new(|| self.words_wrote());
        let lost = |l: &Lens| {
            !here.contains(&l.had[..])
                && (wrote.is_empty() || !wrote.contains(&words_of(&l.had)))
        };
        let lost: Vec<_> = self.all.iter().map(lost).collect();
        drop(wrote);
        let lines = self.all.into_iter().zip(lost);
        lines
            .filter(|(_, lost)| *lost)
            .map(|(l, _)| (l.file, l.had))
            .collect()
    }

    /// The words of each line the step wrote; a blank one has none.
    fn words_wrote(&self) -> HashSet<Vec<u8>> {
        let mut raw = Vec::new();
        let words = self.all.iter().filter_map(|l| {
            let rest = (l.wrote? as usize).checked_sub(1);
            let wrote = rest.map_or(&self.first, |at| &self.rest[at]);
            raw.clear();
            raw.extend_from_slice(&l.had[..l.start as usize]);
            raw.extend_from_slice(wrote.own());
            raw.extend_from_slice(&l.had[l.had.len() - l.end as usize..]);
            (!trim(&raw).is_empty()).then(|| words_of(&raw))
        });
        words.collect()
    }
}

/// The word the line `raw` starts with, when that is surely the person's
/// own: no priority, date or tag. It may be a done mark, which every step
/// that is asked leaves on.
fn first_word(raw: &[u8]) -> Option<&[u8]> {
    let word = raw.split(|b| b" \t".contains(b)).next()?;
    let own = word.first()?.is_ascii_alphabetic();
    (own && !word.contains(&b':')).then_some(word)
}

impl Links {
    /// Keeps `new`, the dependents the step of `cut` unlinked. One whose cut
    /// nothing took yet is the same dependent, cut again: the new cut takes
    /// the older link, as a paste does, until it is undone.
    fn cut(&mut self, new: Vec<Relink>, cut: Turn) {
        let mut older: HashMap<Nr, &mut Kept> = (self.kept.iter_mut())
            .filter(|k| k.uncut())
            .filter_map(|k| Some((k.link.nr?, k)))
            .collect();
        let mut kept = Vec::with_capacity(new.len());
        for link in new {
            if let Some(old) = link.nr.and_then(|nr| older.remove(&nr)) {
                old.paste = Some(cut);
            }
            kept.push(Kept {
                link,
                cut,
                paste: None,
                back: None,
                out: None,
                was: None,
            });
        }
        self.kept.reserve_exact(kept.len());
        self.kept.append(&mut kept);
    }

    /// Keeps `new`, the dependents the undo of the paste of `from` unlinked,
    /// as those of the cut that paste took them from.
    fn unpasted(&mut self, new: Vec<Relink>, from: &Given) {
        self.names.extend(from.was.clone());
        self.kept.extend(new.into_iter().map(|link| Kept {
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
        let took = self.names.iter().filter_map(|id| off.get(id));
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
        for turn in std::iter::once(&mut self.cut)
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
}

impl<'a> Write<'a> {
    fn new(record: &'a UndoRecord, step: Stepped) -> Self {
        Self {
            changes: todo_changes(record),
            step,
            stopped: record.unwritten.is_some(),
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
}

impl Yank {
    /// Keeps what may be asked of the list `old`, no longer shown, when a
    /// step was dropped on it.
    pub(crate) fn owes_of(&mut self, old: &Snapshot, hist: &History) {
        let Some(first) = self.owed.iter().position(|o| o.near.is_none())
        else {
            return;
        };
        // a step owed before may give the yank lines too
        let held = self.owed.iter().flat_map(|owed| owed.texts(hist));
        let yanked = self.lines.iter().map(|l| &l.raw[..]);
        let texts = held.chain(yanked);
        let texts: Vec<_> = texts.collect();
        sought(texts.len());
        let near = old.near(&texts);
        for owed in &mut self.owed[first..] {
            owed.near = Some(near.clone());
        }
    }

    /// Works out the lines of the steps owed, in order, each on the list it
    /// was dropped on; `ours` says whether the clipboard holds the yank.
    /// Tells whether the yank changed.
    fn settle(&mut self, mut ours: bool, hist: &History) -> bool {
        let mut changed = false;
        let owed = std::mem::take(&mut self.owed);
        for (at, owed) in owed.into_iter().enumerate() {
            let grew = self.take_owed(owed, ours, hist);
            (ours, changed) = (ours || grew, changed || grew);
            self.found(at + 1);
        }
        if changed {
            let raws: Vec<_> = self.lines.iter().map(|l| &l.raw[..]).collect();
            self.text = raws.join(&b'\n');
        }
        changed
    }

    /// Takes in the lost lines of the steps one input dropped. Tells whether
    /// the yank changed: not when it had them all, unless it is not `ours`.
    fn take_owed(&mut self, owed: Owed, ours: bool, hist: &History) -> bool {
        let here = owed.near.iter().flatten().map(|raw| &raw[..]);
        let here: HashSet<&[u8]> = here.collect();
        let (had, mut any) = (self.lines.len(), false);
        for held in owed.held {
            any |= if let Held::Step(lines) = held {
                self.take_in(lines.lost(&here))
            } else {
                let lost = held.lost(hist);
                let lost = lost.filter(|(_, had)| !here.contains(had));
                let lost: Vec<_> = lost.collect();
                sought(lost.len());
                self.take_in(lost)
            };
        }
        let grew = any && (self.lines.len() != had || !ours);
        if grew && !owed.cut {
            // what was just taken in is known to be gone
            let new = self.lines.split_off(had);
            self.keep_lost(&here);
            self.lines.extend(new);
        }
        grew
    }

    /// Puts the links of the lines owed until the steps of `settled` inputs
    /// were on their line, or lets go of them when the yank has none.
    fn found(&mut self, settled: usize) {
        // where each text stands first, read once the first link asks
        let first = LazyCell::new(|| -> HashMap<_, _> {
            sought(self.lines.len());
            let lines = self.lines.iter().enumerate().rev();
            lines.map(|(at, line)| (&line.raw[..], at)).collect()
        });
        self.links.retain(|_, links| match &links.line {
            At::Owed(raw, by) if *by == settled => {
                let at = first.get(&raw[..]).copied();
                at.inspect(|at| links.line = At::Line(*at)).is_some()
            }
            At::Owed(..) | At::Line(_) => true,
        });
    }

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

    /// Takes in `only`, the lines that only a step now dropped still holds
    /// ([`Lines::lost`]). Tells whether there are any.
    fn take_in<T: AsRef<[u8]>>(&mut self, only: Vec<(Source, T)>) -> bool {
        if only.is_empty() {
            return false;
        }
        // the places of the fewer lines, and where each of the yank is there
        let mut texts = Texts::default();
        let yanked = self.lines.iter().map(|l| &l.raw[..]);
        let places: Vec<_> = if only.len() < self.lines.len() {
            for (_, raw) in &only {
                texts.put(raw.as_ref());
            }
            yanked.map(|raw| texts.place(raw)).collect()
        } else {
            yanked.map(|raw| Some(texts.put(raw))).collect()
        };
        // how many copies of each text the yank has, and whether `rec` lost it
        let mut has = vec![(0_usize, false); texts.all.len()];
        for at in places.iter().flatten() {
            has[*at].0 += 1;
        }
        let lacks = only.iter().map(|(_, raw)| {
            let Some(at) = texts.place(raw.as_ref()) else {
                return true;
            };
            let (n, lost) = &mut has[at];
            *lost = true;
            let lacks = *n == 0;
            *n = n.saturating_sub(1);
            lacks
        });
        let lacks: Vec<_> = lacks.collect();
        for (line, at) in self.lines.iter_mut().zip(places) {
            line.lost |= at.is_some_and(|at| has[at].1);
        }
        let new = lacks.iter().filter(|lacks| **lacks).count();
        self.lines.reserve(new);
        self.lines.extend(
            only.into_iter().zip(lacks).filter(|(_, lacks)| *lacks).map(
                |((file, raw), _)| YankLine {
                    raw: raw.as_ref().into(),
                    had: file.pick(1, 0),
                    lost: true,
                },
            ),
        );
        true
    }

    /// Lets go of the lines that are not lost, or that `here`, the list,
    /// has again.
    fn keep_lost(&mut self, here: &HashSet<&[u8]>) {
        let keep = |l: &YankLine| l.lost && !here.contains(&l.raw[..]);
        if self.links.is_empty() {
            self.lines.retain(keep);
        } else {
            self.keep_linked(keep);
        }
    }

    /// Lets go of every line but those to `keep`, with its dependents, and
    /// gives the lines with dependents their new places. Not inlined: that
    /// makes the pass above, of a yank with no dependents, cost more.
    #[inline(never)]
    fn keep_linked(&mut self, keep: impl Fn(&YankLine) -> bool) {
        // where each line goes, unless it is let go
        let mut places = Vec::with_capacity(self.lines.len());
        let mut next = 0;
        self.lines.retain(|line| {
            let kept = keep(line);
            places.push(kept.then_some(next));
            next += usize::from(kept);
            kept
        });
        self.links.retain(|_, links| {
            let At::Line(line) = &mut links.line else {
                return true;
            };
            let place = places[*line];
            *line = place.unwrap_or_default();
            place.is_some()
        });
    }

    /// Lets go of the dependents the step `step` cut or took: they closed
    /// the loop its undo or redo was refused for.
    pub(crate) fn forget(&mut self, step: StepId) {
        for links in self.links.values_mut() {
            links.kept.retain(|kept| !kept.cut_or_took(step));
        }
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
            if let At::Line(line) = links.line
                && let Some(PasteLine::Own { relink, .. }) =
                    lines.get_mut(line)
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
        self.links.values_mut().flat_map(|links| &mut links.kept)
    }

    /// Keeps the dependents that `changes`, the write `step`, unlinked from
    /// an id with lines of the yank among those it took out, next to those
    /// it holds of other steps. An undo or a redo turns what its step did to
    /// those it holds of it, and keeps none again; a new step did nothing to
    /// them yet. What the undo of a paste unlinks is off by the cut that the
    /// paste took it from, as `hist` says.
    fn keep(&mut self, changes: &[Change], step: Stepped, hist: &History) {
        // Each line that lost a link is parsed, and most writes need none.
        let off = OnceCell::new();
        let unlinked = || off.get_or_init(|| unlinked_by_id(changes));
        // A new step has none to turn, and the yank may hold many.
        if step.rewound() {
            self.rewound(step.id(), unlinked);
        }
        self.gave_back(changes, step.id());
        // Each line it took out is parsed.
        if !changes.iter().any(took_out) || unlinked().is_empty() {
            return;
        }
        let mut unlinked = off.into_inner().unwrap_or_default();
        let ids: HashMap<&[u8], Vec<u8>> = (changes.iter())
            .filter(|c| took_out(c))
            .filter_map(|c| Some((&c.before[..], id_of(&c.before)?)))
            .collect();
        let ours = hist.given.iter().filter(|g| g.paste == step.id());
        let given: HashMap<_, _> = ours.map(|g| (&g.id, g)).collect();
        let ours = (self.lines.iter().enumerate())
            .map(|(line, yanked)| (Ok(line), &yanked.raw[..]));
        // a step still owed may give the yank a line this write took out
        let owed = self.owed.iter().flat_map(|owed| owed.texts(hist));
        let owed = owed.map(|had| (Err(self.owed.len()), had));
        for (line, raw) in ours.chain(owed) {
            let id = ids.get(raw);
            let Some((id, new)) = id.and_then(|id| unlinked.remove_entry(id))
            else {
                continue;
            };
            let from = given.get(&id).copied();
            let links = self.links.entry(id).or_insert_with_key(|id| Links {
                line: line
                    .map_or_else(|by| At::Owed(raw.into(), by), At::Line),
                names: vec![id.clone()],
                kept: Vec::new(),
            });
            if links.kept.iter().any(|k| k.by(step.id())) {
                continue;
            }
            if let Some(from) = from {
                links.unpasted(new, from);
            } else {
                let step = step.id();
                links.cut(new, Turn { step, on: true });
            }
        }
    }

    /// Turns what `step` did to the dependents it holds.
    pub(crate) fn turn(&mut self, step: StepId) {
        self.kept().for_each(|kept| kept.rewound(step));
    }

    /// Turns what `step`, undone or redone, did to the dependents it holds,
    /// and finds those that the write took the link `off` again.
    fn rewound<'a>(
        &mut self,
        step: StepId,
        off: impl Fn() -> &'a Unlinked + Copy,
    ) {
        for links in self.links.values_mut() {
            links.kept.iter_mut().for_each(|k| k.rewound(step));
            links.found_again(off, step);
        }
    }

    /// Notes with each dependent a paste would be given that `changes`, the
    /// write `step`, left its line with the link, by any id that has named:
    /// it is the file's again, and the person's to take off.
    fn gave_back(&mut self, changes: &[Change], step: StepId) {
        let linked = changes.iter().filter(|c| may_wait(&c.after));
        let wrote: BTreeMap<_, _> =
            linked.map(|c| (c.nr_after, &c.after)).collect();
        for Links { names, kept, .. } in self.links.values_mut() {
            let gave = |kept: &&mut Kept| {
                let now = wrote.get(&kept.link.nr);
                now.is_some_and(|raw| waits_for(raw, names))
            };
            let free = kept.iter_mut().filter(|k| k.usable());
            for kept in free.filter(gave) {
                kept.back = Some(Turn { step, on: true });
            }
        }
    }

    /// The paste `paste` of the yank, which wrote `changes`, takes the
    /// dependents it was given, whether it wrote them or not. Gives what
    /// it gave each line.
    fn took(&mut self, changes: &[Change], paste: StepId) -> Vec<Given> {
        self.lines.iter_mut().for_each(|line| line.lost = false);
        let mut went = self.went(changes);
        let mut all = Vec::new();
        for links in self.links.values_mut() {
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
            all.extend(went.remove(&links.names[0]).map(|id| {
                let was = links.names.clone();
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
        let holds = |w: &[u8]| {
            let id = w.strip_prefix(b"id:");
            id.is_some_and(|id| self.links.contains_key(id))
        };
        for (line, put) in self.lines.iter().zip(added) {
            // Of a long yank few lines have links, and an id is parsed.
            if !line.raw.split(|b| b" \t".contains(b)).any(holds) {
                continue;
            }
            let ids = id_of(&line.raw).zip(id_of(&put.after));
            if let Some((own, id)) = ids
                && went.get(&own) != Some(&own)
            {
                went.insert(own, id);
            }
        }
        went
    }

    /// Follows them through an outside edit, which `landing` compares. What
    /// it did not keep or surely take out is lost: not written on any more.
    pub(crate) fn read(&mut self, landing: &Landing) {
        let stand = |at| landing.stand(at);
        self.kept().for_each(|kept| kept.read(stand));
    }

    /// Notes that a dependent which is on no line may stand in the done file,
    /// where a write that stopped left what it was to change.
    fn unsure(&mut self) {
        let stand = |at: Option<_>| at.map_or(Stand::Lost, Stand::At);
        self.kept().for_each(|kept| kept.read(stand));
    }

    /// Follows them through `write`, which `remap` follows.
    fn written(&mut self, remap: &Remap, write: &Write<'_>) {
        self.kept().for_each(|kept| kept.written(remap, write));
    }
}

/// The changes `record` made to the todo file.
fn todo_changes(record: &UndoRecord) -> &[Change] {
    todo_of(record).map_or(&[], |f| &f.changes)
}

/// The todo file as `record` holds it, when it was written.
fn todo_of(record: &UndoRecord) -> Option<&FileRecord> {
    record.files.iter().find(|f| f.source == Source::Todo)
}

/// The id of the line `raw`, when it has one.
fn id_of(raw: &[u8]) -> Option<Vec<u8>> {
    Line::parse(raw).tags().id.map(<[u8]>::to_vec)
}

/// The person's own text of the line `raw`, a space after each word: all but
/// the tags that lsty writes or acts on. A `file:` is the person's.
fn words_of(raw: &[u8]) -> Vec<u8> {
    let line = Line::parse(raw);
    let own = |key: &[u8]| {
        key == b"file" || key != b"wontdo" && !is_structural(key, true)
    };
    let mut words = Vec::with_capacity(raw.len() + 1);
    for t in line.tokens().filter(|t| t.kind != Kind::Tag || own(t.key)) {
        words.extend_from_slice(t.text);
        words.push(b' ');
    }
    words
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
                before: change.before.as_slice().into(),
                after: change.after.as_slice().into(),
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
            m.message.say(Count::Yanked(n));
            true
        });
        self.copy_out(text)
    }

    /// Keeps the steps the input dropped, for the lines that only they still
    /// hold: a paste adds them to those of the last yank that an earlier drop
    /// put there and no paste took; or, when the input `cut` the last yank,
    /// to all of its lines.
    pub(crate) fn hold_dropped(&mut self, cut: bool) {
        let dropped = std::mem::take(&mut self.hist.dropped);
        let left = std::mem::take(&mut self.hist.left);
        if dropped.is_empty() && left.is_empty() {
            return;
        }
        let held = dropped.into_iter().filter_map(|step| Held::of(step.rec));
        let left = left.into_iter().map(|(step, file)| Held::Half(step, file));
        let held: Vec<_> = held.chain(left).collect();
        if !held.is_empty() {
            let owed = &mut self.clip.get_or_insert_default().owed;
            owed.reserve_exact(1);
            owed.push(Owed {
                held,
                near: None,
                cut,
            });
        }
        // the text of an earlier step is still to be had
        if self.clip.as_ref().is_some_and(|y| !y.owed.is_empty()) {
            self.message.push(Count::Dropped);
        }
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
        let yank = Yank::of(&self.snap, &self.tasks_of(count));
        let text = yank.text.clone();
        let was = self.clip.replace(yank);
        if self.act(Action::Delete, count) {
            // What the copy says comes after why a delete stopped, and its
            // hint.
            self.show_read();
            self.hold_dropped(true);
            return self.copy_out(text);
        }
        self.clip = was;
        Vec::new()
    }

    /// Keeps, with the lines of the last yank that the write `step`
    /// blanked, the dependents that it unlinked; an undo or a redo turns
    /// what its step did to those kept.
    pub(crate) fn keep_links(&mut self, wrote: &Wrote<'_>) {
        if let Some(yank) = &mut self.clip {
            let changes = todo_changes(wrote.record);
            yank.keep(changes, wrote.step, &self.hist);
            if wrote.stands.as_ref().is_some_and(Stands::holds_more) {
                yank.unsure();
            }
        }
    }

    /// Follows the kept dependents to their lines in a new reading, unless
    /// they stand there already.
    pub(crate) fn remap_clip(&mut self, moves: &Moves<'_>) {
        let Some(yank) = self.clip.as_mut().filter(|_| !self.live.landed)
        else {
            return;
        };
        if let Some((record, step)) = moves.wrote {
            let write = Write::new(record, step);
            yank.written(&moves.remap, &write);
        } else if let Some(landing) = &moves.landing {
            yank.read(landing);
        }
    }

    /// Has the last yank follow the write `by`, which stopped and which a
    /// reading not shown yet shows whole, when the todo file shown is the
    /// one it wrote over; else that reading is an outside edit to it. Tells
    /// which.
    pub(crate) fn finish_links(&mut self, by: Stepped) -> bool {
        let (Some(yank), Some(record)) =
            (&mut self.clip, self.hist.record_of(by))
        else {
            return false;
        };
        let shown = &self.snap.todo().lines;
        let todo = todo_of(record).filter(|f| same(shown, f.pre()));
        let Some(todo) = todo else {
            return false;
        };
        yank.written(&Remap::written(record), &Write::new(record, by));
        yank.keep(&todo.changes, by, &self.hist);
        true
    }

    /// Turns back what an undo or redo of `step` that stopped, given up and
    /// undone, did to the last yank: each dependent it put back is out again.
    pub(crate) fn unmake_links(&mut self, step: StepId) {
        let Some(yank) = &mut self.clip else {
            return;
        };
        yank.turn(step);
        for kept in yank.kept() {
            if let Some(out) = kept.was.take_if(|out| out.step == step) {
                (kept.link.nr, kept.link.lost) = (None, false);
                kept.out = Some(out);
            }
        }
    }

    /// Lets go of where each dependent was before a write that stopped, once
    /// the step of that write is none that may be unmade any more. Gives the
    /// last it let go of: the line of the dependent, then the step and what
    /// it wrote there.
    pub(crate) fn end_unmaking(&mut self) -> Option<impl std::fmt::Debug> {
        let still = self.hist.ended()?;
        let kept = self.clip.iter_mut().flat_map(Yank::kept);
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

    /// Works out the lines of the steps the last yank owes; `read` is what
    /// the clipboard holds. Tells whether the yank changed.
    fn settle_yank(&mut self, read: Option<&[u8]>) -> bool {
        let Some(yank) = self.clip.as_mut().filter(|y| !y.owed.is_empty())
        else {
            return false;
        };
        let ours = read.is_none_or(|text| text == yank.text);
        yank.owes_of(&self.snap, &self.hist);
        let changed = yank.settle(ours, &self.hist);
        if yank.lines.is_empty() {
            self.clip = None;
        }
        changed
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

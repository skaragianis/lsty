//! A task that waited for a line of a yank, with each cut that took its link
//! and where its line is now.

use std::{iter, mem, sync::Arc};

use lsty_core::{
    errs::{Nr, Source},
    ops::{OldCut, Relink, Stand},
};

use super::{FEW, Given, Write, own_words};
use crate::{
    history::{StepId, Way},
    track::{Remap, Stepped},
};

/// A task that waited: as the last cut that took its link found and left it,
/// and where it is now. A paste is given it while a cut of it stands that no
/// paste took and no other step gave back ([`Self::to_paste`]).
#[derive(Clone, Debug)]
pub(super) struct Kept {
    /// Its `older` is a place in `Links::older`. Once an outside edit lost
    /// it, its `nr` is the line that stands where it was.
    pub(super) link: Relink,
    pub(super) task: Found,
    pub(super) turns: Turns,
    /// Where it is while a write of the list has its line out.
    pub(super) out: Option<Box<Out>>,
    /// Where it was before an undo or redo that stopped put it back: there
    /// it is again once that write is given up and undone.
    pub(super) was: Option<Box<Out>>,
}

/// The writes that touched a link a cut took, each by its step: an undo or a
/// redo of a step turns what it did.
#[derive(Clone, Copy, Debug)]
pub(super) struct Turns {
    pub(super) cut: Turn,
    /// The line that cut left it on; `None` where the undo of a paste took
    /// the link off.
    pub(super) nr: Option<Nr>,
    /// The paste that took it.
    pub(super) paste: Option<Turn>,
    /// The other step after the cut that gave the link back.
    pub(super) back: Option<Turn>,
    pub(super) mark: Mark,
}

/// Whether a link is loose, which goes with it through each paste and the
/// undo of that, until a new cut takes it. That is the greatest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Mark {
    /// It is not: the cut that took it where it stood in the file to stay.
    Cut(StepId),
    /// That or a paste that took it was refused its undo or redo for a loop:
    /// a paste leaves it off where it would be on one.
    Loose,
}

/// The number and the text of lines, each with the mark of its link.
pub(super) type Apart = Box<[(Nr, Arc<[u8]>, Mark)]>;

/// The marks of the links that a paste gave a line it put in.
#[derive(Clone, Debug)]
pub(super) struct Marks {
    /// The cut that left them off; of several, the last, which an undo
    /// turns first.
    pub(super) cut: StepId,
    /// The mark of most of them, if more than half have one.
    pub(super) most: Mark,
    /// The mark of each that differs from that, in the order of the lines. By
    /// the line as the paste read it, which its undo leaves there again.
    pub(super) apart: Apart,
}

/// A step and whether what it did stands: each undo or redo of it turns
/// that.
#[derive(Clone, Copy, Debug)]
pub(super) struct Turn {
    pub(super) step: StepId,
    pub(super) on: bool,
}

impl Turns {
    /// The link that the new cut `step` took.
    pub(super) const fn cut(step: StepId) -> Self {
        Self {
            cut: Turn { step, on: true },
            nr: None,
            paste: None,
            back: None,
            mark: Mark::Cut(step),
        }
    }

    /// The same of `link`, one of those the step took.
    pub(super) fn of(self, link: &Relink) -> Self {
        Self {
            nr: link.nr.filter(|_| self.paste.is_none()),
            ..self
        }
    }

    /// The link that the undo of a paste took off, which that `from` gave:
    /// the cut that paste took it from has it off. Its mark is that of most.
    pub(super) const fn unpasted(from: &Given) -> Self {
        Self {
            paste: Some(Turn {
                step: from.paste,
                on: false,
            }),
            mark: from.marks.most,
            ..Self::cut(from.marks.cut)
        }
    }

    /// The step that took the link off: the cut or, where a paste took the
    /// link from that, the paste, whose undo takes it off again.
    pub(super) fn owner(&self) -> StepId {
        self.paste.map_or(self.cut.step, |paste| paste.step)
    }

    /// Whether a paste is given it.
    pub(super) fn usable(&self) -> bool {
        self.uncut() && !self.back.is_some_and(|b| b.on)
    }

    /// Whether a paste or another step gave the link back, undone since or
    /// not. Of those undone before the last cut nothing is kept.
    const fn given(&self) -> bool {
        self.paste.is_some() || self.back.is_some()
    }

    /// Whether the cut stands and nothing took it, whoever has the link now.
    pub(super) fn uncut(&self) -> bool {
        self.cut.on && !self.paste.is_some_and(|p| p.on)
    }

    /// Whether the step `step` cut it, took it or gave it back.
    pub(super) fn by(&self, step: StepId) -> bool {
        self.cut_or_took(step) || self.back.is_some_and(|b| b.step == step)
    }

    /// Whether the step `step` cut it or took it.
    pub(super) fn cut_or_took(&self, step: StepId) -> bool {
        self.cut.step == step || self.took_by(step)
    }

    /// Makes it loose if a step of `looped`, each refused its undo or redo
    /// for a loop, cut or took it.
    pub(super) fn loosen(&mut self, looped: &[StepId]) {
        let ours = |step| self.mark == Mark::Cut(step) || self.took_by(step);
        if looped.iter().any(|step| ours(*step)) {
            self.mark = Mark::Loose;
        }
    }

    /// Whether the paste `paste` took it.
    fn took_by(&self, paste: StepId) -> bool {
        self.paste.is_some_and(|p| p.step == paste)
    }

    /// Turns what the step `step` did, at an undo or a redo of it.
    pub(super) fn rewound(&mut self, step: StepId) {
        for turn in iter::once(&mut self.cut)
            .chain(&mut self.paste)
            .chain(&mut self.back)
        {
            turn.on ^= turn.step == step;
        }
    }

    /// Forgets the pastes and the other steps that do not `stay`.
    fn keep(&mut self, stays: impl Fn(&Turn) -> bool) {
        self.paste = self.paste.filter(&stays);
        self.back = self.back.filter(&stays);
    }
}

/// A dependent whose line the step `step` took out. The next undo or redo
/// of that step puts it back on a line it writes as `text`: the `rank`-th
/// of the lines it took out with that text. That rewind puts back every
/// line the step took out, or nothing, since an undo or redo is refused
/// whole.
#[derive(Clone, Debug)]
pub(super) struct Out {
    pub(super) step: StepId,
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
    /// Whether `link` is on its line, or in its place with its text, where an
    /// outside edit lost it.
    pub(super) fn is_on(&self, link: &Relink) -> bool {
        self.link.nr == link.nr
            && (!self.link.lost || self.link.after == link.after)
    }

    /// Whether `link`, the only one a cut took, is of the same task: it is on
    /// its line or in its place, or has its words, where an outside edit lost
    /// it.
    pub(super) fn is_of(&self, link: &Relink) -> bool {
        self.link.nr == link.nr
            || self.link.lost
                && (self.link.after == link.after
                    || own_words(&self.link.after).eq(own_words(&link.after)))
    }

    /// Keeps that the step `step` took `link` off it again, with what became
    /// of that since, `turns`, and names it by that. Lets go of what is undone
    /// and no redo can bring back. `older` are those of its `Links`. Gives
    /// the step that took it off before.
    pub(super) fn again(
        &mut self,
        link: &Relink,
        (step, turns): (StepId, Turns),
        older: &mut Vec<Older>,
    ) -> StepId {
        let had = self.turns.owner();
        // A new cut is later than all that is undone, which no redo brings
        // back then; a cut that is redone is earlier than what still is.
        let stays = |by: &Turn| by.on || by.step > step;
        self.task = Found::by(step, link);
        (self.link.nr, self.link.lost) = (link.nr, false);
        self.turns.keep(stays);
        let mut redone = false;
        let those = |turns: &Turns| turns.cut_or_took(step);
        self.each(older, those, |had| {
            redone = true;
            had.nr = turns.of(link).nr.or(had.nr);
        });
        if redone {
            return had;
        }
        let new = Older::new(link, turns);
        if stays(&self.turns.cut) {
            self.put_in(new, older);
            return had;
        }
        let mut next = self.link.older;
        while let Some(old) = next.and_then(|at| older.get_mut(at as usize)) {
            if stays(&old.turns.cut) {
                old.turns.keep(stays);
                break;
            }
            next = old.link.older;
        }
        self.is_now(new);
        self.link.older = next;
        had
    }

    /// Makes `old` the last cut of it.
    fn is_now(&mut self, old: Older) {
        (self.link.before, self.link.after) =
            (old.link.before, old.link.after);
        self.link.older = old.link.older;
        self.turns = old.turns;
    }

    /// The last cut of it, as an older one is kept.
    fn as_older(&self) -> Older {
        Older {
            link: OldCut {
                before: Arc::clone(&self.link.before),
                after: Arc::clone(&self.link.after),
                older: self.link.older,
            },
            turns: self.turns,
        }
    }

    /// Puts the cut `new` among those of it, the latest first.
    pub(super) fn put_in(&mut self, new: Older, older: &mut Vec<Older>) {
        let len = older.len();
        if len == older.capacity() && len < FEW {
            // exact: most lists hold one, and there may be many lists
            older.reserve_exact((3 * len).saturating_sub(1).max(1));
        }
        older.push(new);
        if let Ok(at) = u32::try_from(len) {
            self.insert(at, older);
        }
    }

    /// Puts the cut of `older` at `at` among those of it, the latest first.
    fn insert(&mut self, at: u32, older: &mut [Older]) {
        let Some(new) = older.get_mut(at as usize) else {
            return;
        };
        let step = new.turns.cut.step;
        if step > self.turns.cut.step {
            let last = self.as_older();
            self.is_now(mem::replace(new, last));
            self.link.older = Some(at);
            return;
        }
        let (mut after, mut next) = (None, self.link.older);
        while let Some(old) = next.and_then(|at| older.get(at as usize)) {
            if old.turns.cut.step < step {
                break;
            }
            (after, next) = (next, old.link.older);
        }
        if let Some(new) = older.get_mut(at as usize) {
            new.link.older = next;
        }
        match after.and_then(|at| older.get_mut(at as usize)) {
            Some(old) => old.link.older = Some(at),
            None => self.link.older = Some(at),
        }
    }

    /// Adds the cuts of `kept`, the same task, that are `ours` and that it has
    /// not, and its line if it has lost its own.
    pub(super) fn add(
        &mut self,
        kept: &Self,
        older: &mut Vec<Older>,
        ours: impl Fn(&Turns) -> bool,
    ) {
        if self.link.lost && !kept.link.lost {
            (self.link.nr, self.link.lost) = (kept.link.nr, false);
            self.out.clone_from(&kept.out);
        }
        let new = |to: &Self, older: &[Older], turns: &Turns| {
            let step = turns.cut.step;
            ours(turns) && to.all_turns(older).all(|t| t.cut.step != step)
        };
        if new(self, older, &kept.turns) {
            self.put_in(kept.as_older(), older);
        }
        let mut next = kept.link.older;
        while let Some(at) = next {
            let Some(old) = older.get(at as usize) else {
                break;
            };
            next = old.link.older;
            if new(self, older, &old.turns) {
                self.insert(at, older);
            }
        }
    }

    /// The names of its task, the last first: by each cut, the line that left
    /// it on.
    pub(super) fn names<'a>(
        &'a self,
        older: &'a [Older],
    ) -> impl Iterator<Item = Found> + 'a {
        let all = self.all_turns(older).filter_map(|turns| {
            let nr = Some(turns.nr?);
            Some(Found {
                cut: turns.cut.step,
                nr,
            })
        });
        iter::once(self.task).chain(all)
    }

    /// Each cut of it and the text that left, the last first.
    pub(super) fn left<'a>(
        &'a self,
        older: &'a [Older],
    ) -> impl Iterator<Item = (StepId, &'a Arc<[u8]>)> {
        let old = cuts(older, self.link.older);
        let old = old.map(|old| (old.turns.cut.step, &old.link.after));
        iter::once((self.turns.cut.step, &self.link.after)).chain(old)
    }

    /// Puts those of the cuts of `older` from `next` on that are `ours` among
    /// the cuts of it.
    fn insert_all(
        &mut self,
        mut next: Option<u32>,
        older: &mut [Older],
        ours: impl Fn(&Turns) -> bool,
    ) {
        while let Some(at) = next {
            let Some(old) = older.get(at as usize) else {
                return;
            };
            next = old.link.older;
            if ours(&old.turns) {
                self.insert(at, older);
            }
        }
    }

    /// Lets go of the cuts of it that are not `ours`. Tells whether any is
    /// left.
    pub(super) fn only(
        &mut self,
        older: &mut [Older],
        ours: impl Fn(&Turns) -> bool,
    ) -> bool {
        // the usual
        if self.all_turns(older).all(&ours) {
            return true;
        }
        let mut next = self.link.older;
        if !ours(&self.turns) {
            let Some(last) = cuts(older, next).find(|o| ours(&o.turns)) else {
                return false;
            };
            next = last.link.older;
            self.is_now(last.clone());
        }
        self.link.older = None;
        self.insert_all(next, older, ours);
        true
    }

    /// What became of each cut of it, the last first.
    pub(super) fn all_turns<'a>(
        &'a self,
        older: &'a [Older],
    ) -> impl Iterator<Item = &'a Turns> {
        let old = cuts(older, self.link.older).map(|old| &old.turns);
        iter::once(&self.turns).chain(old)
    }

    /// Does `each` for what became of each cut of it that is one of `those`.
    pub(super) fn each(
        &mut self,
        older: &mut [Older],
        those: impl Fn(&Turns) -> bool,
        mut each: impl FnMut(&mut Turns),
    ) {
        Some(&mut self.turns).filter(|t| those(t)).map(&mut each);
        let mut next = self.link.older;
        while let Some(old) = next.and_then(|at| older.get_mut(at as usize)) {
            Some(&mut old.turns).filter(|t| those(t)).map(&mut each);
            next = old.link.older;
        }
    }

    /// Has the paste `paste` take it from each cut it may be pasted for.
    /// Gives the last of these and its mark.
    pub(super) fn took(
        &mut self,
        older: &mut [Older],
        paste: StepId,
    ) -> Option<(StepId, Mark)> {
        let mut last = None;
        let taken = Some(Turn {
            step: paste,
            on: true,
        });
        let those = |turns: &Turns| turns.usable() || turns.by(paste);
        self.each(older, those, |turns| {
            turns.paste = taken;
            last.get_or_insert((turns.cut.step, turns.mark));
        });
        last
    }

    /// The number of its line, while it is known.
    pub(super) fn nr(&self) -> Option<Nr> {
        self.link.nr.filter(|_| !self.link.lost)
    }

    /// Whether it and `other` are known to be two: on two lines, or the one
    /// on none any more.
    pub(super) fn is_apart(&self, other: &Self) -> bool {
        let (one, two) = (&self.link, &other.link);
        !one.lost && !two.lost && one.nr != two.nr
    }

    /// The link as a paste takes it, if it does. A line that is out is on no
    /// line, or changed since when an outside edit came meanwhile. The cuts in
    /// `older` that the paste may ask go to `to`.
    pub(super) fn to_paste(
        &self,
        older: &[Older],
        to: &mut Vec<OldCut>,
    ) -> Option<Relink> {
        let (mut link, next) = self.told(older)?;
        if let Some(out) = &self.out {
            link.lost |= out.edited || !out.brought.is_empty();
        }
        // A paste writes nothing on a lost one, which needs no older ones.
        if !link.lost {
            link.older = hand_on(cuts(older, next), &link.after, to);
        }
        Some(link)
    }

    /// The link by the cut that tells it, and the place of the cut before
    /// that. It is the last cut. If that is undone or its link given back, an
    /// earlier one tells it: one whose line is known, or whose link was given
    /// back by what was undone after the last cut.
    fn told(&self, older: &[Older]) -> Option<(Relink, Option<u32>)> {
        let mut link = self.link.clone();
        link.nr = self.nr();
        let next = link.older.take();
        if self.turns.usable() {
            link.loose = self.turns.mark == Mark::Loose;
            return Some((link, next));
        }
        let told = cuts(older, next)
            .find(|o| o.turns.usable() && (!link.lost || o.turns.given()))?;
        link.before = Arc::clone(&told.link.before);
        link.after = Arc::clone(&told.link.after);
        link.loose = told.turns.mark == Mark::Loose;
        Some((link, told.link.older))
    }

    /// Follows it through what another hand did: `stand` tells where the todo
    /// line at an index is since, and what one on no line is.
    pub(super) fn read(&mut self, stand: impl Fn(Option<usize>) -> Stand) {
        if let Some(out) = &mut self.out {
            out.edited |= stand(None) == Stand::Lost;
            return;
        }
        let link = &mut self.link;
        match stand(link.nr.map(Nr::index)) {
            Stand::At(index) => link.nr = Nr::from_index(index),
            Stand::Gone => link.nr = None,
            Stand::Lost => link.lost = true,
        }
    }

    /// Follows it through `write`, a write of the list, which `remap`
    /// follows.
    pub(super) fn written(&mut self, remap: &Remap, write: &Write<'_>) {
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
        if self.link.nr.is_none() && !self.link.lost {
            self.out = Out::of(write, nr).map(Box::new);
        }
    }
}

/// Puts those of `cuts` to `to` that a paste may ask for a task that a later
/// cut left as `after`. Gives the place of the first.
fn hand_on<'a>(
    cuts: impl Iterator<Item = &'a Older>,
    mut after: &'a Arc<[u8]>,
    to: &mut Vec<OldCut>,
) -> Option<u32> {
    let start = to.len();
    for old in cuts.filter(|o| o.turns.uncut()) {
        // the paste goes by what a cut left, and asks the last first
        if old.link.after == *after {
            continue;
        }
        let at = u32::try_from(to.len()).ok();
        if let Some(last) = to.get_mut(start..).and_then(<[_]>::last_mut) {
            last.older = at;
        }
        after = &old.link.after;
        if to.is_empty() {
            to.reserve_exact(1);
        }
        to.push(OldCut {
            older: None,
            ..old.link.clone()
        });
    }
    let first = u32::try_from(start).ok();
    first.filter(|_| to.len() > start)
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

/// A cut that took a link before the last one that did.
#[derive(Clone, Debug)]
pub(super) struct Older {
    pub(super) link: OldCut,
    pub(super) turns: Turns,
}

impl Older {
    /// The cut that took `link`, in no chain yet, with what became of that
    /// since.
    pub(super) fn new(link: &Relink, turns: Turns) -> Self {
        Self {
            link: OldCut {
                before: Arc::clone(&link.before),
                after: Arc::clone(&link.after),
                older: None,
            },
            turns: turns.of(link),
        }
    }
}

/// The cut of `older` at `at`, then each before it.
pub(super) fn cuts(
    older: &[Older],
    at: Option<u32>,
) -> impl Iterator<Item = &Older> {
    let get = |at: Option<u32>| older.get(at? as usize);
    iter::successors(get(at), move |old| get(old.link.older))
}

/// The name of a task that waited: the last cut that took its link, and the
/// line that cut left it on. Every yank that keeps the task has the same.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) struct Found {
    pub(super) cut: StepId,
    pub(super) nr: Option<Nr>,
}

impl Found {
    pub(super) const fn by(cut: StepId, link: &Relink) -> Self {
        Self { cut, nr: link.nr }
    }
}

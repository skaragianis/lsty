//! How a yank takes in the lines that only dropped steps held, and the
//! dependents those cut.

use std::{
    cell::LazyCell, collections::hash_map::Entry, iter, mem, sync::Arc,
};

use lsty_core::{errs::Source, ops::UndoRecord, todotxt::wanted_id};

use super::{
    Cut, Held, Owed,
    lines::{self, Alike, Back, Here, Only, has_id, sought},
};
use crate::{
    history::{History, StepId},
    yank::{
        Level, Links, Yank, YankLine,
        follow::{Told, Trail},
        joined,
        texts::{Map, Texts, room},
    },
};

/// The copies of a text that a yank has ([`Yank::take_in`]).
#[derive(Clone, Copy, Default)]
struct Copies {
    /// Those no step lost, of the todo and the done file: the next step may
    /// have lost any of them.
    free: [u32; 2],
    /// Those of other steps, by file too, and, once one is asked for, those
    /// of them that the next step may have lost too.
    lost: [u32; 2],
    /// How many there were before any was lost, and, of both files, once one
    /// of `lost` is asked for, how many of those were gone before the next
    /// step or, if it is no later than the first loss, are gone that the yank
    /// has not.
    gone: Alike,
    /// Those of the todo file that are gone, and with the lines that stand.
    todo: u32,
    most: u32,
    /// [`YankLine::lost`], and of which files a line was lost.
    were: u32,
    of: [bool; 2],
}

impl Yank {
    /// Takes in the lost lines of the steps one input dropped, and the
    /// dependents those cut if there are any. Tells whether there are, and
    /// whether the yank changed: not when it had them all, unless it is not
    /// `ours`. Where only the paste will know that (`None`) and the answer
    /// would let a line go, it gives the yank as it is if not.
    pub(super) fn take_owed(
        &mut self,
        owed: Owed,
        ours: Option<bool>,
        hist: &History,
    ) -> (bool, bool, Option<Box<Self>>) {
        let near = owed.near.unwrap_or_default();
        let here = lines::here(&near);
        let (had, mut any) = (self.lines.len(), false);
        let held = owed.held.into_iter();
        let held = held.filter_map(|held| Some((held.stamp(hist)?, held)));
        for (stamp, mut held) in held {
            let later = self.lost_by.first().is_some_and(|by| by.1 < stamp);
            let (left, other) = held.left(hist);
            let texts = LazyCell::new(|| lines::here(&left));
            let left = |raw: &[u8]| {
                let other = other.zip(here.get(raw).copied());
                alike(raw, other, || texts.get(raw).copied())
            };
            let took = if let Held::Step(_, lines) = held {
                self.take_in(lines.lost(&here, left), (&here, left), later)
            } else {
                let lost = gone(held.lost(hist), &here, left);
                self.take_in(lost, (&here, left), later)
            };
            if took {
                self.lost_by.push((stamp, hist.now()));
            }
            any |= took;
        }
        if !any {
            return (false, false, None);
        }
        let mut other = None;
        let grew = self.lines.len() != had
            || ours.map_or_else(
                || {
                    other =
                        self.if_not_ours(&owed.links, &owed.followed, &here);
                    false
                },
                |ours| !ours,
            );
        if grew && !owed.cut {
            // what was just taken in is known to be gone
            let new = self.lines.split_off(had);
            self.keep_lost(&here);
            self.lines.extend(new);
        }
        self.keep_dropped(owed.links);
        self.takes.extend(owed.followed);
        #[cfg(debug_assertions)]
        debug_assert!(
            iter::once(&*self)
                .chain(other.as_deref())
                .all(|yank| yank.has_all(&owed.had)),
            "a yank found to have what a dropped step cut has it still"
        );
        (true, grew, other)
    }

    /// Whether the dependents `had`, of dropped steps, would be no news to
    /// the yank: each id's is of a line it has not, or the yank has some
    /// that the step cut ([`keep_cut`]).
    #[cfg(debug_assertions)]
    fn has_all(&self, had: &[(StepId, Cut)]) -> bool {
        let ids = self.lines.iter();
        let ids = ids.filter_map(|line| wanted_id(&line.raw, |_| true));
        let ids: crate::yank::texts::Set<_> = ids.collect();
        had.iter().all(|(step, cut)| {
            cut.keys().filter(|id| ids.contains(&id[..])).all(|id| {
                self.links.get(id).is_some_and(|links| links.by(*step))
            })
        })
    }

    /// The yank as it is if the clipboard holds another text, when that is
    /// not as it stands: of its lines that are lost only, with the
    /// dependents `links` of the steps that lost them, and those followed of
    /// the steps `takes`.
    fn if_not_ours(
        &self,
        links: &[(StepId, Cut)],
        takes: &[StepId],
        here: &Here<'_>,
    ) -> Option<Box<Self>> {
        let mut lost = lost(&self.lines, here);
        if self.lines.iter().all(|line| lost(line).is_some()) {
            return None;
        }
        let mut new = Box::new(self.clone());
        new.owed.clear();
        new.keep_lost(here);
        new.keep_dropped(links.to_vec());
        new.takes.extend(takes);
        Some(new)
    }

    /// Puts the dependents that the steps `dropped` cut with the lines of
    /// the yank: each id's with the first line that has it, unless that has
    /// some the step cut already.
    fn keep_dropped(&mut self, dropped: Vec<(StepId, Cut)>) {
        if dropped.is_empty() {
            return;
        }
        let ids: usize = dropped.iter().map(|(_, cut)| cut.len()).sum();
        let first = first_of(&self.lines, ids);
        for (step, cut) in dropped {
            keep_cut(&mut self.links, &first, (step, cut));
        }
    }

    /// Puts the dependents that the steps `taken` cut and `trail` follows with
    /// the lines, as [`Self::keep_dropped`] does. They are moved out of the
    /// trail if it is the `last` time that it is asked.
    pub(in crate::yank) fn take_trail(
        &mut self,
        trail: &mut Trail,
        taken: &[StepId],
        last: bool,
    ) {
        if !taken.iter().any(|step| trail.has(*step)) {
            return;
        }
        let all = if last {
            mem::take(&mut trail.yank.links)
        } else {
            trail.yank.links.clone()
        };
        let told = Told::new(trail, taken);
        let first = first_of(&self.lines, all.len());
        self.links
            .reserve(all.len().saturating_sub(self.links.len()));
        for (id, mut new) in all {
            let Some(line) = first.get(&id[..]) else {
                continue;
            };
            let told = told.of(new.line);
            new.line = *line;
            let to = match self.links.entry(id) {
                Entry::Vacant(to)
                    if new.turns().all(|t| told.has(t.owner())) =>
                {
                    to.insert(new);
                    continue;
                }
                Entry::Vacant(to) => to.insert(Links {
                    line: *line,
                    ..Links::default()
                }),
                Entry::Occupied(to) => to.into_mut(),
            };
            to.join(new, |step| told.has(step));
        }
    }

    /// Takes in `only`, the lines that only a step now dropped still holds.
    /// A line of the yank that reads the same is such a one, unless another
    /// step lost it: of those, as many are not as the step left, `left`, and
    /// the list `here` has no more, nor are those that were gone before the
    /// step, if it is `later` than the first loss. If it is not, it lost
    /// as many as are gone by [`YankLine::lost`] and the yank has not. Tells
    /// whether there are any.
    fn take_in<T>(
        &mut self,
        only: Vec<Only<T>>,
        (here, left): (&Here<'_>, impl Fn(&[u8]) -> Alike),
        later: bool,
    ) -> bool
    where
        T: AsRef<[u8]> + Into<Arc<[u8]>>,
    {
        if only.is_empty() {
            return false;
        }
        self.text.get_or_insert_with(|| joined(&self.lines));
        let (texts, places) = places(&self.lines, &only);
        let mut has = vec![Copies::default(); texts.all.len()];
        let yank = self.lines.iter().zip(&places);
        for (line, at) in yank.filter_map(|(l, at)| Some((l, (*at)?))) {
            has[at].put(line);
        }
        let lacks = only.iter().map(|one| {
            let raw = one.raw.as_ref();
            let has = texts.place(raw).map(|at| &mut has[at]);
            let Some(has) = has.filter(|has| has.any()) else {
                return Some(one.twins);
            };
            let stand = here.get(raw).copied().unwrap_or_default();
            has.lacks(one, (stand, later), || left(raw))
        });
        let lacks: Vec<_> = lacks.collect();
        for (line, at) in self.lines.iter_mut().zip(places) {
            if let Some(has) = at.and_then(|at| has.get(at)) {
                has.mark(line);
            }
        }
        let new = lacks.iter().filter(|lacks| lacks.is_some()).count();
        self.lines.reserve(new);
        let new = only.into_iter().zip(lacks);
        let new = new.filter_map(|(one, twins)| Some((one, twins?)));
        self.lines.extend(new.map(|(one, twins)| YankLine {
            raw: one.raw.into(),
            had: one.file.pick(twins.todo, 0),
            lost: Some(Level::of(twins.both)),
        }));
        true
    }

    /// Keeps [`YankLine::lost`] what it would be had none been lost, through
    /// the files `of` a write of ours, `record`, that now stand as it left
    /// them: more by what it put in, fewer by what it took out. A paste, done
    /// or undone, that put `back` the lines of a step which lost some of the
    /// yank counts for none: those are the lost ones.
    pub(crate) fn recount(
        &mut self,
        record: &UndoRecord,
        of: impl Fn(Source) -> bool,
        back: Option<u32>,
    ) {
        let counts =
            |line: &YankLine| line.lost.is_some() && !has_id(&line.raw);
        if self.lost_with(back) || !self.lines.iter().any(counts) {
            return;
        }
        let mut wrote = Map::<&[u8], Moved>::default();
        for (file, c) in record.changes().filter(|(file, _)| of(*file)) {
            wrote.entry(&c.after).or_default().put.add(file, 1);
            wrote.entry(&c.before).or_default().took.add(file, 1);
        }
        for line in self.lines.iter().filter(|line| counts(line)) {
            if let Some(of) = wrote.get_mut(&line.raw[..]) {
                of.lost.add(line.file(), 1);
            }
        }
        let lost = self.lines.iter_mut().filter(|line| counts(line));
        let moved =
            lost.filter_map(|l| wrote.get(&l.raw[..]).map(|of| (l, of)));
        moved.for_each(|(line, of)| of.count(line));
    }

    /// Whether the step with the stamp `step` lost lines of the yank.
    fn lost_with(&self, step: Option<u32>) -> bool {
        self.lost_by.iter().any(|by| Some(by.0) == step)
    }

    /// Lets go of the lines that are not lost, or that `here`, the list,
    /// has again, each with its dependents.
    fn keep_lost(&mut self, here: &Here<'_>) {
        let mut lost = lost(&self.lines, here);
        let keep = |line: &mut YankLine| {
            let were = lost(line);
            line.lost = were.map(|were| Level::of(were.both));
            if line.had > 0 {
                line.had = line.had.max(were.map_or(0, |were| were.todo));
            }
            were.is_some()
        };
        if self.links.is_empty() {
            self.lines.retain_mut(keep);
        } else {
            self.keep_linked(keep);
        }
    }

    /// Lets go of every line but those to `keep`, with its dependents, and
    /// gives the lines with dependents their new places. Not inlined: that
    /// makes the pass above, of a yank with no dependents, cost more.
    #[inline(never)]
    fn keep_linked(&mut self, mut keep: impl FnMut(&mut YankLine) -> bool) {
        // where each line goes, unless it is let go
        let mut places = Vec::with_capacity(self.lines.len());
        let mut next = 0;
        self.lines.retain_mut(|line| {
            let kept = keep(line);
            places.push(kept.then_some(next));
            next += usize::from(kept);
            kept
        });
        self.links.retain(|_, links| {
            let place = places.get(links.line).copied().flatten();
            links.line = place.unwrap_or_default();
            place.is_some()
        });
    }
}

impl Copies {
    fn any(&self) -> bool {
        self.free != [0; 2] || self.lost != [0; 2]
    }

    /// Counts `line`.
    fn put(&mut self, line: &YankLine) {
        let of = if line.lost.is_some() {
            &mut self.lost
        } else {
            &mut self.free
        };
        of[line.file().pick(0, 1)] += 1;
        if let Some(lost) = line.lost {
            self.gone.todo = self.gone.todo.max(line.had);
            self.gone.both = self.gone.both.max(lost.lines());
        }
        self.todo = self.lost[0];
    }

    /// Takes the next lost line, `one`, for a copy: tells [`YankLine::had`]
    /// and [`YankLine::lost`] of it if there is none. `stand` and `left` are
    /// how many stand and how many its step left.
    fn lacks<T>(
        &mut self,
        one: &Only<T>,
        (stand, later): (Alike, bool),
        left: impl FnOnce() -> Alike,
    ) -> Option<Alike> {
        if self.were == 0 && self.lost != [0; 2] {
            self.ask((stand, later), left());
        }
        self.were = one.twins.both + self.gone.both;
        let of = one.file.pick(0, 1);
        self.of[of] = true;
        let free = self.free[of] > 0;
        let (from, not) = if free {
            (&mut self.free[of], 0)
        } else {
            (&mut self.lost[of], self.gone.both)
        };
        let lacks = *from <= not;
        *from -= u32::from(!lacks);
        if of == 0 {
            self.todo += u32::from(lacks || free || later);
            self.most = stand.todo + self.todo;
        }
        lacks.then_some(Alike {
            todo: self.most,
            both: self.were,
        })
    }

    /// Counts of `gone`, `todo` and `lost` only what the next step may have
    /// lost or found gone, as their docs tell.
    fn ask(&mut self, (stand, later): (Alike, bool), left: Alike) {
        let all = self.lost[0] + self.lost[1];
        let not = if later { left.both } else { stand.both + all };
        self.gone.both = self.gone.both.saturating_sub(not);
        if later {
            // the others were back before the step
            let gone = self.gone.todo.saturating_sub(left.todo);
            self.todo = self.todo.min(gone);
        }
        let later = left.both.saturating_sub(stand.both);
        self.lost = self.lost.map(|n| n.saturating_sub(later));
    }

    /// Notes with `line`, one of the copies, what was lost.
    fn mark(&self, line: &mut YankLine) {
        if self.of[line.file().pick(0, 1)] {
            line.lost = Some(Level::of(self.were));
        }
        if line.had > 0 {
            line.had = line.had.max(self.most);
        }
    }
}

/// How many lines of a text a write of ours put in and took out, and how
/// many of them the yank has that are lost.
#[derive(Default)]
struct Moved {
    put: Alike,
    took: Alike,
    lost: Alike,
}

impl Moved {
    /// Counts them with `line`, a lost one that reads so.
    fn count(&self, line: &mut YankLine) {
        let both = |n: Level| Level::of(self.now(n.lines(), |of| of.both));
        line.lost = line.lost.map(both);
        if line.had > 0 {
            line.had = self.now(line.had, |of| of.todo).max(1);
        }
    }

    /// How many there are of it now in the files `of`, where there were `n`
    /// or, if more, those lost.
    fn now(&self, n: u32, of: impl Fn(Alike) -> u32) -> u32 {
        (n.max(of(self.lost)) + of(self.put)).saturating_sub(of(self.took))
    }
}

/// How many lines that read as `raw` a step left: those of the files it
/// `wrote`, and those the `other` file now has; 0 of a task that has an id.
fn alike(
    raw: &[u8],
    other: Option<(Source, Alike)>,
    wrote: impl FnOnce() -> Option<Alike>,
) -> Alike {
    if has_id(raw) {
        return Alike::default();
    }
    let mut left = wrote().unwrap_or_default();
    if let Some((file, now)) = other {
        left.add(file, now.of(file));
    }
    left
}

/// Those of `lost`, the lines a write that stopped left in neither file, that
/// are not back in `here`, the list, of which it left `left`.
fn gone<'a>(
    lost: impl Iterator<Item = (Source, &'a [u8])>,
    here: &Here<'_>,
    left: impl Fn(&[u8]) -> Alike,
) -> Vec<Only<&'a [u8]>> {
    let mut back = Back::new(left, iter::empty);
    let lost = lost.filter_map(|(file, raw)| {
        let twins = back.twins((file, raw), here.get(raw))?;
        Some(Only { file, raw, twins })
    });
    let lost: Vec<_> = lost.collect();
    debug_assert!(
        lost.iter().all(|one| one.file == lost[0].file),
        "a write that stopped lost lines of one file"
    );
    sought(lost.len());
    lost
}

/// The places of the texts of the fewer, of `lines` or `only`, and which of
/// them each of `lines` has.
fn places<'a, T: AsRef<[u8]>>(
    lines: &'a [YankLine],
    only: &'a [Only<T>],
) -> (Texts<'a>, Vec<Option<usize>>) {
    let mut texts = Texts::default();
    let yanked = lines.iter().map(|l| &l.raw[..]);
    let places = if only.len() < lines.len() {
        for one in only {
            texts.put(one.raw.as_ref());
        }
        yanked.map(|raw| texts.place(raw)).collect()
    } else {
        yanked.map(|raw| Some(texts.put(raw))).collect()
    };
    (texts, places)
}

/// Where each id of `lines` stands first, where about `ids` are asked for.
fn first_of(lines: &[YankLine], ids: usize) -> Map<&[u8], usize> {
    sought(lines.len());
    let yanked = lines.iter().enumerate().rev();
    let yanked = yanked
        .filter_map(|(at, line)| Some((wanted_id(&line.raw, |_| true)?, at)));
    // room for them at once: a map that grows hashes each again
    let mut first = room(ids.min(lines.len()));
    first.extend(yanked);
    first
}

/// Puts `cut`, the dependents the dropped step `step` cut, with `links`,
/// those of a yank: each id's at the line `first` gives the id.
fn keep_cut(
    links: &mut Cut,
    first: &Map<&[u8], usize>,
    (step, cut): (StepId, Cut),
) {
    links.reserve(cut.len());
    for (id, mut new) in cut {
        let Some(line) = first.get(&id[..]) else {
            continue;
        };
        new.line = *line;
        match links.entry(id) {
            // the usual: the yank has none of the id
            Entry::Vacant(to) => drop(to.insert(new)),
            Entry::Occupied(to) if to.get().by(step) => {}
            Entry::Occupied(to) => {
                to.into_mut().join(new, |_| true);
            }
        }
    }
}

/// [`YankLine::had`] and [`YankLine::lost`] of the next of `lines`, those of a
/// yank, as they are now, and none if it is not lost or `here`, the list, has
/// it again: of those that read so, as many are lost as it has fewer than
/// there were, first of the file that misses them.
fn lost(
    lines: &[YankLine],
    here: &Here<'_>,
) -> impl FnMut(&YankLine) -> Option<Alike> + use<> {
    let mut again = Map::<Arc<[u8]>, (Alike, Alike)>::default();
    let all = lines.iter().filter_map(|line| Some((line, line.lost?)));
    for (line, lost) in all {
        if here.contains_key(&line.raw[..]) {
            let of = again.entry(Arc::clone(&line.raw));
            let (n, were) = of.or_default();
            n.add(line.file(), 1);
            were.todo = were.todo.max(line.had);
            were.both = were.both.max(lost.lines());
        }
    }
    for (raw, (n, were)) in &mut again {
        were.todo = were.todo.max(n.todo);
        were.both = were.both.max(n.both);
        let stand = here.get(&raw[..]).copied().unwrap_or_default();
        let all = were.both.saturating_sub(stand.back(raw, 0));
        *n = n.share(all, were.todo.saturating_sub(stand.todo));
    }
    move |line| {
        let both = line.lost?.lines();
        let Some((left, were)) = again.get_mut(&line.raw[..]) else {
            let todo = line.had;
            return Some(Alike { todo, both });
        };
        left.take(line.file()).then_some(*were)
    }
}

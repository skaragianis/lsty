//! The steps the history dropped, of which the last yank owes the lines
//! that nothing else holds: what each held, and how a paste takes them in.

use std::{
    cell::LazyCell,
    collections::{HashMap, HashSet, hash_map::Entry},
    iter, mem,
    sync::Arc,
};

use lsty_core::{
    errs::{Count, Source},
    list::Snapshot,
    ops::{Change, FileRecord, Landing, UndoRecord},
    todotxt::{Kind, is_structural, raw_tokens, trim, wanted_id},
};

use super::{
    Given, Kept, Links, Unlinked, Yank, YankLine, todo_changes, todo_of,
    took_out, unlinked_by_id, unlinks,
};
use crate::{
    history::{History, Step, StepId, lost_text},
    model::Model,
    text::{shared, shared_end},
};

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

/// The dependents a step cut, by the id they waited for.
type Cut = HashMap<Vec<u8>, Links>;

/// The steps an input dropped, of which the yank has not worked out yet
/// which of the lines they held are lost.
#[derive(Clone, Debug, Default)]
pub(super) struct Owed {
    held: Vec<Held>,
    /// Of the list they were dropped on, the lines that may be one of their
    /// own or of the yank; `None` while that list is the one shown.
    near: Option<Vec<Arc<[u8]>>>,
    /// The input cut the yank: all of its lines stay.
    cut: bool,
    /// The dependents each of the steps cut, by the id they waited for, as
    /// the list they were dropped on has them, but for the steps held whole
    /// ([`Held::Linked`]): they go with the first line of the yank that has
    /// the id, if the steps lost a line.
    links: Vec<(StepId, Cut)>,
    /// The same of the steps whose dependents the yank had when they were
    /// dropped: none may be news to a yank that takes the lines.
    #[cfg(debug_assertions)]
    had: Vec<(StepId, Cut)>,
}

impl Owed {
    /// Gives what the step `step`, dropped on the list `now.0`, held, and
    /// keeps the dependents it cut: those followed since a link it cut came
    /// back, if one did. If none did, the yank has them already when it is
    /// the cut of this very step, `yanked` ([`Yank::cut`]): it kept them at
    /// each write of the step, each id's with the one line that has it. Else
    /// the settle works them out ([`Self::link`]), not the key that is
    /// refused.
    fn hold(
        &mut self,
        mut step: Step,
        yanked: Option<StepId>,
        #[cfg(debug_assertions)] now: (&Snapshot, &[Given]),
    ) -> Held {
        let id = step.id;
        let kept = step.aside.take().and_then(|aside| aside.kept);
        if let Some(kept) = kept {
            self.keep(id, kept.links_by(id));
        } else if may_cut(&step.rec) {
            if yanked != Some(id) {
                return Held::Linked(step.rec, id);
            }
            #[cfg(debug_assertions)]
            self.had.push((id, Yank::links_owed((id, &step.rec), now)));
        }
        Held::of(step.rec)
    }

    /// Works out the dependents of the steps held whole for them, on the
    /// list `now.0`, and holds those steps for their lines as any other.
    fn link(&mut self, now: (&Snapshot, &[Given])) {
        let held = mem::take(&mut self.held).into_iter().map(|held| {
            let Held::Linked(rec, step) = held else {
                return held;
            };
            self.keep(step, Yank::links_owed((step, &rec), now));
            Held::of(rec)
        });
        self.held = held.collect();
    }

    /// Keeps `cut`, the dependents the step `step` cut, if there are any.
    fn keep(&mut self, step: StepId, cut: Cut) {
        if !cut.is_empty() {
            self.links.push((step, cut));
        }
    }

    /// The text of each line held.
    fn texts<'a>(
        &'a self,
        hist: &'a History,
    ) -> impl Iterator<Item = &'a [u8]> {
        self.held.iter().flat_map(|held| held.texts(hist))
    }

    /// Whether these are steps kept half undone: whether their lines are
    /// lost only the paste can tell.
    fn half(&self) -> bool {
        self.held.iter().all(|held| matches!(held, Held::Half(..)))
    }
}

/// What a settle before the paste found, for the paste.
#[derive(Clone, Debug, Default)]
pub(super) enum Early {
    /// No step was settled since the last paste.
    #[default]
    No,
    /// None of them lost a line.
    Asked,
    /// The yank holds lost lines that no paste took up: the next puts it
    /// in whatever the clipboard holds. `unsent`: its text changed since
    /// the clipboard was given it.
    Lost { unsent: bool },
    /// The same, when the yank had every lost line and holds others too:
    /// it stands as it is if the clipboard still holds it, and is
    /// [`History::either`], of the lost lines only, if not. Both are
    /// followed until the paste reads the clipboard, and the text stays
    /// the one the clipboard was given. `unsent`: the lines changed since.
    Either { unsent: bool },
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
    /// A step that took a line out and may have cut a link, whole until
    /// the settle works out of it the dependents it cut ([`Owed::link`]).
    Linked(UndoRecord, StepId),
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
    /// Whether the step `rec` lost text. To take it apart costs more.
    fn any(rec: &UndoRecord) -> bool {
        if let Some(file) = rec.unwritten {
            return lost_text(rec, file);
        }
        !rec.tags_only() && rec.own().any(|(_, c)| !trim(&c.before).is_empty())
    }

    /// What the step `rec` held.
    fn of(rec: UndoRecord) -> Self {
        match rec.unwritten {
            Some(file) => Self::Stopped(rec, file),
            None => Self::Step(Lines::of(rec)),
        }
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
            Self::Step(_) | Self::Linked(..) => None,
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
            Self::Stopped(..) | Self::Half(..) | Self::Linked(..) => &[],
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
        let text = LazyCell::new(|| self.words_wrote());
        let wrote = LazyCell::new(|| {
            let (words, ends) = &*text;
            let starts = iter::once(0).chain(ends.iter().copied());
            let lines = starts.zip(ends);
            let lines = lines.filter_map(|(from, to)| words.get(from..*to));
            lines.collect::<HashSet<_>>()
        });
        let mut words = Vec::new();
        let lost = |l: &Lens| {
            !here.contains(&l.had[..])
                && (wrote.is_empty() || {
                    words.clear();
                    words_into(&mut words, &l.had);
                    !wrote.contains(&words[..])
                })
        };
        let lost: Vec<_> = self.all.iter().map(lost).collect();
        drop(wrote);
        let lines = self.all.into_iter().zip(lost);
        lines
            .filter(|(_, lost)| *lost)
            .map(|(l, _)| (l.file, l.had))
            .collect()
    }

    /// The words of the lines the step wrote, in one text, and where those of
    /// each line end in it; a blank one has none.
    fn words_wrote(&self) -> (Vec<u8>, Vec<usize>) {
        let (mut raw, mut words) = (Vec::new(), Vec::new());
        let ends = self.all.iter().filter_map(|l| {
            let rest = (l.wrote? as usize).checked_sub(1);
            let wrote = rest.map_or(&self.first, |at| &self.rest[at]);
            raw.clear();
            raw.extend_from_slice(&l.had[..l.start as usize]);
            raw.extend_from_slice(wrote.own());
            raw.extend_from_slice(&l.had[l.had.len() - l.end as usize..]);
            // to trim a line reads all of it: most start with a letter
            let blank = !raw.first().is_some_and(u8::is_ascii_graphic)
                && trim(&raw).is_empty();
            (!blank).then(|| {
                words_into(&mut words, &raw);
                words.len()
            })
        });
        let ends = ends.collect();
        (words, ends)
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

impl Yank {
    /// Whether no step is owed but those kept half undone: the state in
    /// which alone a yank follows a write, a reading or a turn of a step
    /// ([`Model::settle_owed`]).
    pub(super) fn settled(&self) -> bool {
        self.owed.iter().all(Owed::half)
    }

    /// Whether a paste may still give the text of a dropped step: also of an
    /// earlier one, settled since.
    const fn has_dropped(&self) -> bool {
        !(self.owed.is_empty() && matches!(self.early, Early::No))
    }

    /// Ends what a settle before the paste found, at the paste: the yank is
    /// `other` when it was to be that unless the clipboard holds it, and it
    /// is not `ours`. Tells whether it has lost lines that no paste took up,
    /// and whether it is to be copied out.
    fn end_early(
        &mut self,
        ours: bool,
        other: &mut Option<Box<Self>>,
    ) -> (bool, bool) {
        match mem::take(&mut self.early) {
            Early::No | Early::Asked => (false, false),
            Early::Lost { unsent } => (true, unsent || !ours),
            Early::Either { unsent } => {
                if let Some(mut other) = other.take().filter(|_| !ours) {
                    // the steps kept half undone are owed by either
                    other.owed = mem::take(&mut self.owed);
                    *self = *other;
                }
                (true, unsent || !ours)
            }
        }
    }

    /// Every dependent it keeps, and those of the steps owed: what ends for
    /// one ends for the other, so that no settle brings it in later.
    pub(super) fn kept_or_owed(&mut self) -> impl Iterator<Item = &mut Kept> {
        let owed = self.owed.iter_mut().flat_map(|owed| &mut owed.links);
        let owed = owed.flat_map(|(_, cut)| cut.values_mut());
        let links = self.links.values_mut().chain(owed);
        links.flat_map(|links| &mut links.kept)
    }

    /// Keeps what may be asked of the list `old`, the one a step was dropped
    /// on, once it is no longer shown, and works out the dependents that
    /// the steps owed cut.
    fn owes_of(&mut self, old: &Snapshot, hist: &History) {
        let Some(first) = self.owed.iter().position(|o| o.near.is_none())
        else {
            return;
        };
        for owed in &mut self.owed[first..] {
            owed.link((old, &hist.given));
        }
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
    /// was dropped on: all of them at the paste (`whole`), else all but
    /// those kept half undone. `ours` says whether the clipboard holds the
    /// yank, `None` when only the paste will know; `other` is the yank as it
    /// is if not ([`Early::Either`]), which this may make. Tells whether a
    /// line was lost, and whether the yank changed.
    fn settle(
        &mut self,
        (mut ours, whole): (Option<bool>, bool),
        hist: &History,
        other: &mut Option<Box<Self>>,
    ) -> (bool, bool) {
        let (mut lost, mut changed) = (false, false);
        for owed in mem::take(&mut self.owed) {
            if !whole && owed.half() {
                self.owed.push(owed);
                continue;
            }
            if let Some(other) = other {
                other.take_owed(owed.clone(), Some(true), hist);
            }
            let (any, grew, new) = self.take_owed(owed, ours, hist);
            if any {
                ours = Some(true);
            }
            lost |= any;
            changed |= grew;
            if new.is_some() {
                *other = new;
            }
        }
        (lost, changed)
    }

    /// Makes the text of the lines.
    fn join(&mut self) {
        let raws: Vec<_> = self.lines.iter().map(|l| &l.raw[..]).collect();
        self.text = raws.join(&b'\n');
    }

    /// Takes in the lost lines of the steps one input dropped, and the
    /// dependents those cut if there are any. Tells whether there are, and
    /// whether the yank changed: not when it had them all, unless it is not
    /// `ours`. Where only the paste will know that (`None`) and the answer
    /// would let a line go, it gives the yank as it is if not.
    fn take_owed(
        &mut self,
        owed: Owed,
        ours: Option<bool>,
        hist: &History,
    ) -> (bool, bool, Option<Box<Self>>) {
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
        if !any {
            return (false, false, None);
        }
        let mut other = None;
        let grew = self.lines.len() != had
            || ours.map_or_else(
                || {
                    other = self.if_not_ours(&owed.links, &here);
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
        let ids: HashSet<_> = ids.collect();
        had.iter().all(|(step, cut)| {
            cut.keys().filter(|id| ids.contains(&id[..])).all(|id| {
                self.links.get(id).is_some_and(|links| links.by(*step))
            })
        })
    }

    /// The yank as it is if the clipboard holds another text, when that is
    /// not as it stands: of its lines that are lost only, with the
    /// dependents `links` of the steps that lost them.
    fn if_not_ours(
        &self,
        links: &[(StepId, Cut)],
        here: &HashSet<&[u8]>,
    ) -> Option<Box<Self>> {
        if self.lines.iter().all(|l| lost(l, here)) {
            return None;
        }
        let mut new = Box::new(self.clone());
        new.owed.clear();
        new.keep_lost(here);
        new.keep_dropped(links.to_vec());
        Some(new)
    }

    /// Puts the dependents that the steps `dropped` cut with the lines of
    /// the yank: each id's with the first line that has it, unless that has
    /// some the step cut already.
    fn keep_dropped(&mut self, dropped: Vec<(StepId, Cut)>) {
        if dropped.is_empty() {
            return;
        }
        // where each id stands first
        sought(self.lines.len());
        let yanked = self.lines.iter().enumerate().rev();
        let yanked = yanked.filter_map(|(at, line)| {
            Some((wanted_id(&line.raw, |_| true)?, at))
        });
        // room for them at once: a map that grows hashes each again
        let ids: usize = dropped.iter().map(|(_, cut)| cut.len()).sum();
        let mut first: HashMap<&[u8], usize> =
            HashMap::with_capacity(ids.min(self.lines.len()));
        first.extend(yanked);
        for (step, cut) in dropped {
            keep_cut(&mut self.links, &first, (step, cut));
        }
    }

    /// Takes in `only`, the lines that only a step now dropped still holds
    /// ([`Lines::lost`]). Tells whether there are any.
    fn take_in<T>(&mut self, only: Vec<(Source, T)>) -> bool
    where
        T: AsRef<[u8]> + Into<Box<[u8]>>,
    {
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
                    raw: raw.into(),
                    had: file.pick(1, 0),
                    lost: true,
                },
            ),
        );
        true
    }

    /// Lets go of the lines that are not lost, or that `here`, the list,
    /// has again, each with its dependents.
    fn keep_lost(&mut self, here: &HashSet<&[u8]>) {
        if self.links.is_empty() {
            self.lines.retain(|line| lost(line, here));
        } else {
            self.keep_linked(|line| lost(line, here));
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
            let place = places[links.line];
            links.line = place.unwrap_or_default();
            place.is_some()
        });
    }
}

/// Puts `cut`, the dependents the dropped step `step` cut, with `links`,
/// those of a yank: each id's at the line `first` gives the id.
fn keep_cut(
    links: &mut Cut,
    first: &HashMap<&[u8], usize>,
    (step, cut): (StepId, Cut),
) {
    links.reserve(cut.len());
    for (id, mut new) in cut {
        let Some(line) = first.get(&id[..]) else {
            continue;
        };
        new.line = *line;
        match links.entry(id) {
            // the usual: nothing to weigh them against, and no copy
            Entry::Vacant(to) => drop(to.insert(new)),
            Entry::Occupied(to) if to.get().by(step) => {}
            Entry::Occupied(to) => {
                let to = to.into_mut();
                to.names.extend(new.names);
                to.cut(new.kept.into_iter());
            }
        }
    }
}

/// Whether the line of a yank is lost, and `here`, the list, lacks it.
fn lost(line: &YankLine, here: &HashSet<&[u8]>) -> bool {
    line.lost && !here.contains(&line.raw[..])
}

impl Yank {
    /// The dependents that the step `step` cut or took, of those followed.
    fn links_by(mut self, step: StepId) -> Cut {
        for links in self.links.values_mut() {
            links.kept.retain(|k| k.cut_or_took(step));
        }
        self.links
    }

    /// The dependents the dropped step `step` of `rec` cut, as they stand
    /// in `list`.
    fn links_owed(
        (step, rec): (StepId, &UndoRecord),
        (list, given): (&Snapshot, &[Given]),
    ) -> Cut {
        let Some(file) = wrote_todo(rec) else {
            return HashMap::new();
        };
        let off = unlinked_by_id(file, |_| true);
        let mut cut = Self::cut_of(step, &file.changes, &off, given);
        if !cut.links.is_empty() {
            cut.read(&Landing::since(rec, list));
        }
        cut.links
    }

    /// The dependents `off` that the step `step` cut by `changes`, as a yank
    /// of the lines it took out.
    pub(super) fn cut_of(
        step: StepId,
        changes: &[Change],
        off: &Unlinked,
        given: &[Given],
    ) -> Self {
        let has = |c: &&Change| {
            took_out(c)
                && wanted_id(&c.before, |id| off.contains_key(id)).is_some()
        };
        let lines = changes.iter().filter(has).map(|c| YankLine {
            raw: c.before.as_slice().into(),
            had: 0,
            lost: false,
        });
        let mut yank = Self {
            lines: lines.collect(),
            ..Self::default()
        };
        yank.cut(step, off, given);
        yank
    }
}

/// What `rec` did to the todo file, unless it stopped before it wrote it.
pub(super) fn wrote_todo(rec: &UndoRecord) -> Option<&FileRecord> {
    todo_of(rec).filter(|_| rec.unwritten != Some(Source::Todo))
}

/// Whether the step `rec` took a line out of the todo file and may have
/// taken a link off.
fn may_cut(rec: &UndoRecord) -> bool {
    let any = |of: fn(&Change) -> bool| todo_changes(rec).iter().any(of);
    wrote_todo(rec).is_some() && any(took_out) && any(unlinks)
}

/// Adds the person's own text of the line `raw` to `words`, a space after each
/// word: all but the tags that lsty writes or acts on. A `file:` is the
/// person's.
fn words_into(words: &mut Vec<u8>, raw: &[u8]) {
    let own = |key: &[u8]| {
        key == b"file" || key != b"wontdo" && !is_structural(key, true)
    };
    for t in raw_tokens(raw).filter(|t| t.kind != Kind::Tag || own(t.key)) {
        words.extend_from_slice(t.text);
        words.push(b' ');
    }
}

impl Model {
    /// Keeps the steps the input dropped, for the lines that only they still
    /// hold: a paste adds them to those of the last yank that an earlier drop
    /// put there and no paste took; or, when the input `cut` the last yank,
    /// to all of its lines. Which they are is worked out before the next
    /// write, reading or turn of a step ([`Self::settle_owed`]), else by the
    /// paste.
    pub(crate) fn hold_dropped(&mut self, cut: bool) {
        let mut dropped = mem::take(&mut self.hist.dropped);
        let left = mem::take(&mut self.hist.left);
        if dropped.is_empty() && left.is_empty() {
            return;
        }
        dropped.retain(|step| Held::any(&step.rec));
        let yank = if dropped.is_empty() && left.is_empty() {
            self.clip.as_mut()
        } else {
            Some(self.clip.get_or_insert_default())
        };
        let Some(yank) = yank else {
            return;
        };
        let yanked = yank.cut.take();
        if !dropped.is_empty() {
            let mut owed = Owed {
                cut,
                ..Owed::default()
            };
            let held = dropped.into_iter().map(|step| {
                owed.hold(
                    step,
                    yanked,
                    #[cfg(debug_assertions)]
                    (&self.snap, &self.hist.given),
                )
            });
            owed.held = held.collect();
            yank.owed.reserve_exact(1);
            yank.owed.push(owed);
        }
        if !left.is_empty() {
            let left = left.into_iter();
            yank.owed.push(Owed {
                held: left
                    .map(|(step, file)| Held::Half(step, file))
                    .collect(),
                cut,
                ..Owed::default()
            });
        }
        if yank.has_dropped() {
            self.message.push(Count::Dropped);
        }
    }

    /// Works out the lines of the steps the last yank owes, and the
    /// dependents that go with them, on the list shown: before a write, a
    /// reading or a turn of a step follows the input that dropped them, so
    /// that none of those meets a line still owed. What the clipboard holds
    /// is the paste's to ask.
    pub(crate) fn settle_owed(&mut self) {
        let Some(yank) = self.clip.as_mut().filter(|y| !y.owed.is_empty())
        else {
            return;
        };
        yank.owes_of(&self.snap, &self.hist);
        if yank.owed.iter().all(Owed::half) {
            return;
        }
        let (ours, mut unsent) = match mem::take(&mut yank.early) {
            Early::No | Early::Asked => (None, false),
            Early::Lost { unsent } | Early::Either { unsent } => {
                (Some(true), unsent)
            }
        };
        let mut other = self.hist.either.take();
        let (lost, changed) =
            yank.settle((ours, false), &self.hist, &mut other);
        unsent |= changed;
        yank.early = match other {
            Some(_) => Early::Either { unsent },
            None if lost || ours.is_some() => Early::Lost { unsent },
            None => Early::Asked,
        };
        self.hist.either = other;
    }

    /// Works out the lines of the steps the last yank still owes; `read` is
    /// what the clipboard holds. Tells whether the paste is to put the yank
    /// in whatever that is, and to copy it out.
    pub(super) fn settle_yank(&mut self, read: Option<&[u8]>) -> bool {
        let Some(yank) = self.clip.as_mut() else {
            return false;
        };
        let ours = read.is_none_or(|text| text == yank.text);
        let (had, mut own) = yank.end_early(ours, &mut self.hist.either);
        if !yank.owed.is_empty() {
            yank.owes_of(&self.snap, &self.hist);
            let ours = (Some(ours || had), true);
            own |= yank.settle(ours, &self.hist, &mut None).1;
        }
        if own {
            // only now: no key before the paste reads the text
            yank.join();
        }
        if yank.lines.is_empty() {
            self.clip = None;
        }
        own
    }
}

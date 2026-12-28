//! The steps the history dropped, of which the last yank owes the lines
//! that nothing else holds: what each held, and how a paste takes them in.

use std::{
    cell::LazyCell,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use lsty_core::{
    errs::{Count, Source},
    list::Snapshot,
    ops::UndoRecord,
    todotxt::{Kind, Line, is_structural, trim},
};

use super::{At, Yank, YankLine};
use crate::{
    history::{History, StepId, lost_text},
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

/// The steps an input dropped, of which the yank has not worked out yet
/// which of the lines they held are lost.
#[derive(Clone, Debug)]
pub(super) struct Owed {
    held: Vec<Held>,
    /// Of the list they were dropped on, the lines that may be one of their
    /// own or of the yank; `None` while that list is the one shown.
    near: Option<Vec<Arc<[u8]>>>,
    /// The input cut the yank: all of its lines stay.
    cut: bool,
}

impl Owed {
    /// The text of each line held.
    pub(super) fn texts<'a>(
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

impl Model {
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

    /// Works out the lines of the steps the last yank owes; `read` is what
    /// the clipboard holds. Tells whether the yank changed.
    pub(super) fn settle_yank(&mut self, read: Option<&[u8]>) -> bool {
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
}

//! The lines a dropped step held, and which of them only it still holds.

use std::{cell::LazyCell, iter, sync::Arc};

use lsty_core::{
    errs::Source,
    list::Near,
    ops::UndoRecord,
    todotxt::{Nr, trim, wanted_id},
};

use super::words_into;
use crate::{
    text::{shared, shared_end},
    yank::{
        texts::{Map, Set, room},
        took_out,
    },
};

/// The lines a step held, each with the line the step wrote in its place, of
/// which only what differs is kept.
#[derive(Clone, Debug, Default)]
pub(super) struct Lines {
    pub(super) all: Vec<Lens>,
    /// The lines written, the first and the rest, of which the run that
    /// differs from the one before in its own bytes is kept once.
    first: Written,
    rest: Vec<Written>,
    /// Of a step that took a line out, every line it left.
    pub(super) left: Left,
}

/// The lines of each file a step wrote, as it left them, and the file it did
/// not write, if one: that is taken to have what the list now has.
pub(super) type Left = (Near, Option<Source>);

/// The file that `rec` has no lines of.
fn other(rec: &UndoRecord) -> Option<Source> {
    let [one] = &rec.files[..] else {
        return None;
    };
    Some(one.source.pick(Source::Done, Source::Todo))
}

/// A line that only a dropped step holds.
pub(super) struct Only<T> {
    pub(super) file: Source,
    pub(super) raw: T,
    /// How many read so before the step, without the lost ones after it; of
    /// one of which none stand, 1. Of the todo file, told only of a line of
    /// it, without those that stand no more.
    pub(super) twins: Alike,
}

/// How many lines read the same.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Alike {
    /// Of the todo file.
    pub(super) todo: u32,
    /// Of both files.
    pub(super) both: u32,
}

impl Alike {
    /// Counts `n` more, of `file`.
    pub(super) fn add(&mut self, file: Source, n: u32) {
        self.todo += file.pick(n, 0);
        self.both += n;
    }

    /// How many of the lost lines that read as `raw`, as these that stand do,
    /// are back, where a step left `left`: all, if it has an id.
    pub(super) fn back(self, raw: &[u8], left: u32) -> u32 {
        if has_id(raw) {
            return u32::MAX;
        }
        self.both.saturating_sub(left)
    }

    /// How many of `file`.
    pub(super) fn of(self, file: Source) -> u32 {
        file.pick(self.todo, self.both - self.todo)
    }

    /// Takes one of `file` from them, if there is one.
    pub(super) fn take(&mut self, file: Source) -> bool {
        let any = self.of(file) > 0;
        if any {
            self.todo -= file.pick(1, 0);
            self.both -= 1;
        }
        any
    }

    /// `all` of these, of which the todo file is due `todo`: more of it only
    /// where the done file has too few.
    pub(super) fn share(self, all: u32, todo: u32) -> Self {
        let least = all.saturating_sub(self.of(Source::Done));
        let todo = self.todo.min(todo).max(least).min(all);
        Self { todo, both: all }
    }
}

/// Whether `raw` is a task that has an id. It is one, however many lines read
/// so: they are not counted, and are back once one stands in either file.
pub(super) fn has_id(raw: &[u8]) -> bool {
    wanted_id(raw, |_| true).is_some()
}

/// How many lines of a list have each text.
pub(super) type Here<'a> = Map<&'a [u8], Alike>;

/// Each text of `lines`, with how many have it.
pub(super) fn count(lines: &[Arc<[u8]>]) -> Map<&[u8], u32> {
    // sized at once: a map that grows hashes them all again
    let mut here = room(lines.len());
    for raw in lines {
        *here.entry(&raw[..]).or_default() += 1;
    }
    here
}

/// Each text of the lines of a list, with how many have it.
pub(super) fn here((lines, todo): &Near) -> Here<'_> {
    let mut here: Here<'_> = room(lines.len());
    let (todo, done) = lines.split_at(*todo);
    for (file, lines) in [(Source::Todo, todo), (Source::Done, done)] {
        for raw in lines {
            here.entry(&raw[..]).or_default().add(file, 1);
        }
    }
    here
}

/// Which of the lines a step took out are back where others read the same: as
/// many as more stand than it left.
pub(super) struct Back<'a, F> {
    left: F,
    /// How many it took out of each text, if they were of both files.
    took: Here<'a>,
    /// Those of each text not met yet, and how many read so up to the last.
    alike: Map<Vec<u8>, (Alike, Alike)>,
}

impl<'a, F: Fn(&[u8]) -> Alike> Back<'a, F> {
    /// Of a step that left `left` of each text and took out `took`.
    pub(super) fn new<I: Iterator<Item = (Source, &'a [u8])>>(
        left: F,
        took: impl Fn() -> I,
    ) -> Self {
        let mut files = took().map(|(file, _)| file);
        let first = files.next();
        let mut all = Here::default();
        if files.any(|file| Some(file) != first) {
            for (file, raw) in took() {
                all.entry(raw).or_default().add(file, 1);
            }
        }
        Self {
            left,
            took: all,
            alike: Map::default(),
        }
    }

    /// Of the next line `raw` of `file`, of which `stand` stand, how many
    /// read so up to it if it is lost ([`Only::twins`]).
    pub(super) fn twins(
        &mut self,
        (file, raw): (Source, &[u8]),
        stand: Option<&Alike>,
    ) -> Option<Alike> {
        let Some(stand) = stand else {
            return Some(Alike { todo: 1, both: 1 });
        };
        let all = || {
            let left = (self.left)(raw);
            let both = stand.both.max(left.both);
            let n = stand.back(raw, left.both);
            let mut took = Alike::default();
            took.add(file, n);
            let took = self.took.get(raw).copied().unwrap_or(took);
            // first of the file that has more than the step left
            let back = took.share(n, stand.todo.saturating_sub(left.todo));
            (back, Alike { both, ..*stand })
        };
        let all = self.alike.entry(raw.to_vec()).or_insert_with(all);
        if all.0.take(file) {
            return None;
        }
        all.1.add(Source::Todo, 1);
        Some(all.1)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Lens {
    pub(super) file: Source,
    pub(super) had: Vec<u8>,
    /// Of the line written: the bytes it shares with the start and with the
    /// end of the one held, and which of those kept has the ones between.
    start: u32,
    end: u32,
    /// `None` for one that has the words of no line held.
    wrote: Option<u32>,
    /// Where both stood, when that is one place.
    pub(super) at: Option<Nr>,
}

impl Lens {
    /// The start and the end that the line written has too.
    fn shared(&self) -> (&[u8], &[u8]) {
        let start = self.had.get(..self.start as usize);
        let end = self.had.get(self.had.len() - self.end as usize..);
        (start.unwrap_or_default(), end.unwrap_or_default())
    }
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
pub(super) fn sought(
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
        let end = self.text.len() - self.end as usize;
        self.text.get(self.start as usize..end).unwrap_or_default()
    }
}

impl Lines {
    pub(super) fn of(mut rec: UndoRecord) -> Self {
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
            left: if rec.own().any(|(_, c)| took_out(c)) {
                (rec.take_post(), other(&rec))
            } else {
                Left::default()
            },
        };
        for (file, c) in rec.into_own() {
            let at = c.nr_before.filter(|_| c.nr_before == c.nr_after);
            let (had, wrote) = (c.before, c.after);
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
                    at,
                });
            } else {
                lines.put((file, at), had, wrote);
            }
        }
        lines
    }

    fn put(
        &mut self,
        (file, at): (Source, Option<Nr>),
        had: Vec<u8>,
        wrote: Vec<u8>,
    ) {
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
            at,
        });
    }

    /// The lines that only the step holds: those its undo would have put
    /// back that `here`, the list, lacks, unless a line it itself wrote has
    /// their words. `left` is how many it left of each text.
    pub(super) fn lost(
        self,
        here: &Here<'_>,
        left: impl Fn(&[u8]) -> Alike,
    ) -> Vec<Only<Vec<u8>>> {
        sought(self.all.len());
        // a cut wrote none: the words of its lines are then not read
        let text = LazyCell::new(|| self.words_wrote());
        let wrote = LazyCell::new(|| {
            let (words, ends) = &*text;
            let starts = iter::once(0).chain(ends.iter().copied());
            let line = |(from, to): (_, &usize)| words.get(from..*to);
            let lines = starts.zip(ends).map(line);
            lines.map(Option::unwrap_or_default).collect::<Set<_>>()
        });
        let took = || {
            let took = self.all.iter().filter(|l| self.took_out(l));
            took.map(|l| (l.file, &l.had[..]))
        };
        let (mut words, mut back) = (Vec::new(), Back::new(left, took));
        // how many read as it did, if it is lost
        let mut lost = |l: &Lens| {
            let raw = &l.had[..];
            let stand = here.get(raw);
            if stand.is_some() && !self.took_out(l) {
                return None;
            }
            let twins = back.twins((l.file, raw), stand)?;
            let lost = wrote.is_empty() || {
                words.clear();
                words_into(&mut words, raw);
                !wrote.contains(&words[..])
            };
            lost.then_some(twins)
        };
        let lost: Vec<_> = self.all.iter().map(&mut lost).collect();
        drop(wrote);
        let lines = self.all.into_iter().zip(lost);
        let only = lines.filter_map(|(l, twins)| {
            Some(Only {
                file: l.file,
                raw: l.had,
                twins: twins?,
            })
        });
        only.collect()
    }

    /// Whether the step left no line in the place of `line`.
    fn took_out(&self, line: &Lens) -> bool {
        line.start == 0
            && line.end == 0
            && line.wrote.is_some_and(|at| self.wrote(at).own().is_empty())
    }

    /// The line written of the place `at` ([`Lens::wrote`]).
    fn wrote(&self, at: u32) -> &Written {
        let rest = (at as usize).checked_sub(1);
        rest.and_then(|at| self.rest.get(at)).unwrap_or(&self.first)
    }

    /// The lines the step wrote, `None` for one of which that is not kept.
    pub(super) fn written(&self) -> impl Iterator<Item = Option<Vec<u8>>> {
        self.all.iter().map(|l| {
            let mut raw = Vec::new();
            self.write(l, l.wrote?, &mut raw);
            Some(raw)
        })
    }

    /// Whether the line it wrote in the place of `l` is surely `raw`.
    pub(super) fn writes(&self, l: &Lens, raw: &[u8]) -> bool {
        let (start, end) = l.shared();
        let own = raw.strip_prefix(start);
        let own = own.and_then(|own| own.strip_suffix(end));
        l.wrote.is_some_and(|at| own == Some(self.wrote(at).own()))
    }

    /// Writes the line written in the place of `l`, `at` ([`Lens::wrote`]),
    /// to `raw`.
    fn write(&self, l: &Lens, at: u32, raw: &mut Vec<u8>) {
        let (start, end) = l.shared();
        raw.extend_from_slice(start);
        raw.extend_from_slice(self.wrote(at).own());
        raw.extend_from_slice(end);
    }

    /// The words of the lines the step wrote, in one text, and where those of
    /// each line end in it; a blank one has none.
    fn words_wrote(&self) -> (Vec<u8>, Vec<usize>) {
        let (mut raw, mut words) = (Vec::new(), Vec::new());
        let ends = self.all.iter().filter_map(|l| {
            raw.clear();
            self.write(l, l.wrote?, &mut raw);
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

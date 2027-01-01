//! Where the lines a dropped cut left stand in the list, carried through the
//! records of the steps written after it.

use std::{borrow::Cow, cell::LazyCell, iter, mem, sync::Arc};

use lsty_core::{
    errs::Source,
    list::Snapshot,
    ops::{FileRecord, Landing, Stand, UndoRecord},
    todotxt::Nr,
};

use super::{
    Cut, Held, Owed, Whole,
    lines::{Lines, count, sought},
    wrote_todo,
};
use crate::{
    track::followed,
    yank::{
        Cutting, Past, Yank,
        texts::{Map, Set, room},
        unlinked_by_id,
    },
};

/// Where each todo line of a step stands in the list, where that is known.
type Places = Vec<Option<usize>>;

/// Each text that some steps wrote, where that is known of all.
type Wrote<'a> = Option<Set<Cow<'a, [u8]>>>;

/// The steps held whole written after one, and so dropped before it, to follow
/// through them where the lines it left stand in the list. Each is told by its
/// [`Step::stamp`]: the undo of an earlier step may be the later write.
///
/// [`Step::stamp`]: crate::history::Step::stamp
pub(super) struct Later<'a> {
    list: &'a Snapshot,
    /// Those not followed through yet, the last written first.
    pub(super) left: Vec<(u32, &'a UndoRecord)>,
    /// Those followed through.
    after: Vec<&'a UndoRecord>,
    /// The first written of the others, and where each todo line it read
    /// stands in the list, where that is known.
    first: Option<(u32, &'a UndoRecord, Places)>,
    past: &'a Past,
    /// The dependents the yank has.
    links: &'a Cut,
    /// The steps owed before, and those owed now.
    owed: [&'a [Owed]; 2],
}

impl<'a> Later<'a> {
    pub(super) const fn new(
        (list, past): (&'a Snapshot, &'a Past),
        links: &'a Cut,
        owed: [&'a [Owed]; 2],
    ) -> Self {
        Self {
            list,
            left: Vec::new(),
            after: Vec::new(),
            first: None,
            past,
            links,
            owed,
        }
    }

    /// What the steps after `step` wrote, those before `next` if there is
    /// one: of a cut settled before, by what is kept of it. `None` when that
    /// is not known of one.
    fn wrote(&self, step: u32, next: Option<u32>) -> Wrote<'a> {
        let after = next.map_or(&self.after[..], |_| &[]).iter();
        let after = after.filter_map(|rec| wrote_todo(rec));
        let after = after.flat_map(|file| {
            let nr = file.changes.iter().filter_map(|c| c.nr_after);
            nr.filter_map(|nr| file.post().get(nr.index()))
        });
        let owed = || self.owed.into_iter().flatten();
        let links = owed().flat_map(|owed| &owed.links);
        let links = iter::once(self.links).chain(links.map(|(_, cut)| cut));
        let kept = links.flat_map(Cut::values);
        let kept = kept
            .flat_map(|l| l.kept.iter().flat_map(|kept| kept.left(&l.older)));
        // what those the history still has wrote is before all of these, or
        // undone by others it has
        let kept = kept.filter(|(by, _)| {
            let by = self.past.dropped.get(by);
            by.is_some_and(|by| between(*by, step, next))
        });
        let kept = kept.map(|(_, left)| &left[..]);
        let apart = self.apart(step, next);
        let apart = apart.flat_map(|(_, lines)| lines.written());
        let known = after.map(|raw| &raw[..]).chain(kept);
        let known = known.map(|raw| Some(Cow::Borrowed(raw)));
        known.chain(apart.map(|raw| raw.map(Cow::Owned))).collect()
    }

    /// The steps owed after `step`, and before `next` if there is one, that
    /// are held for their lines alone.
    fn apart(
        &self,
        step: u32,
        next: Option<u32>,
    ) -> impl Iterator<Item = (u32, &'a Lines)> {
        let owed = self.owed.into_iter().flatten();
        owed.flat_map(|owed| &owed.held)
            .filter_map(move |held| match held {
                Held::Step(by, lines) => {
                    between(*by, step, next).then_some((*by, lines))
                }
                Held::Stopped(..)
                | Held::Half(..)
                | Held::Whole(_)
                | Held::Refused(..) => None,
            })
    }

    /// The lines that those held apart between `step` and `next`, if there is
    /// one, wrote over, each with where it was: of each step, as one line may
    /// have been written more than once.
    fn over(&self, step: u32, next: Option<u32>) -> Set<(usize, &'a [u8])> {
        let apart = self.apart(step, next);
        let all = apart.flat_map(|(_, lines)| &lines.all);
        let all = all.filter(|l| l.file == Source::Todo);
        all.filter_map(|l| Some((l.at?.index(), &l.had[..])))
            .collect()
    }

    /// Whether `next` read what the step of `rec` left but for what those held
    /// apart wrote between the two: each todo line is then where it was.
    fn plays(
        &self,
        (step, rec): (u32, &UndoRecord),
        (to, next): (u32, &UndoRecord),
    ) -> bool {
        let mut apart: Vec<_> = self.apart(step, Some(to)).collect();
        let files = wrote_todo(rec).zip(wrote_todo(next));
        let Some((left, read)) = files.filter(|_| !apart.is_empty()) else {
            return false;
        };
        apart.sort_unstable_by_key(|(by, _)| *by);
        let (left, read) = (left.post(), read.pre());
        let most = apart.iter().map(|(_, lines)| lines.all.len()).sum();
        // by where each line is, what the last of them wrote there
        let mut wrote = room(most);
        let all = apart.iter().flat_map(|(_, lines)| {
            let todo = lines.all.iter().filter(|l| l.file == Source::Todo);
            todo.map(move |l| (*lines, l))
        });
        let found = all.fold(true, |found, (by, l)| {
            let at = l.at.map(Nr::index);
            let last = at.and_then(|at| wrote.insert(at, (by, l)));
            let had = last.map_or_else(
                || at.and_then(|at| left.get(at)).map(|raw| **raw == *l.had),
                |(by, last)| Some(by.writes(last, &l.had)),
            );
            found && had == Some(true)
        });
        let lines = left.iter().zip(read).enumerate();
        found
            && left.len() == read.len()
            && lines.into_iter().all(|(at, (left, read))| {
                let wrote = wrote.get(&at);
                wrote.map_or(left == read, |(by, l)| by.writes(l, read))
            })
    }

    /// How the lines that the step `step`, `rec`, left lie in what the next
    /// step followed read or, with none, in the list; `None` where each is
    /// where it was ([`Self::plays`]).
    fn landing(&self, step: u32, rec: &UndoRecord) -> Option<Landing> {
        match &self.first {
            None => Some(Landing::since(rec, self.list)),
            Some((to, next, _)) => {
                let plays = self.plays((step, rec), (*to, next));
                (!plays).then(|| Landing::between(rec, next))
            }
        }
    }

    /// Where a todo line that the step `step`, `rec`, left stands in the list,
    /// by the `landing` of it and the steps followed: not where that is in
    /// doubt ([`Landing::stand`]), nor where one held apart since wrote other
    /// words on it, or may have left another that reads so; nor one with a
    /// twin that one wrote on, or that is no more right below the line it was
    /// below, as the two may have changed places.
    fn hop(
        &self,
        step: u32,
        rec: &UndoRecord,
        landing: Option<&Landing>,
    ) -> impl Fn(usize) -> Option<usize> {
        let next = self.first.as_ref();
        let to = next.map(|n| n.0);
        let wrote = LazyCell::new(move || self.wrote(step, to));
        let over = LazyCell::new(move || self.over(step, to));
        let twins = LazyCell::new(move || {
            let twins = Twins::of(rec);
            let near = twins.near(landing);
            (twins, near)
        });
        let past = move |at: usize| {
            let left = wrote_todo(rec)?.post().get(at)?;
            let to = landing
                .map_or(Some(at), |landing| landing.stand(Some(at)).line())?;
            let over = || over.contains(&(at, &left[..]));
            let mixed = || {
                twins.0.has(at) && (twins.1.get(at) != Some(&true) || over())
            };
            if landing.is_some() && mixed() {
                return None;
            }
            let raw = match next {
                Some((_, rec, _)) => &wrote_todo(rec)?.pre().get(to)?[..],
                None => self.list.todo().lines.get(to)?.raw(),
            };
            let same = match landing {
                None => words(left).eq(words(raw)),
                Some(_) => !may_be(raw, &wrote),
            };
            same.then_some(to)
        };
        let still = landing.is_some_and(Landing::is_same);
        move |at| {
            let at = if still { at } else { past(at)? };
            next.map_or(Some(at), |(_, _, stands)| *stands.get(at)?)
        }
    }

    /// Where a todo line that the step `step`, `rec`, left lies in the list by
    /// `since` alone: not where it has a twin, or where the steps after may
    /// have left another that reads so.
    fn lies(
        &self,
        step: u32,
        rec: &UndoRecord,
        since: &Landing,
    ) -> impl Fn(Option<usize>) -> Stand {
        let wrote = LazyCell::new(move || self.wrote(step, None));
        let twins = LazyCell::new(|| Twins::of(rec));
        let lines = &self.list.todo().lines;
        move |from| match since.stand(from) {
            Stand::At(at)
                if from.is_none_or(|from| twins.has(from))
                    || lines
                        .get(at)
                        .is_none_or(|l| may_be(l.raw(), &wrote)) =>
            {
                Stand::Lost
            }
            stand @ (Stand::At(_) | Stand::Gone | Stand::Lost) => stand,
        }
    }

    /// Follows the lines through each step written after the next one asked.
    fn follow(&mut self) {
        for (step, rec) in mem::take(&mut self.left) {
            let Some(file) = wrote_todo(rec) else {
                continue;
            };
            let mut map = followed(file);
            sought(map.len());
            let landing = self.landing(step, rec);
            let hop = self.hop(step, rec, landing.as_ref());
            for to in &mut map {
                *to = to.and_then(&hop);
            }
            drop(hop);
            self.after.push(rec);
            self.first = Some((step, rec, map));
        }
    }
}

/// Whether the step `by` was written after `step`, and before `next` if there
/// is one.
fn between(by: u32, step: u32, next: Option<u32>) -> bool {
    by > step && next.is_none_or(|next| by < next)
}

/// How many todo lines that a step left have each text.
struct Twins<'a> {
    lines: &'a [Arc<[u8]>],
    each: Map<&'a [u8], u32>,
}

impl<'a> Twins<'a> {
    fn of(rec: &'a UndoRecord) -> Self {
        let lines = wrote_todo(rec).map_or(&[][..], FileRecord::post);
        Self {
            lines,
            each: count(lines),
        }
    }

    /// Whether each line, with every twin right above it, is by the `landing`
    /// still right below the line it was below.
    fn near(&self, landing: Option<&Landing>) -> Vec<bool> {
        let to = |at| landing?.line(Source::Todo, at);
        let mut near = Vec::with_capacity(self.lines.len());
        let mut above = Some((None, true));
        for at in 0..self.lines.len() {
            let now = to(at);
            let below = above.is_some_and(|(up, held)| {
                held && now == up.map_or(Some(0), |up: usize| Some(up + 1))
            });
            near.push(below);
            above = now.map(|now| (Some(now), below || !self.has(at)));
        }
        near
    }

    /// Whether another line reads as the one at `at`.
    fn has(&self, at: usize) -> bool {
        let raw = self.lines.get(at);
        raw.and_then(|raw| self.each.get(&raw[..]))
            .is_some_and(|n| *n > 1)
    }
}

/// The words of the line `raw` but for its links.
fn words(raw: &[u8]) -> impl Iterator<Item = &[u8]> {
    let words = raw.split(|b| *b == b' ');
    words.filter(|w| !w.starts_with(b"dep:"))
}

/// Whether the line `raw` may be one that some steps wrote, `wrote`, and no
/// other that reads so.
fn may_be(raw: &[u8], wrote: &Wrote<'_>) -> bool {
    wrote.as_ref().is_none_or(|wrote| wrote.contains(raw))
}

impl Yank {
    /// The dependents the dropped step `whole` cut, as they stand in the list
    /// of `later`, the steps written after it: where those left the line of
    /// one, whatever it reads. Else it stands where the list has the line the
    /// step left, unless they left another there.
    pub(super) fn links_owed(whole: &Whole, later: &mut Later<'_>) -> Cut {
        let Whole {
            step, rec, stamp, ..
        } = whole;
        let Some(file) = wrote_todo(rec) else {
            return Cut::default();
        };
        let off = unlinked_by_id(file, |_| true);
        // as a yank of the lines it took out has them
        let mut cut = Self::default();
        cut.cut_from(&file.changes, Cutting::new(*step, &off, later.past));
        if cut.links.is_empty() {
            return cut.links;
        }
        let since = Landing::since(rec, later.list);
        later.follow();
        if later.first.is_none() && since.is_same() {
            return cut.links;
        }
        let next = later.first.is_some().then(|| later.landing(*stamp, rec));
        let landing = next.as_ref().map_or(Some(&since), Option::as_ref);
        let hop = later.hop(*stamp, rec, landing);
        let stand = later.lies(*stamp, rec, &since);
        // a line that reads as the step left it stands where the list alone
        // has it: what followed it there may be another
        let lines = &later.list.todo().lines;
        let sure = |at: Option<usize>, to: usize| {
            let left = at.and_then(|at| file.post().get(at));
            let same = left
                .zip(lines.get(to))
                .is_some_and(|(l, now)| **l == *now.raw());
            !same || since.stand(at) == Stand::At(to)
        };
        let kept = cut.links.values_mut().flat_map(|links| &mut links.kept);
        for kept in kept {
            kept.read(|at| {
                let to = at.and_then(&hop).filter(|to| sure(at, *to));
                to.map_or_else(|| stand(at), Stand::At)
            });
        }
        cut.links
    }
}

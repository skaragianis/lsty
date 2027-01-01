//! The tasks that waited for one id of a yank, each once however often it was
//! cut, and how a new cut finds them again.

use std::{
    cell::{Cell, LazyCell},
    cmp::Reverse,
    collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
    hash::{BuildHasherDefault, DefaultHasher, Hasher},
    iter,
    sync::Arc,
};

use lsty_core::{
    errs::Nr,
    ops::{FileRecord, OldCut, Relink},
    todotxt::wanted_id,
};

use super::{
    Given, Past, Unlinked, Yank,
    kept::{Apart, Found, Kept, Mark, Older, Turns, cuts},
    owed::{Cut, own_words},
    texts::FEW,
    waits_for,
};
use crate::{history::StepId, retell::Quick};

/// Where each task kept is, by its line or its names, which are numbers.
type Places<K> = HashMap<K, usize, BuildHasherDefault<Quick>>;

/// The dependents that deletes of lines of the yank with one id unlinked,
/// each once, followed through later writes. They go in with the line
/// `line`, the first of the id a delete took out, so that twins of it hold
/// them once.
#[derive(Clone, Debug, Default)]
pub(super) struct Links {
    /// The place of that line in the yank. A yank with no lines numbers its
    /// ids here instead, each in the order it came.
    pub(super) line: usize,
    /// The other ids the links have named: those before a paste put the
    /// line in as a copy, and those of its copies.
    pub(super) names: Vec<Arc<[u8]>>,
    pub(super) kept: Vec<Kept>,
    /// The cuts before the last of each dependent. Each cut tells the place
    /// here of the one before it ([`OldCut::older`]).
    pub(super) older: Vec<Older>,
}

impl Links {
    /// What became of each link, cut by cut.
    pub(super) fn turns(&self) -> impl Iterator<Item = &Turns> {
        let all = self.kept.iter();
        all.flat_map(|kept| kept.all_turns(&self.older))
    }

    /// Whether the step `step` cut or took some, or gave a link back.
    pub(super) fn by(&self, step: StepId) -> bool {
        self.turns().any(|turns| turns.by(step))
    }

    /// Turns what the step `step` did, at an undo or a redo of it.
    pub(super) fn rewound(&mut self, step: StepId) {
        self.kept.iter_mut().for_each(|k| k.turns.rewound(step));
        self.older.iter_mut().for_each(|o| o.turns.rewound(step));
    }

    /// Notes that the undo or redo of `step` was refused for a loop.
    pub(super) fn loosen(&mut self, step: StepId) {
        let loosen = |turns: &mut Turns| turns.loosen(&[step]);
        self.kept.iter_mut().for_each(|k| loosen(&mut k.turns));
        self.older.iter_mut().for_each(|o| loosen(&mut o.turns));
    }

    /// The paste `paste` takes those it was given. Puts the mark each had in
    /// `marks`, one buffer for every line of a paste, and gives the last cut.
    pub(super) fn took(
        &mut self,
        paste: StepId,
        marks: &mut Vec<Option<Mark>>,
    ) -> Option<StepId> {
        let older = &mut self.older;
        let mut last = None;
        marks.clear();
        marks.extend(self.kept.iter_mut().map(|kept| {
            let (cut, mark) = kept.took(older, paste)?;
            last = last.max(Some(cut));
            Some(mark)
        }));
        last
    }

    /// The mark of most of `marks`, which [`Self::took`] gave, and those that
    /// differ from it of the links to `id` that the paste wrote in `file`.
    pub(super) fn marked(
        &self,
        id: &[u8],
        file: Option<&FileRecord>,
        marks: &[Option<Mark>],
    ) -> Option<(Mark, Apart)> {
        let most = most(marks.iter().flatten().copied())?;
        let apart = self.kept.iter().zip(marks).filter_map(|(kept, mark)| {
            let mark = mark.filter(|mark| *mark != most)?;
            Some((kept.nr()?, &kept.link.before, mark))
        });
        let mut apart: Vec<_> = apart.collect();
        apart.sort_unstable_by_key(|(nr, ..)| *nr);
        // A record lists the lines read in order, and those put in last.
        let mut changes = file.map_or(&[][..], |f| &f.changes);
        let pre = file.map_or(&[][..], FileRecord::pre);
        let apart = apart.into_iter().filter_map(|(nr, before, mark)| {
            let above = changes.iter().take_while(|c| c.nr_after < Some(nr));
            changes = changes.get(above.count()..)?;
            let change = changes.first().filter(|c| c.nr_after == Some(nr))?;
            // most often it has its old text again, which needs no reading
            let gave = **before == change.after[..]
                || waits_for(&change.after, |dep| dep == id);
            let nr = change.nr_before.filter(|_| gave)?;
            Some((nr, Arc::clone(pre.get(nr.index())?), mark))
        });
        Some((most, apart.collect()))
    }

    /// Keeps `new`, the dependents the cut or undone paste `step` unlinked,
    /// which none of these is, each with what became of it, `turns`.
    fn put<'a>(
        &mut self,
        new: impl Iterator<Item = &'a Relink>,
        step: StepId,
        turns: impl Fn(&Relink) -> Turns,
    ) {
        self.kept.extend(new.map(|link| Kept {
            task: Found::by(step, link),
            link: link.clone(),
            turns: turns(link),
            out: None,
            was: None,
        }));
    }

    /// Keeps that those of `new` which are on the line of one of these were
    /// unlinked again, as an undone paste does. Gives the others.
    fn take_off<'a>(
        &mut self,
        new: impl Iterator<Item = &'a Relink>,
        turns: impl Fn(&Relink) -> Turns,
    ) -> Vec<&'a Relink> {
        let here = self.kept.iter().zip(0_usize..);
        let here = here.map(|(k, at)| (k.link.nr, k.link.lost, at));
        let mut here: Vec<_> = here.collect();
        here.sort_unstable();
        let mut free = Vec::new();
        for link in new {
            let from = here.partition_point(|(nr, ..)| *nr < link.nr);
            let on = here.iter().skip(from);
            let mut on = on.take_while(|(nr, ..)| *nr == link.nr);
            let at = on.find_map(|&(.., at)| {
                let is = self.kept.get(at)?.is_on(link);
                is.then_some(at)
            });
            match at.and_then(|at| self.kept.get_mut(at)) {
                Some(kept) => {
                    kept.link.lost = false;
                    let new = Older::new(link, turns(link));
                    kept.put_in(new, &mut self.older);
                }
                None => free.push(link),
            }
        }
        free
    }

    /// Adds the dependents `new` of other cuts, of which only those `of` tells
    /// count. One that is here already gets the cuts it lacks.
    pub(super) fn join(&mut self, new: Self, of: impl Fn(StepId) -> bool) {
        let same = self.same(&new);
        let more = same.iter().filter(|at| at.is_none()).count();
        // Most often all are here, and who took them is not asked.
        let has = (more > 0).then(|| self.turns().map(Turns::owner));
        let has: HashSet<_> = has.into_iter().flatten().collect();
        self.names.extend(new.names);
        let base = u32::try_from(self.older.len()).ok();
        let moved = |at: Option<u32>| at?.checked_add(base?);
        let all = new.older.into_iter().map(|mut old| {
            old.link.older = moved(old.link.older);
            old
        });
        if self.older.is_empty() {
            self.older = all.collect();
        } else {
            self.older.extend(all);
        }
        self.kept.reserve(more);
        for (mut kept, at) in new.kept.into_iter().zip(same) {
            kept.link.older = moved(kept.link.older);
            let older = &mut self.older;
            let to = at.and_then(|at| self.kept.get_mut(at));
            if let Some(to) = to.filter(|to| !to.is_apart(&kept)) {
                to.add(&kept, older, |t| of(t.owner()));
            } else if kept
                .only(older, |t| of(t.owner()) && !has.contains(&t.owner()))
            {
                self.kept.push(kept);
            }
        }
    }

    /// Where the task of each of `new` is among these, if it is. Two on one
    /// line are one task, by whatever names; two on two lines are two. Where
    /// the line of one is not known, they are one by a name of both, or else
    /// as [`Self::same_cut`] tells.
    fn same(&self, new: &Self) -> Vec<Option<usize>> {
        let by_line = LazyCell::new(|| {
            let all = self.kept.iter().zip(0..);
            let all = all.filter_map(|(kept, at)| Some((kept.nr()?, at)));
            all.collect::<Places<_>>()
        });
        let by_name = LazyCell::new(|| {
            let all = self.kept.iter().zip(0..).flat_map(|(kept, at)| {
                kept.names(&self.older).map(move |name| (name, at))
            });
            all.collect::<Places<_>>()
        });
        // both are nearly always in one order
        let mut next = 0;
        let place = |kept: &Kept| {
            let here = self.kept.get(next).filter(|k| k.task == kept.task);
            let sure = |k: &Kept| kept.link.lost || k.nr() == kept.nr();
            let fits = |at: &usize| {
                self.kept.get(*at).is_some_and(|k| !k.is_apart(kept))
            };
            let named = || {
                let all = kept.names(&new.older);
                let mut all = all.filter_map(|name| by_name.get(&name));
                all.find(|at| fits(at)).copied()
            };
            let at = if here.is_some_and(sure) {
                Some(next)
            } else {
                let on = kept.nr().and_then(|nr| by_line.get(&nr)).copied();
                on.or_else(named)
            };
            next = at.map_or(next, |at| at + 1);
            at
        };
        let mut same: Vec<_> = new.kept.iter().map(place).collect();
        if !self.kept.is_empty() && same.contains(&None) {
            self.same_cut(new, &mut same);
        }
        same
    }

    /// Finds in `same` those of `new` that have no name here: the undo of a
    /// paste does not tell the line of the cut it hangs back. One here is the
    /// same task if one cut left both with one text, unless they are known to
    /// be on two lines. Each is the task of one of `new` at most.
    fn same_cut(&self, new: &Self, same: &mut [Option<usize>]) {
        let mut taken: HashSet<_> = same.iter().flatten().copied().collect();
        let mut left: HashMap<_, VecDeque<_>> = HashMap::new();
        let free = self.kept.iter().enumerate();
        for (at, kept) in free.filter(|(at, _)| !taken.contains(at)) {
            for cut in kept.left(&self.older) {
                left.entry(cut).or_default().push_back((at, kept));
            }
        }
        let rest = new.kept.iter().zip(same).filter(|(_, at)| at.is_none());
        let mut rest: Vec<_> = rest.collect();
        // A lost one fits any, so it comes last.
        rest.sort_by_key(|(kept, _)| kept.link.lost);
        for (kept, same) in rest {
            let fits = |(at, had): &(usize, &Kept)| {
                !taken.contains(at) && !had.is_apart(kept)
            };
            let by_cut = |cut| {
                let all = left.get_mut(&cut)?;
                let (at, _) = all.remove(all.iter().position(fits)?)?;
                Some(at)
            };
            *same = kept.left(&new.older).find_map(by_cut);
            taken.extend(*same);
        }
    }

    /// Finds the dependents that the undo or redo `step` took the link `off`
    /// again, where an outside edit had lost them: the write names their
    /// lines anew. One surely gone comes last, on a line no other has.
    pub(super) fn found_again<'a>(
        &mut self,
        id: &[u8],
        off: impl Fn() -> &'a Unlinked<'a>,
        step: StepId,
    ) {
        // Most writes lose none.
        if self.kept.iter().all(|k| k.nr().is_some()) {
            return;
        }
        let older = &self.older;
        let mut held: HashSet<_> =
            self.kept.iter().filter_map(Kept::nr).collect();
        let lost = self.kept.iter_mut().filter(|k| k.nr().is_none());
        let lost = lost.filter_map(|kept| {
            let ours = |t: &Turns| t.usable() && t.by(step);
            let after = if ours(&kept.turns) {
                Arc::clone(&kept.link.after)
            } else {
                let mut old = cuts(older, kept.link.older);
                Arc::clone(&old.find(|o| ours(&o.turns))?.link.after)
            };
            Some((kept, after))
        });
        let mut lost: Vec<_> = lost.collect();
        if lost.is_empty() {
            return;
        }
        let mut free: HashMap<_, VecDeque<_>> = HashMap::new();
        let off = off();
        let names = self.names.iter().map(|id| &**id);
        let took = iter::once(id).chain(names).filter_map(|id| off.get(id));
        let took = took.flat_map(|off| off.iter());
        for link in took.filter(|l| l.nr.is_some_and(|nr| held.insert(nr))) {
            free.entry(&link.after).or_default().push_back(link.nr);
        }
        lost.sort_by_key(|(k, _)| (!k.link.lost, k.task));
        for (kept, after) in lost {
            let on = free.get_mut(&after);
            if let Some(nr) = on.and_then(VecDeque::pop_front) {
                (kept.link.nr, kept.link.lost) = (nr, false);
                kept.out = None;
            }
        }
    }

    /// Whether no two of these are on one line.
    fn each_once(&self) -> bool {
        let mut on = HashSet::new();
        let mut known = self.kept.iter().filter_map(Kept::nr);
        known.all(|nr| on.insert(nr))
    }

    /// The links a paste is given: one for each task, in the order of the
    /// last cuts, and the older cuts of these.
    pub(super) fn to_paste(&self) -> (Vec<Relink>, Vec<OldCut>) {
        debug_assert!(self.each_once(), "one entry for each task");
        let mut older = Vec::new();
        let mut links = Vec::with_capacity(self.kept.len());
        let mut give = |k: &Kept| {
            links.extend(k.to_paste(&self.older, &mut older));
        };
        // Most often they are in that order.
        if self.kept.is_sorted_by_key(|k| k.task) {
            self.kept.iter().for_each(give);
        } else {
            let mut all: Vec<_> = self.kept.iter().collect();
            all.sort_by_key(|k| k.task);
            all.into_iter().for_each(&mut give);
        }
        (links, older)
    }
}

/// Gives the dependents of `yanks` that the step of `cutting` took the link
/// off again their new name, and keeps that cut with them. Each is found by
/// its line; one that an outside edit lost, by its words, or else by its
/// place. `read` is what the last cut before it read, for [`by_words`].
pub(super) fn find_again(
    yanks: &mut [&mut Yank],
    cutting: &Cutting<'_>,
    read: &mut Vec<Hashed>,
) {
    for (id, new) in cutting.off {
        let mut all = yanks.iter_mut().filter_map(|yank| {
            let followed = yank.followed();
            let again = followed.then_some(&mut yank.again);
            Some((yank.links.get_mut(*id)?, again))
        });
        let Some(mut first) = all.next() else {
            continue;
        };
        let (step, turns) = (cutting.step, cutting.turns(id));
        match (all.next(), &mut first.0.kept[..], &new[..]) {
            // Most ids have one of each, with nothing to choose between.
            (None, [one], [link]) => {
                if one.is_of(link) {
                    let turns = turns(link);
                    let older = &mut first.0.older;
                    let had = one.again(link, (step, turns), older);
                    let (of, by) = (first.0.line, turns.owner());
                    note(first.1.as_deref_mut(), Retaken { of, had, by });
                }
            }
            (next, _, new) => {
                let all = iter::once(first).chain(next).chain(all);
                name_again(all, new, (step, turns), read);
            }
        }
    }
}

/// That the step `by` took the link of a task off again, which the step
/// `had` took off before.
#[derive(Clone, Copy, Debug)]
pub(super) struct Retaken {
    /// The id the task waited for ([`Links::line`]).
    pub(super) of: usize,
    pub(super) had: StepId,
    pub(super) by: StepId,
}

/// Notes `new` in `all`, which a followed yank has, unless it is there.
fn note(all: Option<&mut Vec<Retaken>>, new: Retaken) {
    let Some(all) = all else {
        return;
    };
    // those of one step and one id are noted one after another
    let all_of = |a: &&Retaken| (a.of, a.by) == (new.of, new.by);
    let mut last = all.iter().rev().take_while(all_of);
    if last.all(|a| a.had != new.had) {
        all.push(new);
    }
}

/// The links of one id a yank keeps and, if it is a followed one, its
/// [`Yank::again`].
type Of<'k> = (&'k mut Links, Option<&'k mut Vec<Retaken>>);

/// A dependent, and which of the yanks keeps it.
type Held<'k> = (&'k mut Kept, usize);

/// Does what [`find_again`] says for the dependents of one id that `all`
/// keep, where the cut `step` took the links `new`, each with what became of
/// it, `turns`.
fn name_again<'k>(
    all: impl Iterator<Item = Of<'k>>,
    new: &[Relink],
    (step, turns): (StepId, impl Fn(&Relink) -> Turns),
    read: &mut Vec<Hashed>,
) {
    debug_assert!(new.is_sorted_by_key(|l| l.nr), "in the order of the list");
    let (mut kept, mut older): (Vec<Held<'k>>, Vec<_>) = Default::default();
    for (at, (links, again)) in all.enumerate() {
        if new.len() > FEW {
            // many keep one more cut each: twice the room would be too much
            links.older.reserve_exact(new.len());
        }
        kept.extend(links.kept.iter_mut().map(|k| (k, at)));
        older.push((&mut links.older, links.line, again));
    }
    // Of two tasks that fit one line, the one cut last gets it.
    kept.sort_by_key(|(k, _)| (Reverse(k.task.cut), k.task.nr));
    let found = find_tasks(&mut kept, new, read);
    let tasks = kept.chunk_by_mut(one_task).zip(found);
    let tasks = tasks.filter_map(|(cuts, link)| Some((cuts, link?)));
    for (kept, at, link) in tasks.flat_map(|(cuts, link)| {
        cuts.iter_mut().map(move |(kept, at)| (kept, *at, link))
    }) {
        let Some((older, of, again)) = older.get_mut(at) else {
            continue;
        };
        let turns = turns(link);
        let had = kept.again(link, (step, turns), older);
        let (of, by) = (*of, turns.owner());
        note(again.as_deref_mut(), Retaken { of, had, by });
    }
}

/// Whether two yanks keep one task.
fn one_task(a: &Held<'_>, b: &Held<'_>) -> bool {
    a.0.task == b.0.task
}

/// The link of `new` that is of each task of `kept`, in which those of one
/// task stand together: by its line where that is known.
fn find_tasks<'a>(
    kept: &mut [Held<'_>],
    new: &'a [Relink],
    read: &mut Vec<Hashed>,
) -> Vec<Option<&'a Relink>> {
    // Nearly always they are asked for in order.
    let next = Cell::new(0);
    let on = |nr| {
        let here = next.get();
        let at = if new.get(here).is_some_and(|l| l.nr == nr) {
            here
        } else {
            new.binary_search_by_key(&nr, |l| l.nr).ok()?
        };
        next.set(at + 1);
        Some(at)
    };
    let known = kept.chunk_by(one_task).map(|cuts| {
        let (kept, _) = cuts.iter().find(|(k, _)| !k.link.lost)?;
        new.get(on(kept.link.nr)?)
    });
    let mut found = Vec::with_capacity(kept.len());
    found.extend(known);
    if !found.iter().flatten().is_sorted_by(|a, b| a.nr < b.nr) {
        one_each(kept, &mut found);
    }
    // Most cuts come after no outside edit that lost one.
    if found.iter().any(Option::is_none) {
        let mut free: Vec<_> = new.iter().map(Some).collect();
        for link in found.iter().flatten() {
            on(link.nr).and_then(|at| free.get_mut(at)?.take());
        }
        // the yank of a trail is followed alone
        let many = kept.iter().any(|(_, yank)| *yank > 0);
        let twins = if many { twins(kept) } else { Vec::new() };
        let mut later = twins.iter().map(|(at, _)| *at).peekable();
        let lost = found.iter_mut().zip(kept.chunk_by(one_task)).enumerate();
        let lost = lost.filter(|(at, _)| later.next_if_eq(at).is_none());
        let lost =
            lost.filter_map(|(_, (of, cuts))| Some((of, lost_of(cuts)?, 0)));
        let mut all = Vec::with_capacity(kept.len());
        all.extend(lost);
        find_lost(all, &mut free, on, read);
        for &(at, first) in &twins {
            let link = found.get(first).copied().flatten();
            found.get_mut(at).into_iter().for_each(|of| *of = link);
        }
        if !twins.is_empty() {
            one_each(kept, &mut found);
        }
    }
    found
}

/// What the `cuts` of one task keep of it, when it is lost.
fn lost_of<'k>(cuts: &'k [Held<'_>]) -> Option<&'k Kept> {
    let lost = cuts.iter().all(|(kept, _)| kept.link.lost);
    cuts.first().filter(|_| lost).map(|(kept, _)| &**kept)
}

/// The places, among the tasks of `kept`, of each lost one that is one with
/// another before it, and of that one: two yanks may have other names for one
/// task, which they then lost in the same place with the same text.
fn twins(kept: &[Held<'_>]) -> Vec<(usize, usize)> {
    let mut first = HashMap::new();
    let tasks = kept.chunk_by(one_task).enumerate();
    let twins = tasks.filter_map(|(at, cuts)| {
        let lost = lost_of(cuts)?;
        let yank = cuts.first()?.1;
        let had = first.entry(lost.link.nr?);
        let (of, text, had) = *had.or_insert((at, &lost.link.after, yank));
        let same = had != yank && *text == lost.link.after;
        same.then_some((at, of))
    });
    twins.collect()
}

/// Leaves each line in `found` to the first task of `kept` that is on it.
/// Another on it is the same task by the name that other yanks have for it;
/// but where one yank has both they are two, and that one is lost: of lines
/// with one text, two yanks may have taken different ones for it.
fn one_each(kept: &mut [Held<'_>], found: &mut [Option<&Relink>]) {
    let mut taken = HashSet::new();
    for (cuts, link) in kept.chunk_by_mut(one_task).zip(found) {
        let Some(nr) = link.map(|l| l.nr) else {
            continue;
        };
        if cuts.iter().all(|(_, yank)| !taken.contains(&(nr, *yank))) {
            taken.extend(cuts.iter().map(|(_, yank)| (nr, *yank)));
            continue;
        }
        *link = None;
        for (kept, _) in cuts {
            kept.link.lost |= kept.link.nr == nr;
        }
    }
}

/// Where to put the link that a lost task is found by, that task, and the hash
/// of its words, which [`by_words`] reads.
type Lost<'k, 'a> = (&'k mut Option<&'a Relink>, &'k Kept, u64);

/// Finds a link among the `free` ones for each of `lost`: the one in its
/// place with its text, else one with its words, else the one in its place.
/// `on` tells where in `free` the link of a line is.
fn find_lost<'a>(
    mut lost: Vec<Lost<'_, 'a>>,
    free: &mut [Option<&'a Relink>],
    on: impl Fn(Option<Nr>) -> Option<usize>,
    read: &mut Vec<Hashed>,
) {
    for any in [false, true] {
        lost.retain_mut(|(of, kept, _)| {
            let slot = on(kept.link.nr).and_then(|at| free.get_mut(at));
            let fits = |l: &mut &Relink| any || l.after == kept.link.after;
            **of = slot.and_then(|slot| slot.take_if(fits));
            of.is_none()
        });
        if !any && !lost.is_empty() {
            by_words(&mut lost, free, read);
        }
    }
}

/// The text a cut left on a line, and the hash of its words.
pub(super) struct Hashed {
    nr: Option<Nr>,
    text: Arc<[u8]>,
    words: u64,
}

/// A hash of the words of the line `raw`.
fn words_hash(raw: &[u8]) -> u64 {
    let mut hash = DefaultHasher::new();
    for word in own_words(raw) {
        hash.write(word);
        hash.write_u8(b' ');
    }
    hash.finish()
}

/// Finds a link with the same words among the `free` ones for each of `lost`.
/// Those with the same words are matched in the order they stand in. `read` is
/// what the last cut before had free, in the order of the lines: most of those
/// lost are there, and their words are not read again. Then it is what this
/// one has.
fn by_words<'a>(
    lost: &mut Vec<Lost<'_, 'a>>,
    free: &mut [Option<&'a Relink>],
    read: &mut Vec<Hashed>,
) {
    // There may be many links to sort, so each is sorted by a hash. Many lost
    // at once are often one text.
    let (mut before, mut hashed) = (None::<Arc<[u8]>>, 0);
    let mut key = |link: &Relink| {
        if before.as_ref() != Some(&link.after) {
            hashed = words_hash(&link.after);
            before = Some(Arc::clone(&link.after));
        }
        hashed
    };
    for (_, kept, words) in lost.iter_mut() {
        let at = read.binary_search_by_key(&kept.task.nr, |r| r.nr);
        let was = at.ok().and_then(|at| read.get(at));
        let was = was.filter(|r| Arc::ptr_eq(&r.text, &kept.link.after));
        *words = was.map_or_else(|| key(&kept.link), |r| r.words);
    }
    read.clear();
    read.reserve_exact(free.len());
    let mut left = Vec::with_capacity(free.len());
    let all = free.iter_mut().enumerate();
    left.extend(all.filter_map(|(n, slot)| {
        let link = (*slot)?;
        let words = key(link);
        read.push(Hashed {
            nr: link.nr,
            text: Arc::clone(&link.after),
            words,
        });
        Some((words, n, slot))
    }));
    left.sort_unstable_by_key(|(words, n, _)| (*words, *n));
    // as they came: in the order of `find_tasks`
    let order = |kept: &Kept| (Reverse(kept.task.cut), kept.task.nr);
    lost.sort_unstable_by_key(|(_, kept, words)| (*words, order(kept)));
    let mut left = left.into_iter().peekable();
    for (of, _, words) in lost.iter_mut() {
        while left.next_if(|l| l.0 < *words).is_some() {}
        if let Some((.., slot)) = left.next_if(|l| l.0 == *words) {
            **of = slot.take();
        }
    }
    lost.retain(|(of, ..)| of.is_none());
    lost.sort_unstable_by_key(|(_, kept, _)| order(kept));
}

/// What one step cut, as the lines of a yank take it.
pub(super) struct Cutting<'a> {
    step: StepId,
    /// The dependents of each id it took out.
    off: &'a Unlinked<'a>,
    /// What the pastes gave, when the step is the undo of one, by the id.
    given: HashMap<&'a [u8], &'a Given>,
    looped: &'a [StepId],
    /// How many of the ids no line has yet.
    pub(super) left: usize,
}

impl<'a> Cutting<'a> {
    pub(super) fn new(
        step: StepId,
        off: &'a Unlinked<'a>,
        past: &'a Past,
    ) -> Self {
        let ours = past.given.iter().filter(|g| g.paste == step);
        Self {
            step,
            off,
            given: ours.map(|g| (&g.id[..], g)).collect(),
            looped: &past.looped,
            left: off.len(),
        }
    }

    /// What became of each link to `id` that the step took off.
    fn turns(&self, id: &[u8]) -> impl Fn(&Relink) -> Turns + use<'a> {
        let (from, looped) = (self.given.get(id).copied(), self.looped);
        let new = Turns::cut(self.step);
        let new = from.map_or(new, Turns::unpasted);
        let apart = from.map_or(&[][..], |from| &from.marks.apart);
        let marked = move |mark| {
            let mut turns = Turns { mark, ..new };
            turns.loosen(looped);
            turns
        };
        let most = marked(new.mark);
        let off = self.off.get(id).map_or(&[][..], |off| off);
        let mut here = off.iter();
        let as_read = apart.iter().all(|(nr, text, _)| {
            here.any(|link| link.nr == Some(*nr) && link.after == *text)
        });
        // If not, an outside edit came between, and nothing tells lines with
        // one text apart: each is loose only if all of them are.
        let mut by_text =
            HashMap::<_, _, BuildHasherDefault<Quick>>::default();
        for (_, text, mark) in apart.iter().filter(|_| !as_read) {
            let all = by_text.entry(&**text).or_insert((0_usize, Mark::Loose));
            *all = (all.0 + 1, all.1.min(marked(*mark).mark));
        }
        for link in off.iter().filter(|_| !as_read) {
            let Some((left, all)) = by_text.get_mut(&*link.after) else {
                continue;
            };
            match left.checked_sub(1) {
                Some(less) => *left = less,
                None => *all = most.mark.min(*all),
            }
        }
        move |link| {
            let own = if as_read {
                let at = apart.binary_search_by_key(&link.nr, |a| Some(a.0));
                at.ok().and_then(|at| apart.get(at)).map(|(.., own)| own)
            } else {
                by_text.get(&*link.after).map(|(_, all)| all)
            };
            own.map_or(most, |own| marked(*own)).of(link)
        }
    }

    /// Keeps with `links`, those of a yank, the dependents cut from the ids
    /// that have some there: their lines need no reading. In a `followed` yank
    /// only where the step took one of them again: else the line it took out
    /// may be another task with the id.
    pub(super) fn again(&mut self, links: &mut Cut, followed: bool) {
        if links.is_empty() {
            return;
        }
        for (id, new) in self.off {
            let Some(links) = links.get_mut(*id) else {
                continue;
            };
            if followed && !links.by(self.step) {
                continue;
            }
            self.left -= 1;
            self.keep(links, id, new);
        }
    }

    /// Keeps with `links`, those of a yank, the dependents cut from the id of
    /// its line `raw`, the one at `line`, unless it has some there.
    pub(super) fn line(&mut self, links: &mut Cut, line: usize, raw: &[u8]) {
        let found = Cell::new(None);
        let id = wanted_id(raw, |id| {
            found.set(self.off.get_key_value(id));
            found.get().is_some()
        });
        // its own id is nearly always the one just found
        let found = found.get().filter(|(cut, _)| Some(**cut) == id);
        let cut = found.or_else(|| self.off.get_key_value(id?));
        let Some((&id, new)) = cut else {
            return;
        };
        if links.is_empty() {
            links.reserve(self.left);
        }
        let Entry::Vacant(links) = links.entry(id.into()) else {
            return;
        };
        self.left -= 1;
        let links = links.insert(Links {
            line,
            ..Links::default()
        });
        self.keep(links, id, new);
    }

    /// Keeps `new`, the dependents cut from `id`, with `links`, its own, but
    /// for those the step has on their lines there already.
    fn keep(&self, links: &mut Links, id: &[u8], new: &[Relink]) {
        // the usual: each was here, and is named by the step now
        let named = links.kept.iter().filter(|k| k.task.cut == self.step);
        if named.count() == new.len() {
            return;
        }
        let by = |k: &&Kept| {
            k.all_turns(&links.older).any(|turns| turns.by(self.step))
        };
        let all = new.len();
        let mut has = Vec::new();
        if all > 1 {
            has.reserve_exact(links.kept.len());
        }
        has.extend(links.kept.iter().filter(by).map(Kept::nr));
        has.sort_unstable();
        let new = new
            .iter()
            .filter(|link| has.binary_search(&link.nr).is_err());
        let mut new = new.peekable();
        if new.peek().is_none() {
            return;
        }
        if let Some(from) = self.given.get(id) {
            links.names.extend_from_slice(&from.was);
        }
        let (step, turns) = (self.step, self.turns(id));
        if links.kept.is_empty() {
            links.kept.reserve_exact(all);
            links.put(new, step, turns);
        } else {
            let new = links.take_off(new, &turns);
            links.put(new.into_iter(), step, turns);
        }
    }
}

/// The mark of more than half of `marks`, if one is, else any of them.
fn most(marks: impl Iterator<Item = Mark>) -> Option<Mark> {
    let (mut most, mut more) = (None, 0_usize);
    for mark in marks {
        if more == 0 {
            most = Some(mark);
        }
        // each other one takes one of them away
        more = if most == Some(mark) {
            more + 1
        } else {
            more - 1
        };
    }
    most
}

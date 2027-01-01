//! Following lines from one reading of the files to the next.

use std::{
    cell::{Cell, OnceCell},
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

pub(crate) use lsty_core::errs::At as Place;
use lsty_core::{
    errs::{Nr, Source},
    lineid,
    list::{Snapshot, Task, finds_among},
    ops::{ChangeKind, Compared, FileRecord, Landing, UndoRecord},
    todotxt::{File, Line},
};

use crate::{
    actions::Stands,
    history::{StepId, Way},
};

#[cfg(test)]
thread_local! {
    /// How many lines were walked to follow lines from one reading to the
    /// next, so that a test can hold an undo or a redo to one walk of the
    /// files however much its step says.
    pub(crate) static WALKED: Cell<usize> = const { Cell::new(0) };
}

/// Counts `lines` walked to follow lines (`WALKED`).
pub(crate) fn walked(
    #[cfg_attr(
        not(test),
        expect(unused_variables, reason = "counted in tests")
    )]
    lines: usize,
) {
    #[cfg(test)]
    WALKED.with(|n| n.set(n.get() + lines));
}

/// Where a task's line stands in its file.
pub(crate) fn place_of(task: &Task) -> Place {
    Place {
        source: task.source(),
        nr: task.nr(),
    }
}

/// Where the line at `at` stands in a later reading; `None` when an action
/// aimed at it writes nothing.
pub(crate) fn landed_at(landing: &Landing, at: Place) -> Option<Place> {
    let index = landing.line(at.source, at.nr.index())?;
    Some(Place {
        source: at.source,
        nr: Nr::from_index(index)?,
    })
}

/// Where the lines of the reading `old` went in the one after it, whoever
/// moved them: a write of this session, which the remap follows, or an
/// outside edit, which the landing compares.
pub(crate) struct Moves<'a> {
    pub(crate) remap: Remap,
    pub(crate) landing: Option<Landing>,
    /// After an outside edit, how each line went as [`pair`] finds the
    /// same task, file by file.
    paired: Option<[Vec<Went>; 2]>,
    pub(crate) old: &'a Snapshot,
    /// What the write of this session that made the new reading did, and
    /// which write that was.
    pub(crate) wrote: Option<(&'a UndoRecord, Stepped)>,
    /// The file it stopped before, when the new reading is what stands.
    pub(crate) stands: Option<&'a Stands<'a>>,
}

impl<'a> Moves<'a> {
    /// The moves from `old` to `new`, which the write `wrote` made, or an
    /// outside edit when there is none.
    pub(crate) fn new(
        old: &'a Snapshot,
        new: &Snapshot,
        wrote: Option<&'a Wrote<'a>>,
    ) -> Self {
        let record = wrote.map(|w| w.record);
        let stands = wrote.and_then(|w| w.stands.as_ref());
        let (landing, remap, paired) = match record {
            None => {
                let Compared {
                    landing,
                    plain,
                    changed,
                } = Landing::read(old, new);
                let readings = Readings {
                    landing: &landing,
                    old,
                    new,
                    changed: Cell::new(changed),
                    moved: OnceCell::new(),
                };
                let sources = [Source::Todo, Source::Done];
                let paired = sources.map(|source| pair(&readings, source));
                // The sets go before the maps are indexed.
                drop(readings);
                (
                    Some(landing),
                    Remap::outside((old, new), plain),
                    Some(paired),
                )
            }
            Some(_) => {
                (None, Remap::of_write((old, new), record, stands), None)
            }
        };
        Self {
            remap,
            landing,
            paired,
            old,
            wrote: wrote.map(|w| (w.record, w.step)),
            stands,
        }
    }

    /// Whether an outside edit made the new reading.
    pub(crate) const fn outside(&self) -> bool {
        self.landing.is_some()
    }

    /// Where the line at `at` is now when it is the very same line, which
    /// is what a write needs to be sure of: by the landing after an outside
    /// edit, else as the remap tracks it.
    pub(crate) fn kept(&self, at: Place) -> Option<Place> {
        match &self.landing {
            Some(landing) => landed_at(landing, at),
            None => self.remap.track(at),
        }
    }

    /// Where the task of the line at `at` is now: the line the same task
    /// went to after an outside edit (see [`pair`]), else as the remap
    /// tracks it. For places to be kept; no write goes by it.
    pub(crate) fn follow(&self, at: Place) -> Option<Place> {
        if self.paired.is_none() {
            return self.remap.track(at);
        }
        let Went::To(index) = self.went(at) else {
            return None;
        };
        Some(Place {
            source: at.source,
            nr: Nr::from_index(index)?,
        })
    }

    /// Where a place that stays as it was is now: only on a line that is
    /// its task, as `follow` has it, or, when the task is not told apart
    /// (a line moved with no `id:`, or any line after a write of this
    /// session), the line the write's record put it on or the diff matched
    /// byte for byte, so a reorder keeps what was held. A line that was
    /// replaced holds nothing.
    pub(crate) fn held(&self, at: Place) -> Option<Place> {
        match self.went(at) {
            Went::To(_) => self.follow(at),
            Went::Unknown => self.remap.exact(at),
            Went::Near(_) | Went::Gone => None,
        }
    }

    /// Whether what became of the tasks of the lines at `places` is known
    /// in the reading `new`: not so for one whose text the file holds
    /// still, but on another number of lines, as when a twin of it came in
    /// or went. A line the landing keeps stands on as many as before; for
    /// the rest, one pass over each file.
    pub(crate) fn all_told(
        &self,
        places: impl IntoIterator<Item = Place>,
        new: &Snapshot,
    ) -> bool {
        let landing = self.landing.as_ref();
        let kept = |at: Place| {
            landing.is_some_and(|l| l.line(at.source, at.nr.index()).is_some())
        };
        let mut counts: HashMap<_, [usize; 2]> = (places.into_iter())
            .filter(|&at| !kept(at))
            .filter_map(|at| Some(((at.source, text(self.old, at)?), [0; 2])))
            .collect();
        if counts.is_empty() {
            return true;
        }
        // Most lines are passed over by their length, far cheaper to
        // compare than to hash.
        let mut lens: Vec<usize> =
            counts.keys().map(|(_, t)| t.len()).collect();
        lens.sort_unstable();
        let old = lines_of(self.old).map(|line| (0, line));
        let lines = old.chain(lines_of(new).map(|line| (1, line)));
        let lines =
            lines.filter(|(_, (_, l))| lens.binary_search(&l.len()).is_ok());
        for (i, line) in lines {
            if let Some(n) = counts.get_mut(&line) {
                n[i] += 1;
            }
        }
        counts.values().all(|&[old, now]| now == 0 || now == old)
    }

    /// How the line at `at` went after an outside edit.
    pub(crate) fn went(&self, at: Place) -> Went {
        let paired = self.paired.as_ref();
        let lines = paired.map(|p| at.source.pick(&p[0], &p[1]));
        lines
            .and_then(|lines| lines.get(at.nr.index()))
            .map_or(Went::Unknown, |&went| went)
    }

    /// Whether an outside edit changed the line at `at`.
    pub(crate) fn changed_outside(&self, at: Place) -> bool {
        self.landing
            .as_ref()
            .is_some_and(|landing| landed_at(landing, at).is_none())
    }
}

/// Every line of `snap`, with its file.
fn lines_of(snap: &Snapshot) -> impl Iterator<Item = (Source, &[u8])> {
    let lines = move |source: Source| {
        snap.file(source)
            .lines
            .iter()
            .map(move |l| (source, l.raw()))
    };
    [Source::Todo, Source::Done].into_iter().flat_map(lines)
}

/// The text of the line at `at` in `snap`.
pub(crate) fn text(snap: &Snapshot, at: Place) -> Option<&[u8]> {
    let lines = &snap.file(at.source).lines;
    lines.get(at.nr.index()).map(Line::raw)
}

/// How a line went after an outside edit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Went {
    /// To this 0-based line: the same task.
    To(usize),
    /// Replaced in a run and paired with none: this 0-based line stands
    /// where it stood in its run. For aiming the cursor only.
    Near(usize),
    /// Nothing is left in its place.
    Gone,
    /// A line that moved without an id: nothing is known.
    Unknown,
}

/// How each line of the `source` file of `old` went in `new`, after an
/// outside edit; the other file does not come into it, so a task that went
/// to the done file is gone from this one. A line is the same task when it
/// is unchanged (as an action aimed at it sees it); has the same `id:`,
/// when each side has one line with it; or is replaced in place, by the
/// line at its own offset in a run between unchanged lines, when the run
/// stands in place (see [`Runs::in_place`]) and not both lines carry an id.
/// The other lines of a run stand where they stood in it, or are gone when
/// the run holds no task now.
fn pair(readings: &Readings<'_>, source: Source) -> Vec<Went> {
    let Readings {
        landing, old, new, ..
    } = *readings;
    let (before, after) = (&old.file(source).lines, &new.file(source).lines);
    let mut went: Vec<_> = (0..before.len())
        .map(|i| landing.line(source, i).map_or(Went::Unknown, Went::To))
        .collect();
    if went.iter().all(|w| matches!(w, Went::To(_))) {
        return went;
    }
    let unchanged: Vec<_> = (0..before.len())
        .filter_map(|i| Some((i, landing.line(source, i)?)))
        .collect();
    let mut taken = vec![false; after.len()];
    for &(_, j) in &unchanged {
        taken[j] = true;
    }
    for (i, j) in same_id(readings, source, &went, &taken) {
        (went[i], taken[j]) = (Went::To(j), true);
    }
    let runs = Runs {
        readings,
        source,
        reordered: unchanged.is_empty() && moved_lines(before, after),
    };
    let (mut i0, mut j0) = (0, 0);
    for (i1, j1) in unchanged.into_iter().chain([(before.len(), after.len())])
    {
        runs.settle(&mut went, &taken, (i0..i1, j0..j1));
        (i0, j0) = (i1 + 1, j1 + 1);
    }
    went
}

/// Whether a line that is not blank is in both files: with no line
/// unchanged, the lines were reordered.
fn moved_lines(before: &[Line], after: &[Line]) -> bool {
    let had: HashSet<_> = before.iter().map(Line::raw).collect();
    after
        .iter()
        .any(|l| had.contains(l.raw()) && !blank(l.raw()))
}

/// The two readings an outside edit lies between.
struct Readings<'a> {
    /// Where the lines the edit did not change went.
    landing: &'a Landing,
    old: &'a Snapshot,
    new: &'a Snapshot,
    /// What the diff of each changed file left unpaired, until a run
    /// first needs [`Self::moved`].
    changed: Cell<[Option<lineid::Changed<'a>>; 2]>,
    /// The texts the edit changed lines of on both sides, in either file
    /// ([`lineid::moved`]).
    moved: OnceCell<HashSet<&'a [u8]>>,
}

/// The two readings of a file, to settle the runs of lines between those
/// that did not change.
struct Runs<'r, 'a> {
    readings: &'r Readings<'a>,
    source: Source,
    /// Whether the lines were reordered, so no run says where a line went.
    reordered: bool,
}

impl Runs<'_, '_> {
    /// Says where the old lines of the run `(before, after)` that have no
    /// pair yet went: to the new line at its own offset when the run stands
    /// in place (see [`Self::in_place`]), else near the line of its rank
    /// among the leftovers.
    fn settle(
        &self,
        went: &mut [Went],
        taken: &[bool],
        (before, after): (Range<usize>, Range<usize>),
    ) {
        let olds: Vec<_> = before
            .clone()
            .filter(|&i| went[i] == Went::Unknown)
            .collect();
        if olds.is_empty() {
            return;
        }
        let news: Vec<_> = after.clone().filter(|&j| !taken[j]).collect();
        let lines = &self.readings.new.file(self.source).lines;
        let tasks = news.iter().any(|&j| !blank(lines[j].raw()));
        let in_place = tasks
            && !self.reordered
            && self.in_place(went, (before.clone(), after.clone()));
        for (p, &i) in olds.iter().enumerate() {
            let j = after.start + (i - before.start);
            went[i] = match (tasks, self.reordered) {
                (false, _) => Went::Gone,
                (_, true) => Went::Unknown,
                _ if in_place && self.replaces(i, j) => Went::To(j),
                _ => Went::Near(news[p.min(news.len() - 1)]),
            };
        }
    }

    /// Whether the run `(before, after)` stands in place: as many lines on
    /// each side, and at every offset an id pair with each other, or two
    /// lines with no pair that the other reading does not find.
    fn in_place(
        &self,
        went: &[Went],
        (before, after): (Range<usize>, Range<usize>),
    ) -> bool {
        before.len() == after.len()
            && before.zip(after).all(|(i, j)| match went[i] {
                Went::To(k) => k == j,
                Went::Near(_) | Went::Gone | Went::Unknown => {
                    !self.found(i, j)
                }
            })
    }

    /// Whether the other reading finds the old line `i` or the new line
    /// `j`: its id is in use there, or a line the edit changed there holds
    /// its very text. Both lines are changed, so a text is found when the
    /// edit changed lines of it on both sides.
    fn found(&self, i: usize, j: usize) -> bool {
        let (source, r) = (self.source, self.readings);
        let moved = || r.moved.get_or_init(|| lineid::moved(r.changed.take()));
        id_at(r.old, source, i).is_some_and(|x| r.new.id_in_use(x))
            || id_at(r.new, source, j).is_some_and(|y| r.old.id_in_use(y))
            || moved().contains(r.old.file(source).lines[i].raw())
            || moved().contains(r.new.file(source).lines[j].raw())
    }

    /// Whether the new line `j` stands for the old line `i`: neither is
    /// blank, and not both carry an id.
    fn replaces(&self, i: usize, j: usize) -> bool {
        let (source, r) = (self.source, self.readings);
        let (old, new) = (r.old.file(source), r.new.file(source));
        let blanks = blank(old.lines[i].raw()) || blank(new.lines[j].raw());
        let ids = id_at(r.old, source, i).is_some()
            && id_at(r.new, source, j).is_some();
        !blanks && !ids
    }
}

/// The old lines that have no pair yet, with the line of the same `id:`
/// among the lines the landing did not keep (see [`unkept_twin`]).
fn same_id(
    readings: &Readings<'_>,
    source: Source,
    went: &[Went],
    taken: &[bool],
) -> Vec<(usize, usize)> {
    (0..went.len())
        .filter(|&i| went[i] == Went::Unknown)
        .filter_map(|i| {
            let id = id_at(readings.old, source, i)?;
            Some((i, unkept_twin(readings, (source, i), id, taken)?))
        })
        .collect()
}

/// The new line of the `source` file that carries `id` like the old line
/// `i`, when each side has exactly one such line among those the landing
/// did not keep; a kept line is its own task. With one line with the id on
/// each side, that line.
fn unkept_twin(
    readings: &Readings<'_>,
    own: (Source, usize),
    id: &[u8],
    taken: &[bool],
) -> Option<usize> {
    let source = own.0;
    let (was, now) = (
        readings.old.tasks_with_id(id),
        readings.new.tasks_with_id(id),
    );
    if was.len() == 1 && now.len() == 1 {
        let task = now.clone().next()?;
        return (task.source() == source).then(|| task.nr().index());
    }
    let (mut kept, mut unkept) = (0, [0; 2]);
    for t in was.filter(|t| (t.source(), t.nr().index()) != own) {
        let (s, at) = (t.source(), t.nr().index());
        if readings.landing.line(s, at).is_none() {
            unkept[s.pick(0, 1)] += 1;
        } else if s == Source::Todo {
            kept += 1;
        }
        if !finds_among(source, unkept) {
            return None;
        }
    }
    // The new lines of the todo file are the kept ones, which are their own
    // task, and the line itself when it is there. Of the done file, only
    // the one line `new_lines` finds can be unkept.
    let (todo, to) = new_lines(now, source, taken)?;
    (todo == kept + usize::from(source == Source::Todo)).then_some(to)
}

/// How many of `now` stand in the todo file, and the one line of `source`
/// that is not `taken`; none when it is not one.
fn new_lines<'a>(
    now: impl Iterator<Item = &'a Task>,
    source: Source,
    taken: &[bool],
) -> Option<(usize, usize)> {
    let (mut todo, mut to) = (0, None);
    for t in now {
        let at = t.nr().index();
        todo += usize::from(t.source() == Source::Todo);
        if t.source() != source || taken[at] {
            continue;
        }
        if to.replace(at).is_some() {
            return None;
        }
    }
    Some((todo, to?))
}

pub(crate) fn blank(line: &[u8]) -> bool {
    line.trim_ascii().is_empty()
}

/// The `id:` of the line at 0-based `index` of the `source` file of `snap`.
fn id_at(snap: &Snapshot, source: Source, index: usize) -> Option<&[u8]> {
    snap.id_text(snap.at(source, Nr::from_index(index)?)?)
}

/// A line a write was about.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Touched {
    /// Where the line is after the write.
    pub(crate) now: Place,
    /// Where it stood when it was read, when that is known.
    pub(crate) was: Option<Place>,
}

/// What a write of this session did to the lines it was about.
pub(crate) struct Wrote<'a> {
    pub(crate) record: &'a UndoRecord,
    /// The lines the write was about.
    pub(crate) touched: &'a [Touched],
    /// Which write it is, and whether it is an undo or a redo.
    pub(crate) step: Stepped,
    /// Of an undo or a redo of a paste, the dropped step whose lines the
    /// paste put back ([`Past::put_back`]).
    ///
    /// [`Past::put_back`]: crate::yank::Past::put_back
    pub(crate) back: Option<u32>,
    /// The file it stopped before, when the list shown is what stands.
    pub(crate) stands: Option<Stands<'a>>,
}

impl Wrote<'_> {
    /// The lines the write was about whose place before it is known, each
    /// with where it is now, then where it was.
    pub(crate) fn moved(&self) -> impl Iterator<Item = (Place, Place)> {
        self.touched.iter().filter_map(|t| Some((t.now, t.was?)))
    }
}

/// A write of this session: a new step, or an undo or a redo of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stepped {
    New(StepId),
    Rewound(StepId, Way),
}

impl Stepped {
    /// The step it wrote.
    pub(crate) const fn id(self) -> StepId {
        match self {
            Self::New(id) | Self::Rewound(id, _) => id,
        }
    }

    /// Whether it is an undo or a redo.
    pub(crate) const fn rewound(self) -> bool {
        matches!(self, Self::Rewound(..))
    }
}

/// Where the lines of the old reading went in the new one.
pub(crate) struct Remap {
    files: [FileMap; 2],
}

/// Where the lines of one file went.
struct FileMap {
    /// Where each old line went, as a diff pairs them.
    plain: Vec<Option<usize>>,
    /// Which lines of the file an operation took out of the list.
    gone: Vec<bool>,
    /// Which new lines an old line went to.
    taken: Vec<bool>,
    /// For each old line, the new line that the nearest followed one up to
    /// it went to.
    nearest: Vec<Option<usize>>,
}

/// Where each line of a file that `file` wrote went: exactly, by its record
/// ([`FileMap::written`]). `None` for one it took out.
pub(crate) fn followed(file: &FileRecord) -> Vec<Option<usize>> {
    let mut plain = file.pre_to(|to| to.map(Nr::index));
    let kept = [ChangeKind::Moved, ChangeKind::Changed];
    let out = file.changes.iter().filter(|c| !kept.contains(&c.kind));
    for nr in out.filter_map(|c| c.nr_before) {
        if let Some(to) = plain.get_mut(nr.index()) {
            *to = None;
        }
    }
    plain
}

impl FileMap {
    /// The map `plain` to a file of `after` lines, with the lookups that
    /// `track` and `place` use.
    fn plain(plain: Vec<Option<usize>>, after: usize) -> Self {
        let mut taken = vec![false; after];
        let mut last = None;
        let nearest = plain.iter().map(|to| {
            if let Some(j) = *to {
                taken[j] = true;
                last = Some(j);
            }
            last
        });
        let nearest = nearest.collect();
        Self {
            plain,
            gone: Vec::new(),
            taken,
            nearest,
        }
    }

    /// The map of a file that `file` wrote, which is the file now. Every
    /// line the write kept is followed exactly, twinned or not: by its
    /// record where the write moved or changed it, else as a diff pairs the
    /// lines it did not stage.
    fn written(file: &FileRecord) -> Self {
        let gone = file.pre_to(|to| vanished(file, to));
        Self {
            gone,
            ..Self::plain(followed(file), file.post().len())
        }
    }

    /// The map of a file that `file` was to be written as, and that stands
    /// as it was: a line the write was to take out is not followed.
    fn kept(file: &FileRecord) -> Self {
        let gone = file.pre_to(|to| vanished(file, to));
        let kept = (0..).zip(&gone).map(|(i, &out)| (!out).then_some(i));
        let plain = Self::plain(kept.collect(), gone.len());
        Self { gone, ..plain }
    }

    /// The 0-based index of the line with 0-based `index` now: its own
    /// when it was followed, and otherwise the place just after the
    /// nearest earlier line that was (the first line when there is
    /// none).
    fn place(&self, index: usize) -> usize {
        if let Some(&Some(j)) = self.plain.get(index) {
            return j;
        }
        let last = self.nearest.len().saturating_sub(1);
        let nearest = self.nearest.get(index.min(last));
        nearest.copied().flatten().map_or(0, |j| j + 1)
    }
}

impl Remap {
    /// Maps the lines of `old` to those of `new`, which is `old` after
    /// the operation of `record`, if there was one. Places follow a
    /// diff, except that a line the operation moved or changed is followed
    /// to where it went, which a diff cannot tell when the line has a twin.
    pub(crate) fn new(
        old: &Snapshot,
        new: &Snapshot,
        record: Option<&UndoRecord>,
    ) -> Self {
        Self::of_write((old, new), record, None)
    }

    /// [`Self::new`], where `new` is what stands of an operation that
    /// stopped before the file of `stands`.
    fn of_write(
        (old, new): (&Snapshot, &Snapshot),
        record: Option<&UndoRecord>,
        stands: Option<&Stands<'_>>,
    ) -> Self {
        Self {
            files: [Source::Todo, Source::Done].map(|source| {
                let (before, after) = (old.file(source), new.file(source));
                walked(before.lines.len());
                if let Some(s) = stands.filter(|s| s.source() == source) {
                    return FileMap::kept(s.file);
                }
                match record.and_then(|r| r.file(source)) {
                    Some(file) => {
                        debug_assert!(
                            same(&before.lines, file.pre())
                                && same(&after.lines, file.post()),
                            "the record wrote other readings than the ones mapped"
                        );
                        FileMap::written(file)
                    }
                    None => FileMap::plain(
                        map_file(before, after),
                        after.lines.len(),
                    ),
                }
            }),
        }
    }

    /// Maps the lines each file of `record` had to those it left.
    pub(crate) fn written(record: &UndoRecord) -> Self {
        Self {
            files: [Source::Todo, Source::Done].map(|source| {
                (record.file(source)).map_or_else(
                    || FileMap::plain(Vec::new(), 0),
                    FileMap::written,
                )
            }),
        }
    }

    /// Maps the lines of `old` to those of `new` by the `plain` map of
    /// each file an outside edit changed ([`Landing::read`]); `None` for
    /// a file it left alone.
    fn outside(
        (old, new): (&Snapshot, &Snapshot),
        plain: [Option<Vec<Option<usize>>>; 2],
    ) -> Self {
        let [todo, done] = plain;
        let map = |source: Source, plain: Option<_>| {
            let lines = old.file(source).lines.len();
            walked(lines);
            let plain = plain.unwrap_or_else(|| unmoved(lines));
            FileMap::plain(plain, new.file(source).lines.len())
        };
        Self {
            files: [map(Source::Todo, todo), map(Source::Done, done)],
        }
    }

    fn of(&self, source: Source) -> &FileMap {
        source.pick(&self.files[0], &self.files[1])
    }

    /// The place of `at` now when the line is still in the list: it was
    /// followed, or it changed in place and no other line took its
    /// place. `None` for a line that an operation took out.
    pub(crate) fn track(&self, at: Place) -> Option<Place> {
        let Place { source, nr } = at;
        let map = self.of(source);
        let line = nr.index();
        let followed = map.plain.get(line)?.is_some();
        let gone = map.gone.get(line) == Some(&true);
        let now = self.place(at);
        let free = map.taken.get(now.nr.index()) != Some(&true);
        (!gone && (followed || free)).then_some(now)
    }

    /// The place of `at` now when the diff matched the line byte for byte.
    pub(crate) fn exact(&self, at: Place) -> Option<Place> {
        let index = (*self.of(at.source).plain.get(at.nr.index())?)?;
        Some(Place {
            source: at.source,
            nr: Nr::from_index(index)?,
        })
    }

    /// The place of `at` now: its own when the line was followed, and
    /// otherwise the place just after the nearest earlier line that was
    /// (the first line when there is none). A changed line is thereby
    /// the first line at its old place.
    pub(crate) fn place(&self, at: Place) -> Place {
        let Place { source, nr } = at;
        let index = self.of(source).place(nr.index());
        Place {
            source,
            nr: Nr::from_index(index).unwrap_or(nr),
        }
    }
}

/// Files that did not change map every line to itself without a diff.
fn map_file(old: &File, new: &File) -> Vec<Option<usize>> {
    if old == new {
        return unmoved(old.lines.len());
    }
    lineid::remap(&old.lines, &new.lines)
}

/// Maps each of `lines` lines to itself.
fn unmoved(lines: usize) -> Vec<Option<usize>> {
    (0..lines).map(Some).collect()
}

pub(crate) fn same(lines: &[Line], kept: &[Arc<[u8]>]) -> bool {
    lines.iter().map(Line::raw).eq(kept.iter().map(|k| &**k))
}

/// Whether a line of the record that went to `to` was taken out: it went
/// nowhere, to a blank line, or, last with no line break, past the end.
pub(crate) fn vanished(file: &FileRecord, to: Option<Nr>) -> bool {
    let line = to.and_then(|t| file.post().get(t.index()));
    line.is_none_or(|l| l.is_empty())
}

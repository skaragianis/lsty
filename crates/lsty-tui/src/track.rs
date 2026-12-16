//! Following lines from one reading of the files to the next.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

pub(crate) use lsty_core::errs::At as Place;
use lsty_core::{
    errs::{Nr, Source},
    lineid,
    list::{Snapshot, Task},
    ops::{ChangeKind, FileRecord, Landing, UndoRecord},
    todotxt::{File, Line},
};

use crate::history::{StepId, Way};

#[cfg(test)]
thread_local! {
    /// How many lines were walked to follow lines from one reading to the
    /// next, so that a test can hold an undo or a redo to one walk of the
    /// files however much its step says.
    pub(crate) static WALKED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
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
}

impl<'a> Moves<'a> {
    /// The moves from `old` to `new`, which the write `wrote` made (its
    /// record and which step it was), or an outside edit when there is
    /// none. `follow` are the lines to track exactly (see [`Remap::new`]).
    pub(crate) fn new(
        old: &'a Snapshot,
        new: &Snapshot,
        wrote: Option<(&'a UndoRecord, Stepped)>,
        follow: &[Place],
    ) -> Self {
        let record = wrote.map(|w| w.0);
        let landing = record.is_none().then(|| Landing::of(old, new));
        let paired = landing.as_ref().map(|landing| {
            [Source::Todo, Source::Done]
                .map(|source| pair(landing, old, new, source))
        });
        Self {
            remap: Remap::new(old, new, record, follow),
            landing,
            paired,
            old,
            wrote,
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

    /// Where a place that stays as it was is now: as `follow` has it, and
    /// where the diff has the line go when the task is not told apart (a
    /// line moved with no `id:`), so a reorder keeps what was held.
    pub(crate) fn held(&self, at: Place) -> Option<Place> {
        self.follow(at).or_else(|| self.remap.track(at))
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
/// when each side has one line with it; or is replaced one for one in
/// place, in a run between unchanged lines that holds as many lines on
/// each side, when its id is not another's. The other lines of a run stand
/// where they stood in it, or are gone when the run holds no task now.
fn pair(
    landing: &Landing,
    old: &Snapshot,
    new: &Snapshot,
    source: Source,
) -> Vec<Went> {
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
    for (i, j) in same_id(old, new, source, &went) {
        (went[i], taken[j]) = (Went::To(j), true);
    }
    let runs = Runs {
        old,
        new,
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
    after.iter().any(|l| had.contains(l.raw()) && !blank(l))
}

/// The two readings of a file, to settle the runs of lines between those
/// that did not change.
struct Runs<'a> {
    old: &'a Snapshot,
    new: &'a Snapshot,
    source: Source,
    /// Whether the lines were reordered, so no run says where a line went.
    reordered: bool,
}

impl Runs<'_> {
    /// Says where the old lines of the run `(olds, news)` that have no pair
    /// yet went: one for one when the run holds as many lines on each side.
    fn settle(
        &self,
        went: &mut [Went],
        taken: &[bool],
        (olds, news): (Range<usize>, Range<usize>),
    ) {
        let olds: Vec<_> =
            olds.filter(|&i| went[i] == Went::Unknown).collect();
        let news: Vec<_> = news.filter(|&j| !taken[j]).collect();
        let after = &self.new.file(self.source).lines;
        let tasks = news.iter().any(|&j| !blank(&after[j]));
        let equal = olds.len() == news.len();
        for (p, &i) in olds.iter().enumerate() {
            let pair = news
                .get(p)
                .filter(|_| equal)
                .filter(|&&j| self.replaces(i, j));
            went[i] = match (tasks, self.reordered, pair) {
                (false, ..) => Went::Gone,
                (_, true, _) => Went::Unknown,
                (.., Some(&j)) => Went::To(j),
                _ => Went::Near(news[p.min(news.len() - 1)]),
            };
        }
    }

    /// Whether the new line `j` stands for the old line `i`: neither is
    /// blank, and their ids do not tell them apart.
    fn replaces(&self, i: usize, j: usize) -> bool {
        let (old, new) =
            (self.old.file(self.source), self.new.file(self.source));
        let blanks = blank(&old.lines[i]) || blank(&new.lines[j]);
        !blanks && self.same_task(i, j)
    }

    /// Whether the old line `i` and the new line `j` can be one task by
    /// their ids: the same id, none on either, or an id on one side that
    /// the other reading gives to no line.
    fn same_task(&self, i: usize, j: usize) -> bool {
        let source = self.source;
        match (id_at(self.old, source, i), id_at(self.new, source, j)) {
            (Some(x), Some(y)) => x == y,
            (Some(x), None) => !self.new.id_in_use(x),
            (None, Some(y)) => !self.old.id_in_use(y),
            (None, None) => true,
        }
    }
}

/// The old lines that have no pair yet, with the line of the same `id:`
/// when each side has one line with it in this file.
fn same_id(
    old: &Snapshot,
    new: &Snapshot,
    source: Source,
    went: &[Went],
) -> Vec<(usize, usize)> {
    (0..went.len())
        .filter(|&i| went[i] == Went::Unknown)
        .filter_map(|i| {
            let id = id_at(old, source, i)?;
            let (a, b) = (old.by_id(id).ok()?, new.by_id(id).ok()?);
            let both = a.source() == source && b.source() == source;
            both.then(|| (i, b.nr().index()))
        })
        .collect()
}

fn blank(line: &Line) -> bool {
    line.raw().trim_ascii().is_empty()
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
    /// For each count of old lines, the new line that the nearest
    /// followed one among them went to.
    nearest: Vec<Option<usize>>,
}

impl FileMap {
    fn plain(plain: Vec<Option<usize>>) -> Self {
        let mut map = Self {
            plain,
            gone: Vec::new(),
            taken: Vec::new(),
            nearest: Vec::new(),
        };
        map.index();
        map
    }

    /// The map of a file that `file` wrote: `old` is the reading it
    /// wrote over, `new` the file now. A line of `follow` whose text is
    /// repeated is paired by the full diff, the others by the quick one.
    fn written(
        old: &File,
        new: &File,
        file: &FileRecord,
        follow: &[Place],
    ) -> Self {
        let followed = exact(file);
        let diffed = same(&new.lines, file.post());
        let mut plain = if diffed
            && twinned(old, file.source, follow, &followed.recorded)
        {
            lineid::remap(file.pre(), file.post())
        } else if diffed {
            file.diff_pre_to_post().to_vec()
        } else {
            map_file(old, new)
        };
        let lines = followed.lines.iter().zip(&followed.recorded);
        for (at, (to, recorded)) in plain.iter_mut().zip(lines) {
            if *recorded {
                *at = *to;
            }
        }
        let mut map = Self::plain(plain);
        map.gone = followed.gone;
        map
    }

    /// Works out the lookups `track` and `place` use.
    fn index(&mut self) {
        let size = self.plain.iter().flatten().max().map_or(0, |m| m + 1);
        self.taken = vec![false; size];
        let mut last = None;
        self.nearest = Vec::with_capacity(self.plain.len() + 1);
        for to in &self.plain {
            self.nearest.push(last);
            if let Some(j) = *to {
                self.taken[j] = true;
                last = Some(j);
            }
        }
        self.nearest.push(last);
    }

    /// The 0-based index of the line with 0-based `index` now: its own
    /// when it was followed, and otherwise the place just after the
    /// nearest earlier line that was (the first line when there is
    /// none).
    fn place(&self, index: usize) -> usize {
        if let Some(&Some(j)) = self.plain.get(index) {
            return j;
        }
        let before = index.min(self.plain.len());
        self.nearest
            .get(before)
            .copied()
            .flatten()
            .map_or(0, |j| j + 1)
    }
}

impl Remap {
    /// Maps the lines of `old` to those of `new`, which is `old` after
    /// the operation of `record`, if there was one. Places follow a
    /// diff, except that a line the operation moved or changed is followed
    /// to where it went, which a diff cannot tell when the line has a twin.
    /// A line of `follow` that has a twin is paired as the full diff pairs it.
    pub(crate) fn new(
        old: &Snapshot,
        new: &Snapshot,
        record: Option<&UndoRecord>,
        follow: &[Place],
    ) -> Self {
        Self {
            files: [Source::Todo, Source::Done].map(|source| {
                let (before, after) = (old.file(source), new.file(source));
                walked(before.lines.len());
                match record
                    .and_then(|r| r.files.iter().find(|f| f.source == source))
                {
                    Some(file) => {
                        FileMap::written(before, after, file, follow)
                    }
                    None => FileMap::plain(map_file(before, after)),
                }
            }),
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

/// Whether a line of `follow` in the `source` file of `old` has a twin.
/// The lines in `recorded` are followed exactly, so their twins do not count.
fn twinned(
    old: &File,
    source: Source,
    follow: &[Place],
    recorded: &[bool],
) -> bool {
    let texts: HashSet<&[u8]> = follow
        .iter()
        .filter(|p| {
            p.source == source && recorded.get(p.nr.index()) != Some(&true)
        })
        .filter_map(|p| old.lines.get(p.nr.index()).map(Line::raw))
        .collect();
    old.lines.iter().filter(|l| texts.contains(l.raw())).count() > texts.len()
}

/// Files that did not change map every line to itself without a diff.
fn map_file(old: &File, new: &File) -> Vec<Option<usize>> {
    if old == new {
        return (0..old.lines.len()).map(Some).collect();
    }
    lineid::remap(&old.lines, &new.lines)
}

/// Where each line of an old reading went through the operation that
/// wrote a file.
struct Through {
    /// The place of each line, or `None`.
    lines: Vec<Option<usize>>,
    /// Which lines the operation took out of the list.
    gone: Vec<bool>,
    /// Which lines the record places: moved or changed in place.
    recorded: Vec<bool>,
}

fn exact(file: &FileRecord) -> Through {
    let lines = file.pre_to_post();
    let mut recorded = vec![false; file.pre().len()];
    for at in file
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::Moved | ChangeKind::Changed))
        .filter_map(|c| c.nr_before)
        .map(Nr::index)
    {
        if let Some(slot) = recorded.get_mut(at) {
            *slot = true;
        }
    }
    Through {
        gone: lines.iter().map(|&to| vanished(file, to)).collect(),
        lines,
        recorded,
    }
}

pub(crate) fn same(lines: &[Line], kept: &[Arc<[u8]>]) -> bool {
    lines.iter().map(Line::raw).eq(kept.iter().map(|k| &**k))
}

/// Whether a line of the record went nowhere, or to a blank line.
fn vanished(file: &FileRecord, to: Option<usize>) -> bool {
    to.is_none_or(|t| file.post().get(t).is_some_and(|line| line.is_empty()))
}

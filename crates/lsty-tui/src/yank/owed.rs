//! The steps the history dropped, of which the last yank owes the lines
//! that nothing else holds: what each held, and how a paste takes them in.

use std::{cmp::Reverse, mem, sync::Arc};

use lsty_core::{
    errs::{Count, Source},
    list::{Near, Snapshot},
    ops::{Change, ChangeKind, FileRecord, UndoRecord},
    todotxt::{Kind, is_structural, raw_tokens, trim},
};

#[cfg(test)]
pub(crate) use self::lines::SOUGHT;
use self::{
    later::Later,
    lines::{Left, Lines, sought},
};
use super::{
    Cutting, Kept, Links, Yank, texts::Map, todo_changes, todo_of, took_out,
    unlinks,
};
use crate::{
    history::{History, Step, StepId, lost_text},
    model::Model,
};

mod later;
mod lines;
mod taken;

/// The dependents a step cut, by the id they waited for.
pub(super) type Cut = Map<Arc<[u8]>, Links>;

/// The steps an input dropped, of which the yank has not worked out yet
/// which of the lines they held are lost.
#[derive(Clone, Debug, Default)]
pub(super) struct Owed {
    held: Vec<Held>,
    /// Of the list they were dropped on, the lines that may be one of their
    /// own or of the yank; `None` while that list is the one shown.
    near: Option<Near>,
    /// The input cut the yank: all of its lines stay.
    cut: bool,
    /// The dependents each of the steps cut, by the id they waited for, as
    /// the list they were dropped on has them, with those that later cuts
    /// took, but for the steps held whole ([`Held::Whole`]): they go with
    /// the first line of the yank that has the id, if the steps lost a line.
    links: Vec<(StepId, Cut)>,
    /// The steps whose dependents a trail has ([`History::trails`]), for the
    /// same.
    followed: Vec<StepId>,
    /// The same of the steps whose dependents the yank had when they were
    /// dropped: none may be news to a yank that takes the lines.
    #[cfg(debug_assertions)]
    had: Vec<(StepId, Cut)>,
}

impl Owed {
    /// Holds the step `whole`, dropped on the list `now.0`: one that wrote
    /// lines besides its own until the settle works out the dependents it cut
    /// ([`Self::link`]), not the key that is refused. It owes none that are
    /// followed since a link it cut came back, if one did, and none if it is
    /// the cut of the yank, `yanked` ([`Yank::cut`]): that kept them at each
    /// write of the step, each id's with the one line that has it.
    fn hold(
        &mut self,
        mut whole: Whole,
        yanked: Option<StepId>,
        now: (&Snapshot, &History),
    ) -> Held {
        let id = whole.step;
        let cut = may_cut(&whole.rec);
        if now.1.trails.iter().any(|trail| trail.has(id)) {
            self.followed.push(id);
        } else if cut {
            whole.owes = yanked != Some(id);
            #[cfg(debug_assertions)]
            if !whole.owes {
                let none = Cut::default();
                let later =
                    &mut Later::new((now.0, &now.1.past), &none, [&[], &[]]);
                let cut = Yank::links_owed(&whole, later);
                self.had.push((id, cut));
            }
        }
        if cut {
            whole.thin();
            Held::Whole(Box::new(whole))
        } else {
            Held::of(whole.stamp, whole.rec)
        }
    }

    /// Works out the dependents that the steps of `all` cut, on the list
    /// `now.0`, each followed through the steps written after it, and holds
    /// them for their lines alone; `refused` are those the history had, and
    /// `had` what the yank has of other steps.
    fn link(
        all: &mut [Self],
        had: (&Cut, &[Self]),
        mut refused: Vec<(StepId, UndoRecord)>,
        now: (&Snapshot, &History),
    ) {
        for owed in &mut *all {
            owed.fetch(&mut refused, now);
        }
        let steps = all.iter().enumerate().flat_map(|(at, owed)| {
            owed.held.iter().filter_map(move |held| match held {
                Held::Whole(whole) => Some((at, &**whole)),
                Held::Stopped(..)
                | Held::Half(..)
                | Held::Step(..)
                | Held::Refused(..) => None,
            })
        });
        let mut steps: Vec<_> = steps.collect();
        // the last written first: both stacks may have dropped some
        steps.sort_by_key(|(_, whole)| Reverse(whole.stamp));
        let mut later = Later::new((now.0, &now.1.past), had.0, [had.1, all]);
        let mut cuts = Vec::new();
        for (at, whole) in steps {
            if whole.owes {
                let cut = Yank::links_owed(whole, &mut later);
                cuts.push((at, whole.step, cut));
            }
            later.left.push((whole.stamp, &whole.rec));
        }
        for (at, step, cut) in cuts {
            all[at].keep(step, cut);
        }
        for held in all.iter_mut().flat_map(|owed| &mut owed.held) {
            held.part();
        }
    }

    /// Holds whole the steps it held for the history, out of `refused`.
    fn fetch(
        &mut self,
        refused: &mut Vec<(StepId, UndoRecord)>,
        now: (&Snapshot, &History),
    ) {
        let mut all = mem::take(&mut self.held);
        for held in &mut all {
            let Held::Refused(step, stamp, yanked) = *held else {
                continue;
            };
            let rec = refused.extract_if(.., |s| s.0 == step).next();
            debug_assert!(rec.is_some(), "the history has the step");
            if let Some((_, rec)) = rec {
                let whole = Whole::new((step, rec), stamp);
                *held = self.hold(whole, yanked, now);
            }
        }
        self.held = all;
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
    /// With its [`Step::stamp`].
    Stopped(u32, UndoRecord, Source),
    /// The same of a step kept half undone, while it is to be undone.
    Half(StepId, Source),
    /// With its [`Step::stamp`].
    Step(u32, Lines),
    /// A step that wrote lines besides its own, until the settle works out
    /// the dependents it cut, and those of others through it
    /// ([`Owed::link`]).
    Whole(Box<Whole>),
    /// The same of one the history has till then
    /// ([`super::follow::Unfollowed`]), with its [`Step::stamp`] and the cut
    /// of the yank when it was dropped.
    Refused(StepId, u32, Option<StepId>),
}

/// A dropped step as it was written.
#[derive(Clone, Debug)]
struct Whole {
    step: StepId,
    rec: UndoRecord,
    /// Its [`Step::stamp`].
    stamp: u32,
    /// Whether the yank may lack dependents it cut.
    owes: bool,
}

impl Whole {
    fn new((step, rec): (StepId, UndoRecord), stamp: u32) -> Self {
        Self {
            step,
            rec,
            stamp,
            owes: false,
        }
    }

    /// Drops the texts of the lines it changed besides its own: each is also
    /// among the lines of its file.
    fn thin(&mut self) {
        let files = self.rec.files.iter_mut();
        let all = files.flat_map(|f| &mut f.changes);
        for c in all.filter(|c| !c.own && c.kind == ChangeKind::Changed) {
            (c.before, c.after) = (Vec::new(), Vec::new());
        }
        for file in &mut self.rec.files {
            file.changes.shrink_to_fit();
        }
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
    fn of(stamp: u32, rec: UndoRecord) -> Self {
        match rec.unwritten {
            Some(file) => Self::Stopped(stamp, rec, file),
            None => Self::Step(stamp, Lines::of(rec)),
        }
    }

    /// Takes a step held whole apart, for its lines.
    fn part(&mut self) {
        if let Self::Whole(whole) = self {
            let none = UndoRecord {
                action: String::new(),
                files: Vec::new(),
                unwritten: None,
            };
            let rec = mem::replace(&mut whole.rec, none);
            *self = Self::of(whole.stamp, rec);
        }
    }

    /// The write that stopped, if it is one, and the file it did not get to
    /// replace.
    fn stopped<'a>(
        &'a self,
        hist: &'a History,
    ) -> Option<(&'a UndoRecord, Source)> {
        match self {
            Self::Stopped(_, rec, file) => Some((rec, *file)),
            Self::Half(step, file) => {
                hist.to_undo(*step).map(|step| (&step.rec, *file))
            }
            Self::Step(..) | Self::Whole(_) | Self::Refused(..) => None,
        }
    }

    /// The lines a write that stopped left in neither file, each with the
    /// file it was in or was to go to.
    fn lost<'a>(
        &'a self,
        hist: &'a History,
    ) -> impl Iterator<Item = (Source, &'a [u8])> {
        let stopped = self.stopped(hist);
        let lost = stopped.map(|(rec, file)| rec.lost(file));
        lost.into_iter().flatten()
    }

    /// Its [`Step::stamp`], unless nothing of it is lost.
    fn stamp(&self, hist: &History) -> Option<u32> {
        match self {
            Self::Step(stamp, _)
            | Self::Stopped(stamp, ..)
            | Self::Refused(_, stamp, _) => Some(*stamp),
            Self::Whole(whole) => Some(whole.stamp),
            Self::Half(step, _) => hist.to_undo(*step).map(Step::stamp),
        }
    }

    /// Every line that stood once it was written: of a step that took none
    /// out, none.
    fn left(&mut self, hist: &History) -> Left {
        if let Self::Step(_, lines) = self {
            return mem::take(&mut lines.left);
        }
        let Some((rec, unwritten)) = self.stopped(hist) else {
            return Left::default();
        };
        let stood = |source| {
            let wrote = source != unwritten;
            let left = |f| if wrote { FileRecord::post(f) } else { f.pre() };
            rec.file(source).map_or(&[][..], left)
        };
        // a write stops between the two files: it has lines of both
        let todo = stood(Source::Todo);
        let all = [todo, stood(Source::Done)].concat();
        ((all, todo.len()), None)
    }

    /// The text of each line held.
    fn texts<'a>(
        &'a self,
        hist: &'a History,
    ) -> impl Iterator<Item = &'a [u8]> {
        let step = match self {
            Self::Step(_, lines) => &lines.all[..],
            Self::Stopped(..)
            | Self::Half(..)
            | Self::Whole(_)
            | Self::Refused(..) => &[],
        };
        let lost = self.lost(hist).map(|(_, had)| had);
        lost.chain(step.iter().map(|l| &l.had[..]))
    }
}

impl Yank {
    /// Whether no step is owed but those kept half undone: the state in
    /// which alone a yank follows a write, a reading or a turn of a step
    /// ([`Model::settle_owed`]).
    pub(super) fn settled(&self) -> bool {
        self.owed.iter().all(Owed::half)
    }

    /// Whether it owes what the refused step `step` cut: it is not its own
    /// cut, which it has the links of.
    pub(super) fn owes_links(&self, step: StepId) -> bool {
        let mut held = self.owed.iter().flat_map(|owed| &owed.held);
        held.any(|held| {
            matches!(held, Held::Refused(id, _, cut)
                if *id == step && *cut != Some(step))
        })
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
    /// the steps owed cut, `refused` those the history had.
    fn owes_of(
        &mut self,
        old: &Snapshot,
        hist: &History,
        refused: Vec<(StepId, UndoRecord)>,
    ) {
        let Some(first) = self.owed.iter().position(|o| o.near.is_none())
        else {
            return;
        };
        let (had, owed) = self.owed.split_at_mut(first);
        Owed::link(owed, (&self.links, had), refused, (old, hist));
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

    /// Keeps the dependents that the step of `cutting` cut by `changes`, with
    /// no lines, as nobody asks them.
    pub(super) fn cut_from(
        &mut self,
        changes: &[Change],
        mut cutting: Cutting<'_>,
    ) {
        cutting.again(&mut self.links, false);
        for c in changes.iter().filter(|c| took_out(c)) {
            if cutting.left == 0 {
                break;
            }
            let had = self.links.len();
            cutting.line(&mut self.links, had, &c.before);
        }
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

/// Adds the [`own_words`] of the line `raw` to `words`, a space after each.
pub(super) fn words_into(words: &mut Vec<u8>, raw: &[u8]) {
    for word in own_words(raw) {
        words.extend_from_slice(word);
        words.push(b' ');
    }
}

/// The person's own text of the line `raw`: all but the tags that lsty writes
/// or acts on. A `file:` is the person's.
pub(super) fn own_words(raw: &[u8]) -> impl Iterator<Item = &[u8]> {
    let own = |key: &[u8]| {
        key == b"file" || key != b"wontdo" && !is_structural(key, true)
    };
    let all = raw_tokens(raw);
    all.filter(move |t| t.kind != Kind::Tag || own(t.key))
        .map(|t| t.text)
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
        let any = |step: &Step| Held::any(&step.rec);
        let whole = self.hist.keep_refused(&mut dropped, any);
        dropped.retain(any);
        let steps = dropped.len() + whole.len();
        let yank = if steps == 0 && left.is_empty() {
            self.clip.as_mut()
        } else {
            Some(self.clip.get_or_insert_default())
        };
        let Some(yank) = yank else {
            return;
        };
        let yanked = yank.cut.take();
        if steps > 0 {
            let stamps = dropped.iter().map(|step| (step.id, step.stamp()));
            let stamps = stamps.chain(whole.iter().copied());
            self.hist.past.dropped.extend(stamps);
            let mut owed = Owed {
                cut,
                ..Owed::default()
            };
            // no more than they need: many inputs may drop one each
            let mut all = Vec::with_capacity(steps);
            all.extend(dropped.into_iter().map(|step| {
                let now = (&self.snap, &self.hist);
                let stamp = step.stamp();
                let whole = Whole::new((step.id, step.rec), stamp);
                owed.hold(whole, yanked, now)
            }));
            let whole = whole.into_iter();
            let held = |(id, stamp)| Held::Refused(id, stamp, yanked);
            all.extend(whole.map(held));
            owed.held = all;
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
        self.settle_dropped();
        self.hist.end_trails();
    }

    fn settle_dropped(&mut self) {
        let refused = self.follow_refused();
        let Some(yank) = self.clip.as_mut().filter(|y| !y.owed.is_empty())
        else {
            return;
        };
        yank.owes_of(&self.snap, &self.hist, refused);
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
        self.hist.give(yank, other.as_deref_mut());
        unsent |= changed;
        yank.early = match other {
            Some(_) => Early::Either { unsent },
            None if lost || ours.is_some() => Early::Lost { unsent },
            None => Early::Asked,
        };
        self.hist.either = other;
    }

    /// Works out the lines of the steps the last yank still owes; `read` is
    /// what the clipboard holds. Tells whether that is the yank, as it is
    /// taken to be when it can't be read, and whether the paste is to put
    /// the yank in whatever that is, and to copy it out.
    pub(super) fn settle_yank(&mut self, read: Option<&[u8]>) -> (bool, bool) {
        let refused = self.follow_refused();
        let Some(yank) = self.clip.as_mut() else {
            return (false, false);
        };
        let ours = read.is_none_or(|read| yank.is(read));
        let (had, mut own) = yank.end_early(ours, &mut self.hist.either);
        if !yank.owed.is_empty() {
            yank.owes_of(&self.snap, &self.hist, refused);
            let whole = (Some(ours || had), true);
            own |= yank.settle(whole, &self.hist, &mut None).1;
            self.hist.give(yank, None);
        }
        if own {
            // only now: no key before the paste reads the text
            yank.text = None;
        }
        if yank.lines.is_empty() {
            self.clip = None;
        }
        self.hist.end_trails();
        (ours, own)
    }
}

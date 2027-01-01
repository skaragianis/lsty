//! What the steps of the history cut, followed as if its lines were yanked
//! once the list alone will not tell the links any more.

use std::{
    cell::LazyCell, collections::HashSet, hash::BuildHasherDefault, mem,
};

use lsty_core::{
    list::Snapshot,
    ops::{Landing, UndoRecord, may_name},
    todotxt::Line,
};

use super::{
    Cutting, Given, Retaken, Write, Yank, keep_in, owed::wrote_todo,
    todo_changes, took_out, unlinks,
};
use crate::{
    history::{History, Step, StepId, Way},
    model::Model,
    retell::Quick,
    track::{Moves, Remap, Stepped},
};

/// What some steps cut, followed as if one yank had their lines: once a link
/// that one of them cut came back and was taken off again, the list does not
/// tell it.
#[derive(Debug)]
pub(crate) struct Trail {
    /// The steps it is kept for, until each is undone or redone.
    pub(crate) steps: Vec<StepId>,
    pub(crate) yank: Yank,
}

impl Trail {
    /// The trail of a step refused for a loop, whose cuts no paste gives back.
    pub(crate) fn nothing(step: StepId) -> Self {
        Self {
            steps: vec![step],
            yank: Yank::default(),
        }
    }

    /// Whether it is kept for the step `step`.
    pub(crate) fn has(&self, step: StepId) -> bool {
        self.steps.contains(&step)
    }

    /// Whether it is kept for one of the steps `held`.
    fn is_for(&self, held: &HashSet<StepId>) -> bool {
        self.steps.iter().any(|step| held.contains(step))
    }
}

/// Which cuts of a trail a yank takes for the steps `taken`: theirs, and for
/// each id those of a later step that took a link of theirs off again.
pub(super) struct Told<'a> {
    taken: &'a [StepId],
    /// Who took which off again, in the order of the ids; `None` when the
    /// yank takes every cut.
    again: Option<Vec<Retaken>>,
}

/// The same for one id.
pub(super) struct ToldOf<'a> {
    taken: &'a [StepId],
    again: Option<Vec<StepId>>,
}

impl<'a> Told<'a> {
    pub(super) fn new(trail: &Trail, taken: &'a [StepId]) -> Self {
        let all = trail.steps.iter().all(|step| taken.contains(step));
        let again = (!all).then(|| {
            let mut again = trail.yank.again.clone();
            again.sort_by_key(|a| a.of);
            again
        });
        Self { taken, again }
    }

    /// For the id whose links in the trail have the `line`.
    pub(super) fn of(&self, line: usize) -> ToldOf<'a> {
        let taken = self.taken;
        let again = self.again.as_ref().map(|all| {
            let from = all.partition_point(|a| a.of < line);
            let all = all.iter().skip(from);
            told_by(all.take_while(|a| a.of == line), taken)
        });
        ToldOf { taken, again }
    }
}

/// The steps of `all`, in their order, that took links of `taken` off again,
/// or of one that did.
fn told_by<'a>(
    all: impl Iterator<Item = &'a Retaken>,
    taken: &[StepId],
) -> Vec<StepId> {
    let mut told = Vec::new();
    for Retaken { had, by, .. } in all {
        if taken.contains(had) || told.contains(had) {
            told.push(*by);
        }
    }
    told
}

impl ToldOf<'_> {
    pub(super) fn has(&self, step: StepId) -> bool {
        self.taken.contains(&step)
            || self.again.as_ref().is_none_or(|all| all.contains(&step))
    }
}

/// A step and what it wrote.
type Did<'a> = (StepId, &'a UndoRecord);

/// The lines `step` changed, as they were, if it took one out and what it
/// cut is not `followed` already. An edit takes none out, and a history can
/// be long.
fn cut_from<'a>(
    (step, rec): Did<'a>,
    followed: &[Trail],
) -> impl Iterator<Item = &'a [u8]> + use<'a> {
    let followed = followed.iter().any(|trail| trail.has(step));
    let file = wrote_todo(rec).filter(|_| !followed);
    let changes = file.map(|file| &file.changes[..]);
    let changes = changes.filter(|all| all.iter().any(took_out));
    changes.unwrap_or_default().iter().map(|c| &c.before[..])
}

/// The ids of the `id:` words of `raw`; its own is one of them.
pub(super) fn id_words(raw: &[u8]) -> impl Iterator<Item = &[u8]> {
    let words = raw.split(|&b| b == b' ' || b == b'\t');
    words.filter_map(|w| w.strip_prefix(b"id:"))
}

/// What the steps refused since the last settle left to follow: what each
/// did stands, though it left the stack.
#[derive(Debug)]
pub(crate) struct Unfollowed {
    /// Which stack they were on.
    way: Way,
    /// The steps, sorted, that cut from an id which one of them named.
    cuts: Vec<StepId>,
    /// What those that earlier inputs dropped did, in the order they were
    /// refused in. Those of this input are in [`History::dropped`].
    refused: Vec<(StepId, UndoRecord)>,
}

impl History {
    /// Every step it holds.
    pub(crate) fn held(&self) -> impl Iterator<Item = &Step> {
        self.undo.iter().chain(&self.redo).chain(&self.dropped)
    }

    /// Lets go of the trails that are kept for no step it still holds.
    pub(super) fn end_trails(&mut self) {
        if self.trails.is_empty() {
            return;
        }
        let held: HashSet<_> = self.held().map(|step| step.id).collect();
        self.trails.retain(|trail| trail.is_for(&held));
    }

    /// Has `yank`, and `other`, the same if the clipboard no longer holds it,
    /// take in what is followed of the steps they settled, which are the same.
    pub(super) fn give(&mut self, yank: &mut Yank, other: Option<&mut Yank>) {
        let taken = mem::take(&mut yank.takes);
        if taken.is_empty() {
            return;
        }
        let mut trails = mem::take(&mut self.trails);
        if let Some(other) = other {
            debug_assert_eq!(other.takes, taken, "both settled the same");
            other.takes.clear();
            for trail in &mut trails {
                other.take_trail(trail, &taken, false);
            }
        }
        let held: HashSet<_> = self.held().map(|step| step.id).collect();
        for trail in &mut trails {
            let last = !trail.is_for(&held);
            yank.take_trail(trail, &taken, last);
        }
        self.trails = trails;
    }

    /// Whether a step it holds may have taken a link off.
    fn unlinked(&self) -> bool {
        let mut changes = self.held().flat_map(|step| todo_changes(&step.rec));
        changes.any(unlinks)
    }

    /// Whether a step on a stack stopped before its files were written.
    fn stopped(&self) -> bool {
        let mut steps = self.undo.iter().chain(&self.redo);
        steps.any(|step| step.rec.unwritten.is_some())
    }

    /// Keeps the steps `dropped` whole for the settle, when that is to follow
    /// cuts through them. Gives those whose lines may be `held` nowhere else.
    pub(super) fn keep_refused(
        &mut self,
        dropped: &mut Vec<Step>,
        held: impl Fn(&Step) -> bool,
    ) -> Vec<StepId> {
        let Some(all) = &mut self.unfollowed else {
            return Vec::new();
        };
        let whole = dropped.iter().filter(|step| held(step));
        let whole = whole.map(|step| step.id).collect();
        // what each said is dropped with it
        all.refused.extend(dropped.drain(..).map(|s| (s.id, s.rec)));
        whole
    }
}

/// Those of the steps `under` one that is `refused` that cut from an id which
/// a line this wrote waits or waited on.
fn cuts_named<'a>(
    under: impl Iterator<Item = &'a Step>,
    refused: &'a Step,
    followed: &[Trail],
) -> Vec<StepId> {
    // Most steps took no line out, and the one refused may hold many.
    let named = LazyCell::new(|| {
        let mut named = HashSet::<_, BuildHasherDefault<Quick>>::default();
        let changes = todo_changes(&refused.rec).iter();
        for text in changes.flat_map(|c| [&c.before, &c.after]) {
            may_name(text, |dep| {
                named.insert(dep);
                false
            });
        }
        named
    });
    let cut = under.filter(|step| {
        let mut ids = cut_from(step.did(), followed).flat_map(id_words);
        // each of many cuts may have most of the same ids
        ids.any(|id| named.contains(id))
    });
    cut.map(|step| step.id).collect()
}

/// What the `steps` at the places `cuts`, which are in order, cut, followed
/// through the steps after each to the list `now`. One walk does for all, so
/// that it costs the same whatever the number of cuts.
fn follow<'a>(
    steps: impl Iterator<Item = Did<'a>>,
    cuts: Vec<usize>,
    now: &Snapshot,
    given: &[Given],
) -> Trail {
    let mut trail = Trail {
        steps: Vec::with_capacity(cuts.len()),
        yank: Yank::default(),
    };
    // The write they were followed to, from the first cut on.
    let mut last: Option<&UndoRecord> = None;
    let mut read = Vec::new();
    let mut cuts = cuts.into_iter().peekable();
    let steps = steps.enumerate();
    let all = steps.filter(|(_, (_, rec))| wrote_todo(rec).is_some());
    for (at, (step, rec)) in all {
        let write = Write::new(rec, Stepped::New(step));
        let yank = &mut trail.yank;
        if let Some(last) = last {
            let landing = Landing::between(last, rec);
            yank.read(&landing);
            yank.written(&Remap::written(rec), &write);
            yank.follow(&write);
            keep_in(&mut [&mut *yank], &write, given, &mut read);
        }
        let ours = cuts.next_if_eq(&at).is_some();
        if ours {
            let cutting = Cutting::new(step, write.off(), given);
            yank.cut_from(todo_changes(rec), cutting);
            trail.steps.push(step);
        }
        last = (ours || last.is_some()).then_some(rec);
    }
    if let Some(last) = last {
        trail.yank.read(&Landing::since(last, now));
    }
    trail
}

impl Model {
    /// Follows what a step cut from an id that an outside edit takes a link
    /// to off again.
    pub(crate) fn watch_edit(&mut self, moves: &Moves<'_>) {
        if !self.hist.waited {
            return;
        }
        let Some(landing) = &moves.landing else {
            return;
        };
        // Most sessions took none off, and a list can be long.
        if !self.hist.unlinked() {
            return;
        }
        let gone = landing.gone(moves.old);
        let off: HashSet<_> = gone.flat_map(Line::deps).collect();
        // Most edits take none off, and a history can be long.
        if off.is_empty() {
            return;
        }
        // The yanks go on from the list they stand in.
        let from = if self.live.landed {
            &self.snap
        } else {
            moves.old
        };
        let History {
            undo,
            redo,
            dropped,
            given,
            trails,
            ..
        } = &mut self.hist;
        let named = |(_, s): &(usize, &Step)| {
            let ids = cut_from(s.did(), trails).flat_map(id_words);
            ids.into_iter().any(|id| off.contains(id))
        };
        // The key that read the edit may have dropped a step already.
        let mut new = Vec::new();
        for steps in [undo, redo, dropped] {
            let cuts = steps.iter().enumerate().filter(named);
            let cuts: Vec<_> = cuts.map(|(at, _)| at).collect();
            if !cuts.is_empty() {
                let steps = steps.iter().map(Step::did);
                new.push(follow(steps, cuts, from, given));
            }
        }
        trails.append(&mut new);
    }

    /// Notes the steps under `id`, on the stack `way` turns, that cut from an
    /// id that a line it wrote waits or waited on: it is refused, so what it
    /// did stands, and it leaves the stack. What they cut is followed at the
    /// settle, not by the key that is refused.
    pub(crate) fn watch_refused(&mut self, way: Way, id: StepId) {
        if !self.hist.waited {
            return;
        }
        // those of one stack are followed at once
        if self.hist.unfollowed.as_ref().is_some_and(|u| u.way != way) {
            self.settle_owed();
        }
        let steps = self.hist.steps(way);
        let Some(refused) = steps.iter().rposition(|step| step.id == id)
        else {
            return;
        };
        let noted = self.hist.unfollowed.as_ref();
        let noted = noted.map_or(&[][..], |u| &u.cuts);
        let under = steps[..refused].iter();
        let under = under.filter(|s| noted.binary_search(&s.id).is_err());
        let trails = &self.hist.trails;
        let cuts = cuts_named(under, &steps[refused], trails);
        if cuts.is_empty() {
            return;
        }
        let all = self.hist.unfollowed.get_or_insert_with(|| Unfollowed {
            way,
            cuts: Vec::new(),
            refused: Vec::new(),
        });
        all.cuts.extend(cuts);
        all.cuts.sort_unstable();
        // a reading of the same list may show one that stopped whole, or put
        // it back on its other stack
        if self.hist.stopped() {
            self.settle_owed();
        }
    }

    /// Follows what the steps noted cut to the list shown, the one they were
    /// noted on, through those refused since. Gives these.
    pub(super) fn follow_refused(&mut self) -> Vec<(StepId, UndoRecord)> {
        let Some(Unfollowed { way, cuts, refused }) =
            self.hist.unfollowed.take()
        else {
            return Vec::new();
        };
        // They are followed up to the first one refused: what that one cut
        // is worked out there with them.
        let owes = |id| self.clip.as_ref().is_some_and(|y| y.owes_links(id));
        let trails = &self.hist.trails;
        let first = refused.first().map(|(step, rec)| (*step, rec));
        let last = first.filter(|&s| cut_from(s, trails).next().is_some());
        let last = last.map(|(step, _)| step).filter(|&id| owes(id));
        let hist = &self.hist;
        // each was the top of the stack when it was refused
        let gone = hist.dropped.iter().rev().map(Step::did);
        let gone = gone.chain(refused.iter().rev().map(|(s, rec)| (*s, rec)));
        let steps = hist.steps(way).iter().map(Step::did).chain(gone);
        let noted =
            |s: StepId| cuts.binary_search(&s).is_ok() || last == Some(s);
        let at = steps.clone().enumerate().filter(|(_, (s, _))| noted(*s));
        let at = at.map(|(at, _)| at).collect();
        let trail = follow(steps, at, &self.snap, &hist.given);
        self.hist.trails.push(trail);
        refused
    }
}

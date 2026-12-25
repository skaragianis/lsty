//! What the steps of the history cut, followed as if its lines were yanked
//! once the list alone will not tell the links any more.

use std::collections::HashSet;

use lsty_core::{
    list::Snapshot,
    ops::{Landing, UndoRecord, may_name},
    todotxt::Line,
};

use super::{
    Given, Write, Yank, owed::wrote_todo, todo_changes, took_out, unlinks,
};
use crate::{
    history::{History, Step, StepId, Way},
    model::Model,
    track::{Moves, Remap, Stepped},
};

/// The lines `step` changed, as they were, if it took one out and what it
/// cut is not followed already. An edit takes none out, and a history can be
/// long.
fn cut_from(step: &Step) -> impl Iterator<Item = &[u8]> {
    let followed = step.aside.as_ref().is_some_and(|a| a.kept.is_some());
    let file = wrote_todo(&step.rec).filter(|_| !followed);
    let changes = file.map(|file| &file.changes[..]);
    let changes = changes.filter(|all| all.iter().any(took_out));
    changes.unwrap_or_default().iter().map(|c| &c.before[..])
}

/// The ids of the `id:` words of `raw`; its own is one of them.
pub(super) fn id_words(raw: &[u8]) -> impl Iterator<Item = &[u8]> {
    let words = raw.split(|&b| b == b' ' || b == b'\t');
    words.filter_map(|w| w.strip_prefix(b"id:"))
}

/// Follows what each of `steps` at `cuts`, in order, cut to the list `now`.
/// Tells whether there are any.
fn watch(
    steps: &mut [Step],
    cuts: Vec<usize>,
    now: &Snapshot,
    given: &[Given],
) -> bool {
    let any = !cuts.is_empty();
    if any {
        for (at, yank) in follow(steps, cuts, now, given) {
            steps[at].aside.get_or_insert_default().kept = Some(yank);
        }
    }
    any
}

/// What each step at `cuts` cut, followed through the steps after it to the
/// list `now`. One walk does for all, as each of many may be a cut.
fn follow(
    steps: &[Step],
    cuts: Vec<usize>,
    now: &Snapshot,
    given: &[Given],
) -> Vec<(usize, Yank)> {
    let mut all: Vec<(usize, Yank)> = Vec::new();
    // The write they were followed to, from the first cut on.
    let mut last: Option<&UndoRecord> = None;
    let mut cuts = cuts.into_iter().peekable();
    let steps = steps.iter().enumerate();
    for (at, step) in steps.filter(|(_, s)| wrote_todo(&s.rec).is_some()) {
        let write = Write::new(&step.rec, Stepped::New(step.id));
        if let Some(last) = last {
            let landing = Landing::between(last, &step.rec);
            let remap = Remap::written(&step.rec);
            for (_, yank) in &mut all {
                yank.read(&landing);
                yank.written(&remap, &write);
                yank.keep(&write, given);
            }
        }
        if cuts.next_if_eq(&at).is_some() {
            let changes = todo_changes(&step.rec);
            let cut = Yank::cut_of(step.id, changes, write.off(), given);
            all.push((at, cut));
        }
        last = (!all.is_empty()).then_some(&step.rec);
    }
    let Some(last) = last else {
        return all;
    };
    let landing = Landing::since(last, now);
    for (_, yank) in &mut all {
        yank.read(&landing);
    }
    all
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
        let steps = self.hist.undo.iter().chain(&self.hist.redo);
        let took = |s: &Step| todo_changes(&s.rec).iter().any(unlinks);
        if !steps.chain(&self.hist.dropped).any(took) {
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
            followed,
            ..
        } = &mut self.hist;
        let named = |(_, s): &(usize, &Step)| {
            cut_from(s).flat_map(id_words).any(|id| off.contains(id))
        };
        // The key that read the edit may have dropped a step already.
        for steps in [undo, redo, dropped] {
            let cuts = steps.iter().enumerate().filter(named);
            let cuts = cuts.map(|(at, _)| at).collect();
            *followed |= watch(steps, cuts, from, given);
        }
    }

    /// Follows what the steps under `id`, on the stack `way` turns, cut from
    /// an id that a line it wrote waits or waited on: it is refused, so what
    /// it did stands, and it leaves the stack.
    pub(crate) fn watch_refused(&mut self, way: Way, id: StepId) {
        if !self.hist.waited {
            return;
        }
        let History {
            undo,
            redo,
            given,
            followed,
            ..
        } = &mut self.hist;
        let steps = match way {
            Way::Undo => undo,
            Way::Redo => redo,
        };
        let Some(refused) = steps.iter().rposition(|step| step.id == id)
        else {
            return;
        };
        // Most steps took no line out, and the one refused may hold many.
        let under = steps[..refused].iter().enumerate();
        let ids = under.flat_map(|(at, step)| {
            cut_from(step).flat_map(id_words).map(move |id| (id, at))
        });
        let mut ids: Vec<(&[u8], usize)> = ids.collect();
        if ids.is_empty() {
            return;
        }
        ids.sort_unstable();
        let mut named = HashSet::new();
        let mut note = |dep| {
            let at = ids.partition_point(|&(id, _)| id < dep);
            if ids.get(at).is_some_and(|&(id, _)| id == dep) {
                named.insert(dep);
            }
            false
        };
        for change in todo_changes(&steps[refused].rec) {
            for text in [&change.before, &change.after] {
                may_name(text, &mut note);
            }
        }
        ids.retain(|(id, _)| named.contains(id));
        let mut cuts: Vec<_> = ids.into_iter().map(|(_, at)| at).collect();
        cuts.sort_unstable();
        cuts.dedup();
        *followed |= watch(steps, cuts, &self.snap, given);
    }
}

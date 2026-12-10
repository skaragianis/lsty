//! Sticky tasks: tasks that the human's own action made stop matching
//! the view stay in sight until the next key or mouse input, or until the
//! notice that tells of them is over; the one that a count, keys under way, a
//! selection, a field or a prompt started from stays while that lasts.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use lsty_core::{
    errs::{self, Msg, NoteKind, Nr, Part, Source},
    keys::Matcher,
    list::{Snapshot, Task},
};

use crate::{
    insert::Draft,
    line::{Line, LineKind},
    messages,
    model::Model,
    motion::View,
    rows::Row,
    track::{Moves, Place, Remap, Touched, place_of},
};

/// The text that takes the place of the date and claim columns.
pub(crate) const WORD: &str = "filtered";

/// The lines that are shown though the view does not match them.
#[derive(Debug, Default)]
pub(crate) struct Sticky {
    /// Each line held, with whether the input being handled held it.
    held: BTreeMap<Place, bool>,
    /// The number the todo file had for the line of an archived task.
    origin: BTreeMap<Place, Nr>,
    /// The lines that stay while the cursor is on one of them or between
    /// them: archived tasks that came back still done, which the next steps
    /// name by row.
    pinned: BTreeSet<Place>,
    /// The lines pinned together, those the view shows since among them:
    /// the first and last bound where the cursor keeps the others. It
    /// starts again at the first pin after none is left.
    span: BTreeSet<Place>,
    /// The pinned lines an own write took out of the list, by file and
    /// text: the write that brings one back done (an undo, a redo, a paste
    /// of a cut) pins and holds it again.
    parked: BTreeSet<Text>,
}

impl Sticky {
    pub(crate) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub(crate) fn has(&self, at: Place) -> bool {
        self.held.contains_key(&at)
    }

    pub(crate) fn hold(&mut self, at: Place) {
        self.held.insert(at, true);
    }

    /// Makes every line held one that an earlier input held.
    pub(crate) fn age(&mut self) {
        self.held.values_mut().for_each(|fresh| *fresh = false);
    }

    /// Drops the lines an earlier input held, but `keep` and those pinned
    /// that are `done` still; whether there were any. A pin stays on a row
    /// that is open, for an undo that makes it done again.
    pub(crate) fn drop_aged(
        &mut self,
        keep: &[Option<Place>],
        done: impl Fn(Place) -> bool,
    ) -> bool {
        let before = self.held.len();
        self.held.retain(|at, fresh| {
            *fresh
                || keep.contains(&Some(*at))
                || (self.pinned.contains(at) && done(*at))
        });
        self.origin.retain(|at, _| self.held.contains_key(at));
        self.pinned
            .retain(|at| self.held.contains_key(at) || !done(*at));
        self.held.len() != before
    }

    /// Moves the places to `new`, the next reading; those of lines that
    /// are gone are dropped. A pinned line an own write took out is parked
    /// until one brings a line with its text back; an outside edit is never
    /// sticky.
    pub(crate) fn remap(&mut self, moves: &Moves<'_>, new: &Snapshot) {
        let (remap, old, own) = (&moves.remap, moves.old, !moves.outside());
        let track = |set: &BTreeSet<Place>| {
            set.iter().filter_map(|&at| remap.track(at)).collect()
        };
        let gone = self.pinned.iter().filter(|&&at| remap.track(at).is_none());
        let lines = gone.filter_map(|at| old.at(at.source, at.nr));
        if own {
            self.parked.extend(lines.map(|task| text_of(old, task)));
        }
        let mut next = Self {
            pinned: track(&self.pinned),
            span: track(&self.span),
            parked: std::mem::take(&mut self.parked),
            ..Self::default()
        };
        if own {
            next.unpark(old, new);
        }
        for (&at, &fresh) in &self.held {
            let Some(now) = remap.track(at) else {
                continue;
            };
            next.held.insert(now, fresh);
            if let Some(&was) = self.origin.get(&at) {
                next.origin.insert(
                    now,
                    remap
                        .place(Place {
                            source: Source::Todo,
                            nr: was,
                        })
                        .nr,
                );
            }
        }
        *self = next;
    }

    /// Pins and holds again each parked line that `new` has more of, done,
    /// than `old`.
    fn unpark(&mut self, old: &Snapshot, new: &Snapshot) {
        let mut back = Vec::new();
        self.parked.retain(|line| {
            let now = done_as(new, line);
            let away = now.len() <= done_as(old, line).len();
            if !away {
                back.extend(now);
            }
            away
        });
        self.held.extend(back.iter().map(|&at| (at, true)));
        self.pinned.extend(&back);
        self.span.extend(back);
    }

    /// `tasks` with the archived tasks that are sticky put back among
    /// the todo tasks, where they came from.
    pub(crate) fn placed<'a>(&self, tasks: Vec<&'a Task>) -> Vec<&'a Task> {
        if self.origin.is_empty() {
            return tasks;
        }
        let (mut back, rest): (Vec<_>, Vec<_>) = tasks
            .into_iter()
            .partition(|task| self.origin.contains_key(&place_of(task)));
        back.sort_by_key(|task| self.origin[&place_of(task)]);
        let mut back = back.into_iter().peekable();
        let mut out = Vec::new();
        for task in rest {
            let past = |back: &&Task| {
                task.source() == Source::Done
                    || self.origin[&place_of(back)] <= task.nr()
            };
            while let Some(early) = back.next_if(past) {
                out.push(early);
            }
            out.push(task);
        }
        out.extend(back);
        out
    }
}

impl Model {
    /// Marks the tasks at `touched`; the next rows let go of those the view
    /// matches. They are places of the current reading. A task that went
    /// from the todo file to the done file notes where it stood, so that it
    /// is drawn there while sticky.
    pub(crate) fn stick(&mut self, moved: &Remap, touched: &[Touched]) {
        for line in touched {
            let at = line.now;
            self.sticky.hold(at);
            if let Some(was) = line.was
                && at.source == Source::Done
                && was.source == Source::Todo
            {
                self.sticky.origin.insert(at, moved.place(was).nr);
            }
        }
    }

    /// Lets go of every hold on a task that the view matches or that is
    /// gone, so that a hold made for a view that has changed since never
    /// shows later; a pinned row stays held, until the next input lets it
    /// go once it is open (see `drop_aged`).
    pub(crate) fn release_matched(&mut self) {
        let scope = self.scope();
        let shown: Vec<_> = self
            .sticky
            .held
            .keys()
            .copied()
            .filter(|at| {
                let Some(task) = self.snap.at(at.source, at.nr) else {
                    return true;
                };
                !self.sticky.pinned.contains(at)
                    && scope.holds(&self.snap, task)
            })
            .collect();
        for at in &shown {
            self.sticky.held.remove(at);
            self.sticky.origin.remove(at);
        }
        self.sticky.pinned.retain(|at| !shown.contains(at));
    }

    /// Puts the cursor on the touched task it stood on (`from`) when that
    /// is sticky: a write by keys leaves a task it archived in view, and
    /// the cursor stays with it.
    pub(crate) fn stick_cursor(
        &mut self,
        touched: &[Touched],
        from: Option<Place>,
    ) {
        if let Some(own) = touched.iter().find(|t| t.was == from)
            && self.sticky.has(own.now)
            && let Some(i) = self.row_at(own.now)
        {
            self.cursor = i;
            self.scroll();
        }
    }

    /// Pins the sticky rows that the notes of `msgs` name as come back still
    /// done, and puts the cursor on the first.
    pub(crate) fn pin_still_done(&mut self, msgs: &[Msg]) {
        let notes = msgs
            .iter()
            .filter(|m| m.kind() == Some(NoteKind::StillDone));
        let named = notes.flat_map(Msg::parts).filter_map(|part| match part {
            Part::Name(errs::Name {
                source,
                place: Some(errs::Place::Written(nr)),
                ..
            }) => Some(Place {
                source: *source,
                nr: *nr,
            }),
            Part::Name(_) | Part::Text(_) => None,
        });
        let pinned: Vec<Place> =
            named.filter(|&at| self.sticky.has(at)).collect();
        if let Some(i) = pinned.first().and_then(|&at| self.row_at(at)) {
            self.cursor = i;
            self.scroll();
        }
        let snap = &self.snap;
        if !pinned.is_empty()
            && !self.sticky.pinned.iter().any(|&at| is_done(snap, at))
        {
            self.sticky.span.clear();
        }
        self.sticky.span.extend(&pinned);
        self.sticky.pinned.extend(pinned);
    }

    /// Adds the sticky notice to the message when any touched task is
    /// shown as sticky, unless a selection keeps that row past what the
    /// notice says.
    pub(crate) fn keep_sticky(&mut self, touched: &[Touched]) {
        let stuck: HashSet<Place> = self
            .rows
            .iter()
            .filter(|r| r.sticky)
            .map(Row::place)
            .collect();
        let pinned = touched.iter().any(|t| {
            self.sticky.pinned.contains(&t.now) && is_done(&self.snap, t.now)
        });
        if pinned {
            self.note(messages::PINNED);
        } else if self.visual.is_none()
            && touched.iter().any(|t| stuck.contains(&t.now))
        {
            self.note(messages::STICKY);
        }
    }

    /// Adds a notice to the status message, or shows it alone.
    pub(crate) fn note(&mut self, text: &str) {
        let said = self.message.text().map_or_else(
            || text.to_owned(),
            |message| format!("{message}; {text}"),
        );
        self.message.say(said);
    }

    /// The row that shows the line at `at`.
    pub(crate) fn row_at(&self, at: Place) -> Option<usize> {
        self.rows.iter().position(|r| r.place() == at)
    }

    /// The place the cursor row is drawn at: for an archived task that is
    /// sticky, where it stood in the todo file.
    pub(crate) fn drawn_cursor(&self) -> Option<Place> {
        self.cursor_place().map(|at| {
            self.sticky.origin.get(&at).map_or(at, |&nr| Place {
                source: Source::Todo,
                nr,
            })
        })
    }

    /// Whether keys, a selection, a field or a prompt are under way from the
    /// row under the cursor.
    fn goes_on_from_cursor(&self) -> bool {
        let typing = self.matchers.get(&self.key_mode());
        typing.is_some_and(Matcher::waits)
            || self.visual.is_some()
            || self.edit.as_ref().is_some_and(Draft::replacing)
            || matches!(
                self.line,
                Some(Line {
                    kind: LineKind::Tasks(_),
                    ..
                })
            )
    }

    /// The rows that what is under way stands on: the cursor's, where a
    /// selection started and where the button went down.
    pub(crate) fn under_way(&self) -> [Option<Place>; 3] {
        let going_on = self.goes_on_from_cursor().then(|| self.cursor_place());
        [going_on.flatten(), self.visual, self.pointer.anchor()]
    }

    /// Lists the rows again without the tasks that an earlier input kept
    /// in sight, the cursor on the first row at or after where its row
    /// was drawn and the view as it was.
    /// A cursor motion keeps the row under the cursor for itself, so that
    /// it counts over the rows that stay and may step off it; any other key
    /// acts on the rows as drawn, as its hint read them. What goes on from
    /// that row keeps it for as long as it lasts, and a selection the row it
    /// started from.
    /// A refilter on its way does this itself, and the rows stay as drawn
    /// until then. Wherever the rows are listed again, the selected names
    /// that no task has go.
    /// Tells whether a row left.
    pub(crate) fn leave_sticky(&mut self, keep: Option<Place>) -> bool {
        if self.refilter.owed {
            return false;
        }
        let place = self.drawn_cursor();
        let view = self.view_offset();
        let [going_on, visual, press] = self.under_way();
        let span = self.sticky.span.iter().filter_map(|&at| self.row_at(at));
        let (lo, hi) =
            span.fold((usize::MAX, 0), |(lo, hi), i| (lo.min(i), hi.max(i)));
        if lo <= hi && !(lo..=hi).contains(&self.cursor) {
            self.sticky.pinned.clear();
            self.sticky.parked.clear();
        }
        let keep = [keep, going_on, visual, press];
        let top = self.rows.get(self.top).map(Row::place);
        let snap = &self.snap;
        let left = self.sticky.drop_aged(&keep, |at| is_done(snap, at));
        if left {
            self.rebuild_at(place, view);
            // A view with the cursor out of it keeps its top task.
            let kept = top.and_then(|at| self.row_at(at));
            if let (View::Top(_), Some(i)) = (view, kept) {
                self.keep_top(i);
            }
        }
        left
    }
}

/// Whether the task at `at` is there and no longer open.
pub(crate) fn is_done(snap: &Snapshot, at: Place) -> bool {
    snap.at(at.source, at.nr)
        .is_some_and(|task| !task.is_open())
}

/// A line by its file and its text.
type Text = (Source, Vec<u8>);

fn text_of(snap: &Snapshot, task: &Task) -> Text {
    (task.source(), snap.line(task).raw().to_vec())
}

/// The places of the done tasks of `snap` whose line is `line`.
fn done_as(snap: &Snapshot, line: &Text) -> Vec<Place> {
    let done = snap.in_source(line.0).iter().filter(|t| !t.is_open());
    done.filter(|t| text_of(snap, t) == *line)
        .map(place_of)
        .collect()
}

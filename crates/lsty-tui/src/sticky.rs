//! Sticky tasks: tasks that the human's own action made stop matching
//! the view stay in sight until the next key or mouse input, or until the
//! notice that tells of them is over; the one that a count, keys under way, a
//! selection, a field or a prompt started from stays while that lasts.

use std::collections::{BTreeMap, HashSet};

use lsty_core::{
    errs::{Clause, Msg, Nr, Screen, Source},
    keys::Matcher,
    list::Task,
};

use crate::{
    insert::Draft,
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
}

impl Sticky {
    pub(crate) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Whether the tasks stay in file order: no archived task is put
    /// back among the todo tasks ([`Sticky::placed`]).
    pub(crate) fn keeps_order(&self) -> bool {
        self.origin.is_empty()
    }

    pub(crate) fn has(&self, at: Place) -> bool {
        self.held.contains_key(&at)
    }

    pub(crate) fn clear(&mut self) {
        self.held.clear();
        self.origin.clear();
    }

    pub(crate) fn hold(&mut self, at: Place) {
        self.held.insert(at, true);
    }

    /// Lets go of the line at `at`.
    pub(crate) fn let_go(&mut self, at: Place) {
        self.origin.remove(&at);
        self.held.remove(&at);
    }

    /// Makes every line held one that an earlier input held.
    pub(crate) fn age(&mut self) {
        self.held.values_mut().for_each(|fresh| *fresh = false);
    }

    /// Drops the lines an earlier input held, but `keep`; whether there
    /// were any.
    pub(crate) fn drop_aged(&mut self, keep: &[Option<Place>]) -> bool {
        let before = self.held.len();
        self.held
            .retain(|at, fresh| *fresh || keep.contains(&Some(*at)));
        self.origin.retain(|at, _| self.held.contains_key(at));
        self.held.len() != before
    }

    /// Moves the places to the new reading; those of lines that are gone
    /// are dropped.
    pub(crate) fn remap(&mut self, moves: &Moves<'_>) {
        let mut next = Self::default();
        for (&at, &fresh) in &self.held {
            let Some(now) = moves.held(at) else {
                continue;
            };
            next.held.insert(now, fresh);
            if let Some(&was) = self.origin.get(&at) {
                next.origin.insert(
                    now,
                    moves
                        .remap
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

    /// `tasks` with the archived tasks that are sticky put back among
    /// the todo tasks, where they came from.
    pub(crate) fn placed<'a>(&self, tasks: Vec<&'a Task>) -> Vec<&'a Task> {
        if self.keeps_order() {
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
    /// shows later.
    pub(crate) fn release_matched(&mut self) {
        let scope = self.scope();
        let shown: Vec<_> = self
            .sticky
            .held
            .keys()
            .copied()
            .filter(|at| {
                self.snap
                    .at(at.source, at.nr)
                    .is_none_or(|task| scope.holds(&self.snap, task))
            })
            .collect();
        for at in &shown {
            self.sticky.let_go(*at);
        }
    }

    /// Lets go of the done line kept in sight of each task whose todo line
    /// still shows, and puts the cursor there from it.
    pub(crate) fn let_go_of_left(&mut self) {
        let left = std::mem::take(&mut self.live.left);
        // Most writes leave none: no row is gone through then.
        if left.is_empty() {
            return;
        }
        let on = self.cursor_place();
        let back = left.iter().find(|(done, _)| on == Some(*done));
        let at = back.map_or(on, |&(_, todo)| Some(todo));
        for (done, _) in &left {
            self.sticky.let_go(*done);
        }
        let view = self.view_offset();
        let mut rows = std::mem::take(&mut self.rows);
        rows.retain(|r| !r.sticky || self.sticky.has(r.place()));
        self.list(rows);
        self.follow(at, view);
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
        if self.visual.is_none()
            && touched.iter().any(|t| stuck.contains(&t.now))
        {
            self.note(Clause::Screen(Screen::Sticky));
        }
    }

    /// Adds a notice to the status message, or shows it alone.
    pub(crate) fn note(&mut self, said: impl Into<Msg>) {
        self.message.add(said);
    }

    /// The row that shows the line at `at`.
    pub(crate) fn row_at(&self, at: Place) -> Option<usize> {
        self.rows.iter().position(|r| r.place() == at)
    }

    /// The row that shows the line at `at`: searched for when the rows
    /// are in file order, else looked for from row `from` outwards, as
    /// quick as the row is near.
    pub(crate) fn row_near(&self, at: Place, from: usize) -> Option<usize> {
        if self.ordered {
            return self.rows.binary_search_by_key(&at, Row::place).ok();
        }
        let from = from.min(self.rows.len());
        let (up, down) = self.rows.split_at(from);
        let shows = |r: Option<&Row>| r.is_some_and(|r| r.place() == at);
        let (mut up, mut down) = (up.iter().rev(), down.iter());
        for d in 0..=self.rows.len() {
            if shows(down.next()) {
                return Some(from + d);
            }
            if shows(up.next()) {
                return from.checked_sub(d + 1);
            }
        }
        None
    }

    /// The row that shows each line, found once for many lookups.
    pub(crate) fn row_index(&self) -> impl Fn(Place) -> Option<usize> + use<> {
        let mut rows: [Vec<Option<usize>>; 2] = Default::default();
        for (i, row) in self.rows.iter().enumerate() {
            let at = row.place();
            let [todo, done] = &mut rows;
            let file = at.source.pick(todo, done);
            let n = at.nr.index();
            if file.len() <= n {
                file.resize(n + 1, None);
            }
            if let Some(slot) = file.get_mut(n) {
                *slot = Some(i);
            }
        }
        move |at| {
            let [todo, done] = &rows;
            at.source
                .pick(todo, done)
                .get(at.nr.index())
                .copied()
                .flatten()
        }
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

    /// Where the cursor is listed again once `keep` stays: its own place
    /// when its row is kept, where it was drawn when that row may go.
    pub(crate) fn cursor_kept(&self, keep: &[Option<Place>]) -> Option<Place> {
        if keep.contains(&self.cursor_place()) {
            self.cursor_place()
        } else {
            self.drawn_cursor()
        }
    }

    /// Whether keys, a selection, a field or a prompt are under way from the
    /// row under the cursor.
    fn goes_on_from_cursor(&self) -> bool {
        let typing = self.matchers.get(&self.key_mode());
        typing.is_some_and(Matcher::waits)
            || self.visual.is_some()
            || self.edit.as_ref().is_some_and(Draft::replacing)
            || self.prompt().is_some()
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
    /// until then.
    /// Tells whether a row left.
    pub(crate) fn leave_sticky(&mut self, keep: Option<Place>) -> bool {
        if self.refilter.owed {
            return false;
        }
        let view = self.view_offset();
        let [going_on, visual, press] = self.under_way();
        let keep = [keep, going_on, visual, press];
        let place = self.cursor_kept(&keep);
        let top = self.rows.get(self.top).map(Row::place);
        let left = self.sticky.drop_aged(&keep);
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

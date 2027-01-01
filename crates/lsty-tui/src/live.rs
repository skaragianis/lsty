//! Keeping the list in step with the files: the watcher's notices, the
//! debounce, the reload and what the status line says about it.

use std::{
    borrow::Cow,
    cell::{Cell, LazyCell},
    collections::HashSet,
    time::Duration,
};

use jiff::tz::TimeZone;
use lsty_core::{
    Vars,
    config::Config,
    conflicts,
    dates::Clock,
    discover::{self, FileState, Found},
    errs::{self, Clause, Code, Fail, Failed, Nr, Screen, Source, Status},
    list::{self, Params, Snapshot},
    lock::Cancel,
    ops::{Change, Landing},
    todotxt::File,
};

use crate::{
    actions::{Stands, places},
    counts::ids_of,
    deps::Now,
    hint::Hint,
    model::{Lost, Model, Owed},
    motion::View,
    msg::{Cmd, Msg},
    rows::Row,
    track::{Moves, Place, Went, Wrote},
    visual::Selected,
    watch::{Notice, Watcher},
};

/// How long after the first event the reload runs.
pub(crate) const DEBOUNCE: Duration = Duration::from_millis(50);

/// The watch on the files, or why it could not start.
pub(crate) type Watching = Result<Box<dyn Watcher>, Fail>;

/// Where a reload is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// Nothing is owed.
    #[default]
    Idle,
    /// An event started the debounce.
    Waiting,
    /// The files are being read. `dirty`: an event came, or a reload fell
    /// due, meanwhile, and one more reload is owed after it.
    Loading { dirty: bool },
}

/// Whether a reading found what the list shows: the same file state, and
/// the same bytes, which parse the same.
pub(crate) fn same_state(new: &Snapshot, shown: &Snapshot) -> bool {
    new.found().state == shown.found().state
        && new.todo().same_bytes(shown.todo())
        && new.done().same_bytes(shown.done())
}

/// Everything a reading of the files needs, so that it can run on
/// another thread.
#[derive(Debug)]
pub(crate) struct Load {
    found: Found,
    config: Config,
    pub(crate) clock: Clock,
    cancel: Cancel,
    pub(crate) serial: u64,
}

impl Load {
    /// Reads the files, waiting for their locks, and returns the result
    /// as the message for the model.
    #[must_use]
    pub(crate) fn read(self) -> Msg {
        let result =
            fetch(&self.found, &self.config, &self.clock, &self.cancel);
        answer(self.serial, self.clock, result)
    }
}

/// The message for the reading of generation `serial`.
pub(crate) fn answer(
    serial: u64,
    clock: Clock,
    result: errs::Result<Snapshot>,
) -> Msg {
    Msg::Loaded(Box::new(Reading {
        serial,
        clock,
        result,
    }))
}

/// A load is told by its generation.
impl PartialEq for Load {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
    }
}

impl Eq for Load {}

/// What a [`Load`] found.
pub(crate) struct Reading {
    pub(crate) serial: u64,
    pub(crate) clock: Clock,
    pub(crate) result: errs::Result<Snapshot>,
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reading")
            .field("serial", &self.serial)
            .field("ok", &self.result.is_ok())
            .finish_non_exhaustive()
    }
}

/// A reading is told by its generation.
impl PartialEq for Reading {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
    }
}

impl Eq for Reading {}

/// What the status line says about the files.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Shown {
    /// The todo file was there and is not any more.
    deleted: bool,
    /// The last reload found the lock busy.
    pub(crate) busy: bool,
    unwatched: bool,
}

/// A message, with the count of the status message that said it.
pub(crate) type Counted = (errs::Msg, u64);

/// What the model knows about the files beyond the list.
#[derive(Default)]
pub(crate) struct Live {
    watcher: Option<Box<dyn Watcher>>,
    phase: Phase,
    /// The lists the core read when it refused a write, or read again when
    /// one stopped, and the clock they were read by, shown once the input is
    /// over.
    pub(crate) read: Cell<Option<(Snapshot, Clock)>>,
    /// The files a refused write staged, for the checks to read it by.
    #[cfg(any(test, feature = "fuzzing"))]
    pub(crate) would: Cell<Option<[Vec<u8>; 2]>>,
    /// Why a write of the input stopped after it wrote, said once the
    /// input is over; `read` then holds the files as it left them, or none
    /// when they cannot be read.
    pub(crate) halted: Cell<Option<errs::Error>>,
    /// The tasks a write that stopped put in the done file and did not take
    /// out of the todo file, each with its line in both, the done one first.
    pub(crate) left: Vec<(Place, Place)>,
    /// Held once the list shown is the one that stands of a write that
    /// stopped ([`Model::stands`]), until the input is over: the rows of the
    /// lines it was to take out, each with its index among all.
    pub(crate) stood: Option<Vec<(usize, Row)>>,
    /// What a write of the input said first, of a write that stopped
    /// before it, put on the status line once the input is over.
    pub(crate) lead: Cell<Option<errs::Msg>>,
    /// The message of the last refusal, with the count of the status
    /// message that said it, to name by places once they are shown while
    /// it still shows; and what follows it on the status line, read
    /// against them.
    pub(crate) refused: (Option<Counted>, Option<Hint>),
    /// The messages of a write that changed nothing, and the count of the
    /// message that said them: the tasks they name keep their places until
    /// the rows kept in sight go.
    pub(crate) no_op: Option<(Vec<errs::Msg>, u64)>,
    pub(crate) shown: Shown,
    /// How many sync conflict copies there were at the last look.
    copies: usize,
    /// Counts what changes the state shown, and each write that left files
    /// that cannot be read. A reading that started under an older number
    /// is out of date and dropped.
    serial: u64,
    /// Whether the input being handled wrote the files.
    pub(crate) wrote: bool,
    /// Whether the last yank already stands in the reading shown next.
    pub(crate) landed: bool,
    /// The list a write left that stopped where the files cannot be read:
    /// the yanks stand in it, not in the list shown, until the next reading.
    pub(crate) unshown: Option<Snapshot>,
    /// Whether the input being handled is a `:` line typed without the
    /// range, which does not run over the tasks selected.
    pub(crate) unranged: bool,
    /// What fails in the writes of a test.
    #[cfg(test)]
    pub(crate) hooks: Option<&'static dyn lsty_core::fsio::Hooks>,
}

/// Reads both files under shared locks. A folder that is missing has
/// nothing to lock: the list is empty.
pub(crate) fn fetch(
    found: &Found,
    config: &Config,
    clock: &Clock,
    cancel: &Cancel,
) -> errs::Result<Snapshot> {
    let mut found = found.clone();
    found.state = discover::locate(&found.todo)?.1;
    let params = Params::new(clock.clone(), config);
    if found.state == FileState::DirMissing {
        Ok(Snapshot::build(
            found,
            File::default(),
            File::default(),
            &params,
        ))
    } else {
        list::load(&found, config.lock_timeout, cancel, &params)
    }
}

/// [`fetch`] of the files `shown` was read from; `None` when they are as it
/// has them.
pub(crate) fn fetch_new(
    shown: &Snapshot,
    config: &Config,
    clock: &Clock,
    cancel: &Cancel,
) -> errs::Result<Option<Snapshot>> {
    let found = shown.found();
    let state = discover::locate(&found.todo)?.1;
    if [state, found.state] != [FileState::Exists; 2] {
        return fetch(found, config, clock, cancel).map(Some);
    }
    let params = Params::new(clock.clone(), config);
    shown.read_again(config.lock_timeout, cancel, &params)
}

/// The clock at the moment `now` gives, in `zone`.
pub(crate) fn clock_in(now: &Now, zone: &TimeZone) -> errs::Result<Clock> {
    // A reading of time that takes nothing from the environment
    let vars: &Vars<'_> = &|_| None;
    Clock::new(vars, now(), zone.clone())
}

impl Model {
    /// The clock at the time of the call.
    pub(crate) fn clock_now(&self) -> errs::Result<Clock> {
        clock_in(&self.deps.now, &self.deps.zone)
    }

    /// Keeps the watch on the files. When it could not start the list is
    /// reloaded every minute instead.
    pub(crate) fn keep_watch(&mut self, watch: Option<Watching>) {
        match watch {
            Some(Ok(watcher)) => self.live.watcher = Some(watcher),
            Some(Err(why)) => self.unwatched_because(why),
            None => {}
        }
    }

    /// What the watch tells.
    pub(crate) fn on_notice(&mut self, notice: Notice) -> Vec<Cmd> {
        match notice {
            Notice::Changed => self.on_event().into_iter().collect(),
            Notice::Failed(why) => {
                self.unwatched_because(why);
                Vec::new()
            }
        }
    }

    /// Says once that the watch is down and the list reloads every
    /// minute.
    fn unwatched_because(&mut self, why: Fail) {
        if self.live.shown.unwatched {
            return;
        }
        self.live.shown.unwatched = true;
        let failed = Failed::Watch(self.base_name());
        self.warn(Clause::Screen(Screen::Failed(failed, why)));
    }

    /// An event starts the debounce. Events within it extend nothing;
    /// one during a reading owes one more reload.
    fn on_event(&mut self) -> Option<Cmd> {
        match self.live.phase {
            Phase::Idle => {
                self.live.phase = Phase::Waiting;
                Some(Cmd::After {
                    delay: DEBOUNCE,
                    msg: Msg::Reload,
                })
            }
            Phase::Loading { .. } => {
                self.live.phase = Phase::Loading { dirty: true };
                None
            }
            Phase::Waiting => None,
        }
    }

    /// Starts reading the files again.
    pub(crate) fn reload(&mut self) -> Option<Cmd> {
        let clock = match self.clock_now() {
            Ok(clock) => clock,
            Err(e) => {
                self.live.phase = Phase::Idle;
                self.alert(e.said().clone());
                return None;
            }
        };
        self.live.phase = Phase::Loading { dirty: false };
        self.look_for_copies();
        if let Some(watcher) = self.live.watcher.as_mut() {
            // A folder that cannot be watched is told by the next event.
            drop(watcher.rewatch());
        }
        Some(Cmd::Load(Box::new(Load {
            found: self.snap.found().clone(),
            config: self.deps.config.clone(),
            clock,
            cancel: self.cancel.clone(),
            serial: self.live.serial,
        })))
    }

    /// A reading is back. One that started before the state shown last
    /// changed, or before a write that left nothing to show, is dropped and
    /// owed again.
    pub(crate) fn on_loaded(&mut self, reading: Reading) -> Vec<Cmd> {
        let stale = reading.serial != self.live.serial;
        let owed =
            stale || matches!(self.live.phase, Phase::Loading { dirty: true });
        self.live.phase = Phase::Idle;
        if !stale {
            match reading.result {
                Ok(snap) => self.accept(Cow::Owned(snap), reading.clock),
                Err(e) => self.failed(&e),
            }
        }
        if !owed {
            return Vec::new();
        }
        self.on_event().into_iter().collect()
    }

    /// A reload that failed: the next event or minute reads again.
    fn failed(&mut self, e: &errs::Error) {
        if e.code() == Code::LockTimeout {
            self.live.shown.busy = true;
        } else {
            self.alert(e.said().clone());
        }
    }

    /// Shows the lists read since the input wrote or was refused, as a
    /// reading of the watch would be, before the next input reads the list;
    /// then why its write stopped, in place of what one that ran says, or the
    /// tasks of the refusal named by their places in the list, and the hint.
    pub(crate) fn show_read(&mut self) {
        if let Some((snap, clock)) = self.live.read.take() {
            self.unseen = true;
            self.accept(Cow::Owned(snap), clock);
            self.let_go_of_left();
        }
        if let Some(aside) = self.live.stood.take() {
            self.unseen = true;
            self.read_as_shown();
            self.show_aside(aside);
            self.let_go_of_left();
        }
        if let Some(e) = self.live.halted.take() {
            self.fail(&e);
        }
        self.name_refusal();
    }

    /// Whether a write of the input stopped and left files that cannot be
    /// read: nothing it did is shown, as no reading would tell what stands.
    pub(crate) fn unread(&mut self) -> bool {
        self.live.halted.get_mut().is_some()
            && self.live.read.get_mut().is_none()
            && self.live.stood.is_none()
    }

    /// Shows `snap`, the list `wrote` left, and has the last yank follow it:
    /// one that stopped before it replaced the todo file did nothing there,
    /// so the yank goes to the files as they were read again.
    /// Tells whether the write chose the row the cursor went to.
    pub(crate) fn land(
        &mut self,
        snap: Snapshot,
        clock: Clock,
        wrote: Option<&Wrote<'_>>,
    ) -> bool {
        self.settle_owed();
        let unread = self.unread();
        if unread {
            self.kept = None;
            // A reading on its way began before the write.
            self.live.serial += 1;
        }
        let now = self.live.read.get_mut().as_ref().map(|(now, _)| now);
        let stands = wrote.and_then(|w| w.stands.as_ref());
        let now = now.or_else(|| stands.map(|_| &snap));
        if let (Some(w), Some(now)) = (wrote, now) {
            let as_read = || now.todo().lines == self.snap.todo().lines;
            if stands.map_or_else(as_read, |s| s.source() == Source::Todo) {
                self.live.left = w.moved().collect();
            }
        }
        self.hist.owed = wrote
            .filter(|w| w.record.unwritten == Some(Source::Todo))
            .map(|w| w.step);
        let owed = self.hist.owed.is_some();
        // It goes to the files as they were read again.
        let now = now.filter(|_| owed);
        if let Some(now) = now {
            let landing = LazyCell::new(|| Landing::of(&self.snap, now));
            let yanks = self.clip.iter_mut().chain(self.hist.kept());
            yanks.for_each(|yank| yank.read(&landing));
        }
        self.live.landed |= now.is_some();
        let follows = wrote.filter(|_| !owed);
        if let Some(wrote) = wrote {
            self.count_wrote(wrote);
        }
        if unread {
            self.follow_unshown(follows, snap);
            return false;
        }
        let landed = self.install(snap, clock, wrote);
        if let Some(wrote) = follows {
            self.keep_links(wrote);
        }
        landed
    }

    /// Puts what a write said first, of a write that stopped, beside
    /// the message the input left, said or not.
    pub(crate) fn show_lead(&mut self) {
        if let Some(lead) = self.live.lead.take() {
            self.message.lead(lead);
        }
    }

    /// Starts a reload now, or after the one under way. The minute does
    /// this watched or not, since a watch can miss events (network and
    /// shared folders).
    pub(crate) fn read_now(&mut self) -> Option<Cmd> {
        match self.live.phase {
            Phase::Idle => self.reload(),
            Phase::Loading { .. } | Phase::Waiting => self.on_event(),
        }
    }

    /// Makes `snap` the state shown. After a write the cursor stays on its
    /// task. After an outside edit it stays on a line that did not change
    /// and is still shown, and otherwise on its screen row. A step of the
    /// panels that is owed lists first, with its own holds.
    /// Tells whether the write chose the row the cursor went to.
    pub(crate) fn install(
        &mut self,
        snap: Snapshot,
        clock: Clock,
        wrote: Option<&Wrote<'_>>,
    ) -> bool {
        self.settle_owed();
        self.flush_refilter();
        let place = self.cursor_place();
        let offset = self.view_offset();
        let ends = self.selection_ends();
        let typed = self.typed_lines();
        let old = std::mem::replace(&mut self.snap, snap);
        self.hist.waited |= old.any_waits() || self.snap.any_waits();
        let moves = Moves::new(&old, &self.snap, wrote);
        self.note_reading(&old, clock, wrote.is_some());
        self.remap_places(&moves);
        self.land_prompt(&moves);
        self.remap_drafts(&moves);
        if let Some(w) = wrote {
            self.stick(&moves.remap, w.touched);
        }
        self.rebuild_panels();
        // An open field aims at its place. That is in the coordinates of
        // the reading before a write, which is right because the line the
        // write adds takes that index.
        let spot = self.edit.as_ref().and_then(|d| d.at);
        let old_rows = self.list_again(&moves);
        self.refresh_popup(&moves);
        let aim = spot.or_else(|| {
            if moves.outside() {
                return self.followed(&old_rows, self.cursor, &moves);
            }
            place.map(|at| moves.remap.place(at))
        });
        let landed = wrote.and_then(|wrote| {
            self.landing(&AfterWrite {
                old: &old_rows,
                moves: &moves,
                wrote,
                cursor: place,
            })
        });
        let chose = landed.is_some();
        let (aim, offset, reveal) = match landed {
            // The top of the view stays; the cursor is shown by the
            // least scroll.
            Some(at) => (Some(at), View::Top(self.top), true),
            None => (aim, offset, matches!(offset, View::Cursor(_))),
        };
        match aim {
            Some(_) => self.follow(aim, offset),
            None => self.stay_on_row(),
        }
        let ends =
            ends.map(|ends| self.selection_after(ends, &old_rows, &moves));
        self.resume(ends);
        let typed = typed.filter(|_| moves.outside());
        self.check_typed(typed, Some(&moves));
        if wrote.is_some() {
            // The person sees the list their own write left.
            self.lost = Lost::default();
        }
        if reveal {
            self.scroll();
        }
        chose
    }

    /// Records that a reading took the place of `old`.
    fn note_reading(&mut self, old: &Snapshot, clock: Clock, wrote: bool) {
        let was = old.found().state == FileState::Exists;
        let gone = was || self.live.shown.deleted;
        self.live.shown.deleted = gone && !self.file_exists();
        self.live.serial += 1;
        self.live.wrote |= wrote;
        self.clock = clock;
    }

    /// Where the line at row `from` of `old` is now, to put the cursor
    /// there. After an outside edit that is where its task went, or where
    /// the line stands in the run it was replaced in, when that is shown;
    /// when it is gone, or hidden, or on a blank line, the nearest row
    /// still shown: the one below, else the one above. A line that moved
    /// without an id has none.
    fn followed(
        &self,
        old: &[Place],
        from: usize,
        moves: &Moves<'_>,
    ) -> Option<Place> {
        let at = *old.get(from)?;
        if !moves.outside() {
            return moves.follow(at);
        }
        let aim = |at: Place| {
            let (Went::To(j) | Went::Near(j)) = moves.went(at) else {
                return None;
            };
            let nr = Nr::from_index(j)?;
            Some(Place { nr, ..at })
        };
        if moves.went(at) == Went::Unknown {
            return None;
        }
        // One row is looked for by a pass; the rows near it, many, by an
        // index built only then.
        aim(at).filter(|&to| self.row_at(to).is_some()).or_else(|| {
            let shown = self.row_index();
            let aim = |at| aim(at).filter(|&to| shown(to).is_some());
            aim(nearest(old, from, true, |at| aim(at).is_some())?)
        })
    }

    /// The lines the keys typed so far are about, when any wait for more.
    pub(crate) fn typed_lines(&self) -> Option<Vec<Place>> {
        if let Some(range) = self.open_range() {
            return Some(range);
        }
        let matcher = self.matchers.get(&self.key_mode())?;
        (matcher.waits() || self.visual.is_some())
            .then(|| self.lines_under(matcher.count()))
    }

    /// The lines of the last selection, which an open command line may name
    /// as its range.
    fn open_range(&self) -> Option<Vec<Place>> {
        let open = self.line.is_some() && self.visual.is_none();
        let (a, c) = open.then(|| self.last_visual_rows().ok()).flatten()?;
        Some(places(
            &self.snap,
            &ids_of(self.rows_between(a.min(c), a.max(c))),
        ))
    }

    /// The lines of the `count` rows from the cursor.
    fn lines_under(&self, count: usize) -> Vec<Place> {
        places(&self.snap, &ids_of(self.rows_of(count)))
    }

    /// Notes that the keys typed, or the selection, are no longer about
    /// the same lines after a reading, or that a count was typed before
    /// it. They stay, for a motion to go on; the first key that would
    /// write, or `y`, refuses (see [`Model::writes_lost`]). An open
    /// prompt is checked too (see [`Model::split_prompt`]).
    pub(crate) fn check_typed(
        &mut self,
        typed: Option<Vec<Place>>,
        moves: Option<&Moves<'_>>,
    ) {
        self.split_prompt();
        let kept = self
            .lost
            .keys()
            .map(|(c, held)| (c, self.hold(held, moves)));
        if let Some((count, held)) = kept {
            self.lost.hold_keys(count, held);
        }
        // A selection a reading ended holds no keys: its prompt is on no
        // task.
        let typed = typed.filter(|_| self.lost.owed() != Owed::Selection);
        let (None, Some(typed)) = (self.lost.keys(), typed) else {
            return;
        };
        let count = self.typed_count();
        let now = self.open_range().unwrap_or_else(|| self.lines_under(count));
        let same = typed
            .iter()
            .map(|&at| moves.map_or(Some(at), |m| m.kept(at)))
            .eq(now.into_iter().map(Some));
        // A selection or a command line knows its own lines; a count
        // typed is lost at any reading of the file.
        let alone = self.visual.is_none() && self.line.is_none();
        let pending = alone && count > 0 && moves.is_some();
        if same && !pending {
            return;
        }
        let held = alone.then(|| self.hold(&typed, moves));
        self.lost.hold_keys(count, held.unwrap_or_default());
    }

    /// Where the tasks of `lines` are after a reading, while they stand
    /// as one shown run; none when one can no longer be told from a twin.
    fn hold(&self, lines: &[Place], moves: Option<&Moves<'_>>) -> Vec<Place> {
        let Some(moves) = moves else {
            return self.covered(lines.iter().copied());
        };
        if !moves.all_told(lines.iter().copied(), &self.snap) {
            return Vec::new();
        }
        self.covered(lines.iter().filter_map(|&at| moves.follow(at)))
    }

    /// The selection `ends` held over the rows `old`, each line where its task
    /// went; none when one can no longer be told from a twin, which ends it.
    fn selection_after(
        &self,
        ends: (usize, usize),
        old: &[Place],
        moves: &Moves<'_>,
    ) -> Selected {
        let place = |row: usize| old.get(row).copied();
        let rows = ends.0.min(ends.1)..=ends.0.max(ends.1);
        if moves.all_told(rows.filter_map(place), &self.snap) {
            Selected::of(ends, |row| moves.follow(place(row)?))
        } else {
            Selected::default()
        }
    }

    /// The places of those of `lines` that are still shown, in the order
    /// of the rows, when they stand in one run; none else.
    fn covered(&self, lines: impl Iterator<Item = Place>) -> Vec<Place> {
        let mut rows = self.run_of(lines).unwrap_or_default();
        rows.sort_unstable();
        rows.into_iter()
            .filter_map(|i| self.rows.get(i))
            .map(Row::place)
            .collect()
    }

    /// Where a write sends the cursor, when it takes it off its task. It
    /// goes by the action's own lines (see [`Change::own`]): an undo or
    /// redo by [`Self::undo_landing`], a delete or a completion of the
    /// cursor's task by [`Self::removal_landing`].
    fn landing(&self, w: &AfterWrite<'_>) -> Option<Place> {
        if w.wrote.step.rewound() {
            self.undo_landing(w)
        } else {
            self.removal_landing(w)
        }
    }

    /// An undo or redo sends the cursor to the first row of the lines it
    /// made appear, else the nearest row left below the topmost line it
    /// removed, else the topmost row of the lines it changed.
    fn undo_landing(&self, w: &AfterWrite<'_>) -> Option<Place> {
        let first = |lines: &HashSet<Place>| {
            self.rows
                .iter()
                .map(Row::place)
                .find(|at| lines.contains(at))
        };
        let appeared = w.own(|c| c.before.is_empty(), |c| c.nr_after);
        if let Some(at) = first(&appeared) {
            return Some(at);
        }
        let vanished = w.own(|c| c.after.is_empty(), |c| c.nr_before);
        if let Some(at) = w.old.iter().position(|at| vanished.contains(at)) {
            return w.beside(&HashSet::new(), at);
        }
        first(&w.own(|_| true, |c| c.nr_after))
    }

    /// A delete or a completion of the cursor's task sends the cursor to
    /// the first row below it that the write did not act on; a delete with
    /// none below takes the nearest above. A task that a stopped write
    /// moved and left in the todo file counts as acted on there.
    fn removal_landing(&self, w: &AfterWrite<'_>) -> Option<Place> {
        let action = w.wrote.record.action.as_str();
        if !matches!(action, "del" | "do" | "wontdo") {
            return None;
        }
        let mut acted = w.own(|_| true, |c| c.nr_before);
        acted.extend(self.live.left.iter().map(|&(_, was)| was));
        let ours = acted.contains(&w.cursor?);
        ours.then(|| w.beside(&acted, self.cursor))?
    }

    /// Counts the sync conflict copies beside the files; the status line
    /// says so for as long as there are any.
    pub(crate) fn look_for_copies(&mut self) {
        self.live.copies = conflicts::warnings(self.snap.found()).len();
    }

    /// What the status line says about the files.
    pub(crate) fn notices(&self) -> Vec<String> {
        let (name, shown) = (self.base_name(), &self.live.shown);
        let copies = self.live.copies;
        [
            shown.deleted.then(|| Status::Deleted(name.clone())),
            shown.busy.then_some(Status::LastRead(name)),
            (copies > 0).then_some(Status::Copies(copies)),
        ]
        .iter()
        .flatten()
        .map(Status::words)
        .collect()
    }
}

/// What a write did, and what the cursor was on before it.
struct AfterWrite<'a> {
    /// The rows before the write.
    old: &'a [Place],
    moves: &'a Moves<'a>,
    wrote: &'a Wrote<'a>,
    cursor: Option<Place>,
}

impl AfterWrite<'_> {
    /// The places `nr` gives of the write's own changes that `keep` keeps;
    /// a line of a file not written is where it was.
    fn own(
        &self,
        keep: fn(&Change) -> bool,
        nr: fn(&Change) -> Option<Nr>,
    ) -> HashSet<Place> {
        let own = self.wrote.record.own();
        let stood = self.moves.stands.map(Stands::source);
        own.filter(|(_, c)| keep(c))
            .filter_map(|(source, c)| {
                let stays = stood == Some(source);
                let nr = if stays { c.nr_before } else { nr(c) };
                Some(Place { source, nr: nr? })
            })
            .collect()
    }

    /// Where the cursor goes from the row `from` of the rows before: the
    /// first row below that is still there and not in `acted`; an undo or
    /// redo, or a delete with none below, takes the nearest above. A
    /// completion that leaves no row below stays on its task.
    fn beside(&self, acted: &HashSet<Place>, from: usize) -> Option<Place> {
        let (wrote, remap) = (self.wrote, &self.moves.remap);
        let left = |at| remap.track(at).is_some() && !acted.contains(&at);
        let up = wrote.step.rewound() || wrote.record.action == "del";
        let stay = wrote.touched.iter().find(|t| !up && t.was == self.cursor);
        let at = nearest(self.old, from, up, left).map(|at| remap.place(at));
        at.or_else(|| stay.map(|t| t.now))
    }
}

/// The nearest row of `old` that `left` accepts: the first below `from`,
/// else, when `up`, the first above it.
fn nearest(
    old: &[Place],
    from: usize,
    up: bool,
    left: impl Fn(Place) -> bool,
) -> Option<Place> {
    let mut below = old.iter().copied().skip(from + 1);
    below.find(|&at| left(at)).or_else(|| {
        let mut above = old.iter().copied().take(from).rev();
        above.find(|&at| left(at)).filter(|_| up)
    })
}

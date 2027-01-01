use std::{
    ops::Range,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use jiff::Timestamp;

use super::{
    FoundId,
    cycle::Looped,
    ids::{FIRST_LENGTH, Warned},
};
use crate::{
    config::Config,
    dates::{Clock, format_elapsed},
    discover::Found,
    errs::{self, LineRef, Name, Nr, Place, Ref, Source, StagedRow},
    fsio,
    lock::{self, Cancel, Mode, Want},
    todotxt::{BOM, File, Line, Tags},
};

/// Where a task stands in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Open and not underway.
    Todo,
    /// Open and underway: a `started:` token is present.
    Doing,
    /// Marked done, or any line of the done file.
    Done,
}

impl State {
    /// The state as written in output: `todo`, `doing` or `done`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Done => "done",
        }
    }
}

/// Who is working on a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// Nobody: the task is not underway.
    None,
    /// Underway without an `owner:`.
    Human,
    /// Underway with an `owner:`.
    Agent,
}

/// How the id of a task stands with the other lines that carry it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Twins {
    /// No other line has the id, or the task has none.
    #[default]
    None,
    /// This is the first of the lines with the id, and typing the id finds it
    /// (see [`super::ids::finds`]).
    Found(Next),
    /// This is the first of them, but another keeps the id from finding it.
    First(Next),
    /// A line before this one has the id.
    Later(Next),
}

/// The lines of one id in the file of a task, as a ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Next {
    /// The index of the next of them, the first after the last: the task
    /// itself when it is the only one there.
    pub(super) at: u32,
    /// The index of the first line of the other file with the id;
    /// `u32::MAX`, which names no task, when it holds none.
    pub(super) across: u32,
}

/// The position of a task in [`Snapshot::tasks`]. It is only meaningful
/// for the snapshot that gave it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskId {
    index: u32,
    serial: u32,
}

impl TaskId {
    /// A list holds fewer than `u32::MAX` tasks: an index past that names
    /// no task.
    pub(super) fn new(index: usize, serial: u32) -> Self {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        Self { index, serial }
    }

    /// The index into [`Snapshot::tasks`].
    pub const fn index(self) -> usize {
        self.index as usize
    }
}

/// The first and last index into [`Snapshot::tasks`] of the tasks that
/// satisfy a condition, none when `first` is past `last`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    first: u32,
    last: u32,
}

impl Span {
    /// No index.
    pub(super) const NONE: Self = Self {
        first: u32::MAX,
        last: 0,
    };

    /// Takes in the task at `at`, after every task taken in so far.
    pub(super) fn widen(&mut self, at: TaskId) {
        self.first = self.first.min(at.index);
        self.last = at.index;
    }
}

/// Tasks of one list: a bit per index into [`Snapshot::tasks`]. Nothing
/// is allocated before the first task goes in.
#[derive(Clone, Debug, Default)]
pub struct TaskSet(Vec<u64>);

impl TaskSet {
    /// The indexes of its tasks, in order.
    pub(super) fn indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(at, &word)| {
            std::iter::successors(Some(word), |w| Some(w & w.wrapping_sub(1)))
                .take_while(|&w| w != 0)
                .map(move |w| at * 64 + w.trailing_zeros() as usize)
        })
    }

    /// Whether no task was ever put in the set.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The tasks `has` says yes to, by what `all` holds for each, in the
    /// order of the list.
    pub(super) fn which<T>(all: &[T], has: impl Fn(&T) -> bool) -> Self {
        let word = |some: &[T]| {
            let bits = some.iter().rev().map(|one| u64::from(has(one)));
            bits.fold(0, |word, bit| word << 1 | bit)
        };
        Self(all.chunks(64).map(word).collect())
    }

    /// Whether `id` is in the set.
    #[inline]
    pub fn contains(&self, id: TaskId) -> bool {
        let (word, bit) = (id.index() / 64, id.index() % 64);
        self.0.get(word).is_some_and(|w| w >> bit & 1 == 1)
    }

    /// Puts `id` and `copy`, if any, in the set, of a list of `tasks`
    /// tasks: a move that went over that copy.
    pub(crate) fn pair(
        &mut self,
        id: TaskId,
        copy: Option<TaskId>,
        tasks: usize,
    ) {
        if let Some(copy) = copy {
            self.insert(id, tasks);
            self.insert(copy, tasks);
        }
    }

    /// Puts `id` in the set, of a list of `tasks` tasks, and says whether
    /// it was not in it yet. The first sizes the set for them all.
    pub fn insert(&mut self, id: TaskId, tasks: usize) -> bool {
        if id.index() / 64 >= self.0.len() {
            self.fit(tasks.max(id.index() + 1));
        }
        self.mark(id)
    }

    /// Makes room for the tasks of a list of `tasks`.
    pub(super) fn fit(&mut self, tasks: usize) {
        if self.0.len() * 64 < tasks {
            self.0.resize(tasks.div_ceil(64), 0);
        }
    }

    /// Takes every task out of the set, which keeps its room.
    pub(super) fn clear(&mut self) {
        self.0.fill(0);
    }

    /// Puts `id` in the set, which has room for it, and says whether it was
    /// not in it yet.
    #[inline]
    pub(super) fn mark(&mut self, id: TaskId) -> bool {
        let (word, bit) = (id.index() / 64, id.index() % 64);
        self.0.get_mut(word).is_some_and(|w| {
            let fresh = *w >> bit & 1 == 0;
            *w |= 1 << bit;
            fresh
        })
    }
}

/// The serial the next snapshot gets. Every snapshot of the process has
/// its own, so a task used on the wrong snapshot is caught in debug
/// builds.
pub(super) fn next_serial() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A non-blank line with the state derived from the whole list.
///
/// A task keeps no borrow of its line: [`Snapshot::line`] gives the
/// line back, and its tags come from the line. Its fields are read
/// through methods, so what it says always agrees with the list it came
/// from.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the flags are independent facts that readers filter on"
)]
pub struct Task {
    pub(super) nr: Nr,
    pub(super) source: Source,
    pub(super) state: State,
    pub(super) claim: Claim,
    /// Where its links sit in [`Snapshot`]'s store of every task's.
    pub(super) links: Linked,
    /// Where the places of its `dep:` ids found in neither file sit in
    /// [`Snapshot`]'s store of every task's.
    pub(super) dangling: Range<u32>,
    pub(super) cycle: bool,
    pub(super) later: bool,
    pub(crate) overdue: bool,
    pub(super) stale: bool,
    pub(super) twins: Twins,
    pub(super) key: TaskId,
    pub(super) id: Option<Range<u32>>,
    pub(super) started: Option<Timestamp>,
    pub(super) ended: Option<Timestamp>,
}

impl Task {
    /// The line number in its file.
    pub const fn nr(&self) -> Nr {
        self.nr
    }

    /// The file the task lives in.
    pub const fn source(&self) -> Source {
        self.source
    }

    /// The line of the task, as a write names it.
    pub(crate) fn line_ref(&self) -> LineRef {
        LineRef {
            source: self.source,
            index: self.nr.index(),
        }
    }

    /// How a reference names the task by its line: `12`, or `done:12`
    /// in the done file.
    pub fn handle(&self) -> String {
        self.source.numbered(self.nr)
    }

    /// Todo, doing or done.
    pub const fn state(&self) -> State {
        self.state
    }

    /// Who is working on it.
    pub const fn claim(&self) -> Claim {
        self.claim
    }

    /// How `show` and the detail panel word the claim: `finished by X`,
    /// `finished (by you)`, `claimed (by you)` or `claimed by X`. `owner`
    /// is the line's `owner:` value.
    pub fn claim_text(&self, owner: Option<&[u8]>) -> Option<Vec<u8>> {
        match (self.state == State::Done, self.claim, owner) {
            (true, _, Some(owner)) => Some([b"finished by ", owner].concat()),
            (true, Claim::Human, None) => Some(b"finished (by you)".to_vec()),
            (false, Claim::Human, _) => Some(b"claimed (by you)".to_vec()),
            (false, Claim::Agent, Some(owner)) => {
                Some([b"claimed by ", owner].concat())
            }
            _ => None,
        }
    }

    /// This task's position in [`Snapshot::tasks`], valid only for the
    /// snapshot that gave the task out.
    pub const fn task_id(&self) -> TaskId {
        self.key
    }

    /// Whether the task is not done.
    pub fn is_open(&self) -> bool {
        self.state != State::Done
    }

    /// Waiting on an open prerequisite or part of a cycle; a done task has
    /// neither.
    pub const fn blocked(&self) -> bool {
        self.cycle || self.links.blockers > 0
    }

    /// The state as a person reads it: `blocked` for a blocked task,
    /// whatever its state, else its state. The JSON keeps the state.
    pub fn state_word(&self) -> &'static str {
        if self.blocked() {
            "blocked"
        } else {
            self.state.as_str()
        }
    }

    /// Whether a `dep:` names an id found in neither file.
    pub(crate) const fn has_dangling(&self) -> bool {
        self.dangling.start < self.dangling.end
    }

    /// Whether another line of either file has the task's id.
    pub fn shares_id(&self) -> bool {
        self.twins != Twins::None
    }

    /// Whether another line of its own file has the task's id.
    pub(crate) fn id_beside(&self) -> bool {
        let next = self.ring().map(|next| next.at as usize);
        next.is_some_and(|at| at != self.key.index())
    }

    /// Whether a line of the other file has the task's id.
    pub(crate) fn id_across(&self) -> bool {
        self.ring().is_some_and(|next| next.across != u32::MAX)
    }

    /// The ring of the lines with the task's id, when others have it.
    pub(super) const fn ring(&self) -> Option<Next> {
        match self.twins {
            Twins::None => None,
            Twins::Found(next) | Twins::First(next) | Twins::Later(next) => {
                Some(next)
            }
        }
    }

    /// Whether typing the task's id, when it has one, finds it.
    pub fn found(&self) -> bool {
        matches!(self.twins, Twins::None | Twins::Found(_))
    }

    /// Whether no line before the task has its id, when it has one.
    pub(super) const fn leads(&self) -> bool {
        !matches!(self.twins, Twins::Later(_))
    }

    /// Part of a dependency cycle.
    pub const fn cycle(&self) -> bool {
        self.cycle
    }

    /// The `t:` value as `show` and the detail panel print it, with the
    /// mark of a task that starts later.
    pub fn threshold_text(&self, threshold: &str) -> String {
        if self.later {
            format!("{threshold} (later)")
        } else {
            threshold.to_owned()
        }
    }

    /// The `started:` instant in the clock's zone, as `2026-10-01 09:30`,
    /// and for a task that is underway the time it has taken so far, in
    /// parentheses, with `, stale` inside them when `mark_stale` is set
    /// and the task is.
    pub fn started_text(
        &self,
        clock: &Clock,
        mark_stale: bool,
    ) -> Option<String> {
        let when = local_text(self.started?, clock);
        let stale = if mark_stale && self.stale {
            ", stale"
        } else {
            ""
        };
        Some(match self.elapsed(clock.now()) {
            Some(duration) if self.state == State::Doing => {
                format!("{when} ({}{stale})", format_elapsed(duration))
            }
            _ => when,
        })
    }

    /// The `ended:` instant in the clock's zone, as `2026-10-01 09:30`,
    /// and for a done task with a `started:` the time it took, in
    /// parentheses.
    pub fn ended_text(&self, clock: &Clock) -> Option<String> {
        let when = local_text(self.ended?, clock);
        Some(match self.elapsed(clock.now()) {
            Some(duration) if self.state == State::Done => {
                format!("{when} ({})", format_elapsed(duration))
            }
            _ => when,
        })
    }

    /// Has a valid `t:` after today, whatever its state.
    pub const fn later(&self) -> bool {
        self.later
    }

    /// Open, claimed by an agent for more than the stale limit.
    pub const fn stale(&self) -> bool {
        self.stale
    }

    /// The instant of the first `started:` token, when it is valid.
    pub const fn started(&self) -> Option<Timestamp> {
        self.started
    }

    /// The instant of the first `ended:` token, when it is valid.
    pub const fn ended(&self) -> Option<Timestamp> {
        self.ended
    }

    /// The time a task with a valid `started:` has been underway (now
    /// minus it) or, when done, took (`ended:` minus it); `None` for any
    /// other task. A later `started:` than the end gives zero.
    pub fn elapsed(&self, now: Timestamp) -> Option<Duration> {
        let end = match self.state {
            State::Doing => now,
            State::Done => self.ended?,
            State::Todo => return None,
        };
        let since = end.duration_since(self.started?);
        Some(Duration::try_from(since).unwrap_or(Duration::ZERO))
    }
}

/// `at` in the clock's zone, as `2026-10-01 09:30`.
fn local_text(at: Timestamp, clock: &Clock) -> String {
    at.to_zoned(clock.zone().clone())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

/// What [`Snapshot::build`] needs besides the files.
#[derive(Clone, Debug)]
pub struct Params {
    /// The reading of time for `later`, `overdue` and `stale`.
    pub clock: Clock,
    /// How long an agent may hold a claim before it is stale.
    pub stale_after: Duration,
}

impl Params {
    /// The parameters for reading time from `clock` with the claim
    /// timeout of `config`.
    #[must_use]
    pub fn new(clock: Clock, config: &Config) -> Self {
        Self {
            clock,
            stale_after: config.claim_stale_after,
        }
    }
}

/// Where a task's links sit in the store of every task's: its
/// prerequisites, the open ones first, which are its blockers when it is
/// open; a done task has none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Linked {
    pub(super) start: u32,
    pub(super) waits: u32,
    pub(super) blockers: u32,
}

impl Linked {
    /// The prerequisites of the task, in `links`, the store.
    fn waits(self, links: &[TaskId]) -> &[TaskId] {
        let start = index(self.start);
        let all = start..start + index(self.waits);
        links.get(all).unwrap_or_default()
    }
}

/// A `dep:` id found in neither file.
#[derive(Clone, Debug)]
pub(super) struct Vain {
    /// Where it is on its line.
    pub(super) at: Range<u32>,
    /// The id itself, when it is as long as the first id drawn for a line.
    pub(super) name: Option<[u8; FIRST_LENGTH]>,
}

/// Lines of both files ([`Snapshot::near`]), and how many of them, the
/// first, are of the todo file.
pub type Near = (Vec<Arc<[u8]>>, usize);

/// Both files as read at one moment, with derived state.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub(super) serial: u32,
    pub(super) found: Found,
    /// Before the files, so that it is dropped before them: to give back a
    /// block this large, the allocator goes over every small one given back
    /// before it.
    pub(super) tasks: Vec<Task>,
    pub(super) todo: File,
    pub(super) done: File,
    /// Every task's links, each task's in one run (see [`Linked`]).
    pub(super) links: Vec<TaskId>,
    /// Every `dep:` id found in neither file, each task's in one run.
    pub(super) dangling: Vec<Vain>,
    pub(super) todo_tasks: u32,
    /// The open tasks an agent claims.
    pub(super) agents: Span,
    pub(super) by_id: Vec<usize>,
    /// The values of second and later `id:` tags on a line, sorted.
    pub(super) extra_ids: Box<[Vec<u8>]>,
    pub(super) warned: Box<[Warned]>,
    /// The tasks on a cycle, by place.
    pub(super) looped: Box<[Looped]>,
}

/// [`Snapshot::meets`] from the tasks of `queue`. A write pays for this loop
/// by the task and the link: the slices are lent to it, for their pointers
/// not to be read again at each link, and it is not inlined. A link is held
/// against `goal` only where it leads to a task with no mark in `seen`, so
/// `goal` never gets one.
#[inline(never)]
fn walk(
    (tasks, links): (&[Task], &[TaskId]),
    mut queue: Vec<u32>,
    seen: &mut [u64],
    (goal, by): (u32, impl Fn(&Task) -> bool),
) -> bool {
    let mut at = 0;
    while let Some(from) = queue.get(at).and_then(|&t| tasks.get(index(t))) {
        at += 1;
        let mut found = false;
        for to in from.links.waits(links) {
            let Some(word) = seen.get_mut(to.index() / 64) else {
                continue;
            };
            let marked = *word | 1 << (to.index() % 64);
            if *word == marked {
                continue;
            }
            if to.index == goal {
                found = true;
                continue;
            }
            *word = marked;
            queue.push(to.index);
            #[cfg(test)]
            super::cycle::REACHED.with(|n| n.set(n.get() + 1));
        }
        if found && by(from) {
            return true;
        }
    }
    false
}

/// A position in a store of the snapshot, kept as `u32` in a task.
fn index(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// The line `line` falls back to; no task of a snapshot points at it.
fn blank() -> &'static Line {
    static BLANK: OnceLock<Line> = OnceLock::new();
    BLANK.get_or_init(|| Line::parse([]))
}

/// The file at `path`, read again; `None` when it holds the bytes of `was`.
fn read_new(path: &Path, was: &File) -> errs::Result<Option<File>> {
    let data = fsio::read(path)?.data;
    let lines = was.lines.iter().map(|l| (l.raw(), l.eol.as_bytes()));
    let same = fsio::reads_as(&data, if was.bom { &BOM } else { &[] }, lines);
    Ok((!same).then(|| File::parse(&data)))
}

impl Snapshot {
    /// Reads both files again, as [`super::load()`] does; `None` when
    /// they hold the bytes this snapshot has of them.
    pub fn read_again(
        &self,
        timeout: Duration,
        cancel: &Cancel,
        params: &Params,
    ) -> errs::Result<Option<Self>> {
        let Found { todo, done, .. } = &self.found;
        let wants = [todo, done].map(|file| Want {
            file: file.clone(),
            mode: Mode::Shared,
        });
        let mut held = lock::acquire(&wants, timeout, cancel)?;
        let todo = read_new(todo, &self.todo);
        let done = read_new(done, &self.done);
        held.release()?;
        let (todo, done) = match (todo?, done?) {
            (None, None) => return Ok(None),
            read => read,
        };
        let todo = todo.unwrap_or_else(|| self.todo.clone());
        let done = done.unwrap_or_else(|| self.done.clone());
        Ok(Some(Self::build(self.found.clone(), todo, done, params)))
    }

    /// The number that tells this snapshot from every other one of the
    /// process.
    pub const fn serial(&self) -> u32 {
        self.serial
    }

    /// The files the snapshot was read from.
    pub const fn found(&self) -> &Found {
        &self.found
    }

    /// The todo file.
    pub const fn todo(&self) -> &File {
        &self.todo
    }

    /// The done file.
    pub const fn done(&self) -> &File {
        &self.done
    }

    /// The tasks of the todo file in file order, then those of the done
    /// file.
    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    /// The lines of both files that may be one of `texts`: all that are, and
    /// few others. To look for each in a set costs a hash of all its text.
    #[must_use]
    pub fn near(&self, texts: &[&[u8]]) -> Near {
        let bits = (texts.len() * 32).next_power_of_two().max(64);
        let mut seen = vec![0_u64; bits / 64];
        let place = |raw: &[u8]| {
            let at = index(sketch(raw)) & (bits - 1);
            (at / 64, 1_u64 << (at % 64))
        };
        for (at, bit) in texts.iter().map(|raw| place(raw)) {
            seen[at] |= bit;
        }
        let of = |file: &File| {
            let lines = file.lines.iter().filter(|line| {
                let (at, bit) = place(line.raw());
                seen[at] & bit != 0
            });
            lines.map(Line::shared).collect::<Vec<_>>()
        };
        let mut all = of(&self.todo);
        let todo = all.len();
        all.append(&mut of(&self.done));
        (all, todo)
    }

    /// Takes the snapshot apart, so a rebuild can reuse the files.
    pub fn into_files(self) -> (Found, File, File) {
        (self.found, self.todo, self.done)
    }

    /// The task behind `id`.
    pub fn task(&self, id: TaskId) -> Option<&Task> {
        self.check(id);
        self.tasks.get(id.index())
    }

    /// The tasks `these` of this list as a set.
    pub(crate) fn set_of(&self, these: &[TaskId]) -> TaskSet {
        let mut set = TaskSet::default();
        for &task in these {
            set.insert(task, self.tasks.len());
        }
        set
    }

    /// Whether a walk from `starts` meets a link to `goal`, not in `seen`, of
    /// a task `by` says yes to. It only marks what it reaches, in `seen`, and
    /// goes on from no task marked there. `goal` it leaves unmarked.
    pub(crate) fn meets(
        &self,
        seen: &mut TaskSet,
        starts: &[TaskId],
        (goal, by): (TaskId, impl Fn(&Task) -> bool),
    ) -> bool {
        debug_assert!(!seen.contains(goal), "the goal is marked");
        seen.fit(self.tasks.len());
        let mut queue = Vec::with_capacity(starts.len().max(8));
        let starts = starts.iter().filter(|&&t| t == goal || seen.mark(t));
        queue.extend(starts.map(|start| start.index));
        walk(
            (&self.tasks, &self.links),
            queue,
            &mut seen.0,
            (goal.index, by),
        )
    }

    /// Whether `task` waits for `to`, at any depth, done tasks on the way
    /// counted.
    pub(crate) fn leads_to(&self, task: &Task, to: TaskId) -> bool {
        let (seen, from) = (&mut TaskSet::default(), [task.task_id()]);
        self.meets(seen, &from, (to, |_| true))
    }

    /// The tasks of `set`, in the order of the list.
    pub(crate) fn tasks_in(
        &self,
        set: &TaskSet,
    ) -> impl Iterator<Item = &Task> {
        set.indexes().filter_map(|at| self.tasks.get(at))
    }

    /// The tasks `task` waits for, in order; an id that names no task is
    /// skipped.
    pub fn blockers_of<'a>(
        &'a self,
        task: &'a Task,
    ) -> impl Iterator<Item = &'a Task> {
        self.blockers(task).iter().filter_map(|&id| self.task(id))
    }

    /// The open prerequisites of `task`, once each, in the order of the
    /// `dep:` tokens. Empty for a done task.
    pub fn blockers(&self, task: &Task) -> &[TaskId] {
        let Linked {
            start, blockers, ..
        } = task.links;
        let from = index(start);
        self.links
            .get(from..from + index(blockers))
            .unwrap_or_default()
    }

    /// The first of [`Snapshot::waits`] of `task`, which waits: its
    /// blocker, when it has one.
    pub(crate) fn first_wait(&self, task: &Task) -> Option<TaskId> {
        self.links.get(index(task.links.start)).copied()
    }

    /// The prerequisites of `task`, the open ones first, then the done
    /// ones, each in the order of the `dep:` tokens.
    pub(crate) fn waits(&self, task: &Task) -> &[TaskId] {
        task.links.waits(&self.links)
    }

    /// Whether a line of either file names an id in a `dep:`.
    #[must_use]
    pub fn any_waits(&self) -> bool {
        !self.links.is_empty() || !self.dangling.is_empty()
    }

    /// Whether any task waits for another.
    pub(crate) const fn has_links(&self) -> bool {
        !self.links.is_empty()
    }

    /// Whether `task` waits for a task outside `chosen`: it is in a
    /// cycle, or has a prerequisite that `chosen` does not hold.
    pub fn waits_outside(
        &self,
        task: &Task,
        chosen: impl Fn(TaskId) -> bool,
    ) -> bool {
        task.cycle || self.blockers(task).iter().any(|b| !chosen(*b))
    }

    /// The task on line `nr` of `source`; `None` for a blank or missing
    /// line.
    pub fn at(&self, source: Source, nr: Nr) -> Option<&Task> {
        let tasks = self.in_source(source);
        // Each task before it has a line, so it is at most at its line's
        // place, and there in a file without blank lines.
        let fits = tasks.get(nr.index()).filter(|t| t.nr == nr);
        let before = tasks.get(..nr.index()).unwrap_or(tasks);
        let at = || before.binary_search_by_key(&nr, |i| i.nr).ok();
        fits.or_else(|| tasks.get(at()?))
    }

    /// The tasks of one file, in file order.
    pub fn in_source(&self, source: Source) -> &[Task] {
        let (todo, done) = self
            .tasks
            .split_at_checked(index(self.todo_tasks))
            .unwrap_or((&self.tasks, &[]));
        source.pick(todo, done)
    }

    /// The tasks of the todo file from the first open one an agent claims
    /// to the last: those between may be any task. Empty when no agent
    /// claims an open task (no line of the done file is open).
    pub fn agents_in(&self) -> &[Task] {
        let lo = index(self.agents.first);
        let hi = index(self.agents.last).saturating_add(1);
        self.tasks.get(lo..hi).unwrap_or_default()
    }

    /// The file of `source`.
    pub fn file(&self, source: Source) -> &File {
        source.pick(&self.todo, &self.done)
    }

    /// The line of `task`, which must come from this snapshot.
    pub fn line(&self, task: &Task) -> &Line {
        self.check(task.key);
        self.file(task.source)
            .line(task.nr)
            .unwrap_or_else(|| blank())
    }

    /// Whether `task` is won't do: in the done state, with `wontdo:true`.
    pub fn is_wontdo(&self, task: &Task) -> bool {
        task.state == State::Done && self.line(task).has_wontdo()
    }

    /// The reference to `task` that errors carry: its place, and its `id:`
    /// when typing it finds the task.
    pub fn ref_of(&self, task: &Task) -> Ref {
        Ref {
            nr: task.nr,
            source: task.source,
            id: self.found_id(task).map(FoundId::text),
        }
    }

    /// `task` as a message about the list read names it, for the command
    /// line as `typed`.
    pub fn name(&self, task: &Task, typed: String) -> Name {
        let place = Some(Place::Read(task.nr));
        let mut name =
            Name::new(typed, task.source, place).by_found(self.found_id(task));
        name.row = StagedRow::Row(task.line_ref());
        name
    }

    /// The typed tags of `task`'s line.
    pub(crate) fn tags(&self, task: &Task) -> Tags<'_> {
        self.line(task).tags()
    }

    /// The `dep:` ids of `task` that are found in neither file.
    pub fn dangling<'a>(
        &'a self,
        task: &'a Task,
    ) -> impl Iterator<Item = &'a [u8]> {
        let raw = self.line(task).raw();
        let places = self.vain(task).iter().map(|vain| &vain.at);
        places.filter_map(|r| raw.get(index(r.start)..index(r.end)))
    }

    /// The ids of [`Self::dangling`] as the list build kept them: no line is
    /// read.
    #[inline]
    pub(super) fn vain(&self, task: &Task) -> &[Vain] {
        let places = index(task.dangling.start)..index(task.dangling.end);
        self.dangling.get(places).unwrap_or_default()
    }

    /// Whether a `dep:` of any line names an id found in neither file.
    pub(crate) const fn names_in_vain(&self) -> bool {
        !self.dangling.is_empty()
    }

    /// Catches an id that belongs to another snapshot.
    pub(super) fn check(&self, id: TaskId) {
        debug_assert_eq!(id.serial, self.serial, "task of another snapshot");
    }

    /// The id of the task at `index`, which must be in range.
    #[cfg(test)]
    pub(super) fn id_for(&self, index: usize) -> TaskId {
        TaskId::new(index, self.serial)
    }
}

/// A number the same for the same text, by its length and the bytes at its
/// start, middle and end: it tells most lines apart, and no answer goes by
/// it alone.
fn sketch(raw: &[u8]) -> u32 {
    let n = raw.len();
    let at = |i: usize| {
        let eight = raw.get(i..).and_then(|r| r.first_chunk::<8>());
        eight.map_or(0, |b| u64::from_le_bytes(*b))
    };
    let mid = at(n / 2).rotate_left(21);
    let end = at(n.saturating_sub(8)).rotate_left(42);
    let sum =
        (n as u64 ^ at(0) ^ mid ^ end).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (sum >> 32) as u32
}

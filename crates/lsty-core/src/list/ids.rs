//! The id index: task indices sorted by id, then by position, so one id's
//! tasks are a contiguous run in file order.

use std::{io::Write as _, ops::Range, path::Path};

use super::{
    reach::{DRAW, Found, Reach},
    snapshot::{Next, Snapshot, Task, Twins, Vain},
};
use crate::{
    errs::{
        Clause, Code, Error, Field, FoundId, Guard, Hint, Id, Msg, Name, Nr,
        Ref, Refusal, Result, Shown, Source, lossy,
    },
    fsio,
    todotxt::{ID_ALPHABET, Line},
    visible::write_seen,
};

impl Name {
    /// The name by `id`, one that finds its task.
    pub(crate) fn by_found(mut self, id: Option<FoundId>) -> Self {
        self.id = id;
        self
    }
}

/// An id several lines carry, which a warning is about: the first task
/// that carries it, whose `id:` it is, and how many lines of each file do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Warned {
    first: usize,
    held: [usize; 2],
}

/// The indices of the tasks that have an id, sorted by id, then index.
pub(super) fn sorted(ids: &[&[u8]]) -> Vec<usize> {
    let mut order: Vec<usize> = ids
        .iter()
        .enumerate()
        .filter(|(_, id)| !id.is_empty())
        .map(|(i, _)| i)
        .collect();
    order.sort_unstable_by_key(|&i| (ids[i], i));
    order
}

/// Where the run of `id` starts in `order`, or would. Most ids differ from
/// it at the first byte, so that is compared before the rest.
fn start<'k>(
    order: &[usize],
    id: &[u8],
    key: impl Fn(usize) -> &'k [u8],
) -> usize {
    let before = |have: &[u8]| match (have.first(), id.first()) {
        (Some(a), Some(b)) if a != b => a < b,
        _ => have < id,
    };
    order.partition_point(|&i| before(key(i)))
}

/// The first of the tasks of `order` that carry `id`: a `dep:` and typing
/// the id look at it.
pub(super) fn first<'k>(
    order: &[usize],
    id: &[u8],
    key: impl Fn(usize) -> &'k [u8],
) -> Option<usize> {
    let at = *order.get(start(order, id, &key))?;
    (key(at) == id).then_some(at)
}

/// The run of `order` whose tasks carry `id`, in file order.
fn run<'o, 'k>(
    order: &'o [usize],
    id: &[u8],
    key: impl Fn(usize) -> &'k [u8],
) -> &'o [usize] {
    let lo = start(order, id, &key);
    let from = order.get(lo..).unwrap_or_default();
    // The end is found by doubling a step while it stays in the run, so a
    // long run costs as many looks as its length has bits.
    let mut end = 1;
    while from.get(end).is_some_and(|&i| key(i) == id) {
        end *= 2;
    }
    let start = end / 2;
    let tail = from.get(start..end.min(from.len())).unwrap_or_default();
    let len = start + tail.partition_point(|&i| key(i) == id);
    from.get(..len).unwrap_or_default()
}

/// The ids several of `tasks` carry, sorted by id. Marks the task each id
/// finds, and each that shares its id.
pub(super) fn groups<'a>(
    order: &[usize],
    todo_tasks: usize,
    key: impl Fn(usize) -> &'a [u8],
    tasks: &mut [Task],
) -> Vec<Warned> {
    let source = |i| {
        if i < todo_tasks {
            Source::Todo
        } else {
            Source::Done
        }
    };
    let mut list = Vec::new();
    for run in order.chunk_by(|&a, &b| key(a) == key(b)) {
        let Some(&first) = run.first().filter(|_| run.len() > 1) else {
            continue;
        };
        let todo = run.partition_point(|&i| i < todo_tasks);
        mark(tasks, (run, todo), finds(first, run, source));
        list.push(Warned {
            first,
            held: [todo, run.len() - todo],
        });
    }
    list
}

/// Marks the tasks of `run`, which share an id: the first `Found` when
/// the id `found` it, else `First`, every other `Later`.
fn mark(tasks: &mut [Task], (run, todo): (&[usize], usize), found: bool) {
    let (in_todo, in_done) = run.split_at(todo);
    let at = |i: Option<&usize>| {
        i.and_then(|&i| u32::try_from(i).ok()).unwrap_or(u32::MAX)
    };
    for (lines, other) in [(in_todo, in_done), (in_done, in_todo)] {
        let across = at(other.first());
        let after = lines.iter().cycle().skip(1);
        for (&i, next) in lines.iter().zip(after) {
            let Some(task) = tasks.get_mut(i) else {
                continue;
            };
            let at = at(Some(next));
            let next = Next { at, across };
            task.twins = match (run.first() == Some(&i), found) {
                (true, true) => Twins::Found(next),
                (true, false) => Twins::First(next),
                (false, _) => Twins::Later(next),
            };
        }
    }
}

/// The warnings about the ids `warned`, each once, the id of each read by
/// `key`: first those in both files, then those repeated within a file,
/// each in order of first appearance. Each is made as it is taken.
pub(super) fn warnings<'k>(
    mut warned: Vec<&'k Warned>,
    key: impl Fn(usize) -> &'k [u8] + Copy + 'k,
    names: [&Path; 2],
) -> impl Iterator<Item = Msg> + 'k {
    warned.sort_unstable_by_key(|w| w.first);
    warned.dedup_by_key(|w| w.first);
    let files = [Source::Todo, Source::Done]
        .map(|source| fsio::file(source, names[source.pick(0, 1)]));
    let [todo, done] = files.clone();
    let both = warned.clone().into_iter();
    let both = both
        .filter(|w| w.held.iter().all(|&n| n > 0))
        .map(move |w| {
            Clause::IdInBoth(lossy(key(w.first)), todo.clone(), done.clone())
        });
    let within = warned.into_iter().flat_map(|w| [0, 1].map(|f| (w, f)));
    let within = within.filter(|(w, f)| w.held[*f] >= 2).map(move |(w, f)| {
        let id = lossy(key(w.first));
        Clause::IdOnLinesOf(id, w.held[f], files[f].clone())
    });
    both.chain(within).map(Msg::from)
}

impl Snapshot {
    /// The indices of the tasks that carry `id`, in file order.
    pub(crate) fn with_id(&self, id: &[u8]) -> &[usize] {
        run(&self.by_id, id, |i| self.id_at(i))
    }

    /// The indices of the tasks that carry `id` in each file, in file order.
    pub(crate) fn sharers(&self, id: &[u8]) -> (&[usize], &[usize]) {
        let run = self.with_id(id);
        run.split_at(run.partition_point(|&i| {
            self.tasks
                .get(i)
                .is_some_and(|t| t.source() == Source::Todo)
        }))
    }

    /// Where [`Self::run_at`] finds the tasks of each id several lines
    /// carry, those of the todo file first, no id read.
    pub(crate) fn shared_runs(
        &self,
    ) -> impl Iterator<Item = [Range<usize>; 2]> {
        let mut from = 0;
        self.warned.iter().filter_map(move |w| {
            let mut rest = self.by_id.get(from..)?.iter();
            let start = from + rest.position(|&i| i == w.first)?;
            let done = start + w.held[0];
            from = done + w.held[1];
            Some([start..done, done..from])
        })
    }

    /// The indices of the tasks at one of [`Self::shared_runs`], in file
    /// order.
    pub(crate) fn run_at(&self, at: Range<usize>) -> &[usize] {
        self.by_id.get(at).unwrap_or_default()
    }

    /// The first task that carries `id`, and how many lines of each file
    /// do, the todo file's first.
    pub(crate) fn id_run(&self, id: &[u8]) -> Option<(usize, [usize; 2])> {
        let (todo, done) = self.sharers(id);
        let first = *todo.first().or_else(|| done.first())?;
        Some((first, [todo.len(), done.len()]))
    }

    /// The id several lines carry that is `id`, each entry compared a look.
    fn warned(&self, id: &[u8]) -> Option<&Warned> {
        let at = self
            .warned
            .binary_search_by(|w| self.id_at(w.first).cmp(id));
        self.warned.get(at.ok()?)
    }

    /// Whether a line of `source` carries `id`, an id several lines carry.
    pub(crate) fn shared_in(&self, id: &[u8], source: Source) -> bool {
        self.warned(id)
            .is_some_and(|w| w.held[source.pick(0, 1)] > 0)
    }

    /// The lines of the file of `task` that carry `id` and that `leaves`,
    /// true of `task`, does not take out of it: while there is one, `task`
    /// cannot leave that file.
    pub(crate) fn staying(
        &self,
        task: &Task,
        id: &[u8],
        leaves: impl Fn(&Task) -> bool,
    ) -> impl Iterator<Item = &Task> {
        let (todo, done) = self.sharers(id);
        let beside = task.source().pick(todo, done).iter();
        beside
            .filter_map(|&i| Some(self.sharer(i)?.0))
            .filter(move |twin| !leaves(twin))
    }

    /// The next line of the file of `task` with its id, the first after the
    /// last: `task` itself when no other there has it.
    #[inline]
    pub(crate) fn next_twin(&self, task: &Task) -> Option<&Task> {
        self.tasks.get(task.ring()?.at as usize)
    }

    /// The lines with the id of `task`, which shares it, of the file of
    /// `task` or, `across`, of the other one.
    pub(crate) fn ring<'s>(
        &'s self,
        task: &Task,
        across: bool,
    ) -> impl Iterator<Item = &'s Task> + Clone + use<'s> {
        let from = task
            .ring()
            .map(|next| if across { next.across } else { next.at });
        let first = from.and_then(|at| self.tasks.get(at as usize));
        std::iter::successors(first, move |last| {
            let next = last.ring()?.at;
            self.tasks.get(next as usize).filter(|_| Some(next) != from)
        })
        .inspect(|_| looked())
    }

    /// The warnings about the ids that `tasks` carry, in warning order.
    pub fn warnings_for<'a>(
        &self,
        tasks: impl IntoIterator<Item = &'a Task>,
    ) -> impl Iterator<Item = Msg> {
        let shared = tasks.into_iter().filter(|t| t.shares_id());
        let ids = shared.filter_map(|t| self.id_of(t));
        let warned: Vec<_> = ids.filter_map(|id| self.warned(id)).collect();
        let key = |i| self.id_at(i);
        let names = [&*self.found.todo, &*self.found.done];
        // No warning costs nothing: the files are named only for one.
        let said = (!warned.is_empty()).then(|| warnings(warned, key, names));
        said.into_iter().flatten()
    }

    /// Ids found in both files or on several lines of one.
    #[cfg(test)]
    pub(super) fn warnings(&self) -> impl Iterator<Item = String> {
        let warned = self.warned.iter().collect();
        let key = |i| self.id_at(i);
        let said = warnings(warned, key, [&self.found.todo, &self.found.done]);
        said.map(|m| m.text())
    }

    /// Whether a line of either file carries `id`, as its first `id:`
    /// tag or as a later one.
    pub fn id_in_use(&self, id: &[u8]) -> bool {
        self.first_with(id).is_some()
            || self
                .extra_ids
                .binary_search_by(|e| e.as_slice().cmp(id))
                .is_ok()
    }

    /// Every task that carries `id`, in file order, the todo file first.
    pub fn tasks_with_id<'a>(
        &'a self,
        id: &[u8],
    ) -> impl DoubleEndedIterator<Item = &'a Task>
    + ExactSizeIterator
    + Clone
    + use<'a> {
        let found = self.with_id(id);
        found.iter().map(|&i| {
            looked();
            &self.tasks[i]
        })
    }

    /// The task at an index of [`Snapshot::sharers`], and its line.
    pub(crate) fn sharer(&self, index: usize) -> Option<(&Task, &Line)> {
        looked();
        let task = self.tasks.get(index)?;
        Some((task, self.line(task)))
    }

    /// Whether `task` has an id lsty may write that does not find it (see
    /// `finds`). Such an id names no single task, so `lsty id` may give
    /// the line a new one.
    pub fn twinned(&self, task: &Task) -> bool {
        !task.found() && self.id_of(task).is_some_and(Id::is_valid)
    }

    /// The `ambiguous` error of the id of `task` when other lines share it
    /// (see `twinned`), its hint giving `task` a new id.
    pub fn twins_error(&self, task: &Task) -> Option<Error> {
        let id = self.id_of(task).filter(|_| self.twinned(task))?;
        let others = self.tasks_with_id(id).filter(|t| *t != task);
        let mut refs = vec![self.ref_of(task)];
        let mut also = Vec::new();
        for t in others {
            refs.push(self.ref_of(t));
            also.push(self.name(t, t.handle()));
        }
        let text = lossy(id);
        let said = Clause::Twins(text.clone(), refs.len(), also);
        Some(twin_error(
            self,
            Error::new(Code::Ambiguous, said),
            text,
            refs,
        ))
    }

    /// The `id:` of `task` when typing it finds that very task: lsty may
    /// write it, and no other line shares it (see `finds`).
    pub fn found_id(&self, task: &Task) -> Option<FoundId> {
        self.found_text(task).and_then(Id::new).map(FoundId::new)
    }

    /// The text of `found_id`, without making one: to show or test.
    pub fn found_text(&self, task: &Task) -> Option<&[u8]> {
        self.id_of(task)
            .filter(|&id| task.found() && Id::is_valid(id))
    }

    /// The text of the `id:` on the line of `task`, to show or compare: not
    /// a task's id, which `found_id` is.
    pub fn id_text(&self, task: &Task) -> Option<&[u8]> {
        self.id_of(task)
    }

    /// The `id:` of `task`, if it has one.
    fn id_of(&self, task: &Task) -> Option<&[u8]> {
        self.check(task.key);
        let id = task.id.clone()?;
        looked();
        self.line(task)
            .raw()
            .get(id.start as usize..id.end as usize)
    }

    fn id_at(&self, index: usize) -> &[u8] {
        let task = self.tasks.get(index);
        task.and_then(|task| self.id_of(task)).unwrap_or_default()
    }

    /// The first task that carries `id`, the todo file's first: the one a
    /// `dep:` on `id` waits for. Found without the end of its run, as an
    /// undo asks for each clause of its step.
    pub fn first_with(&self, id: &[u8]) -> Option<&Task> {
        self.tasks.get(first(&self.by_id, id, |i| self.id_at(i))?)
    }

    /// Whether typing `id` finds the line `at`: `None` when no line holds
    /// `id`.
    fn finds(&self, id: &FoundId, at: Option<(Source, Nr)>) -> Option<bool> {
        let first = self.first_with(id.bytes())?;
        Some(first.found() && Some((first.source(), first.nr())) == at)
    }

    /// The task that carries `id`, as typing it finds it (see `finds`):
    /// the todo file's line, else the done file's. An id on several lines
    /// of that file is `ambiguous`; an id on no line is `no_task`.
    pub fn by_id(&self, id: impl AsRef<[u8]>) -> Result<&Task> {
        let id = id.as_ref();
        match self.first_with(id) {
            None => Err(no_task(id)),
            Some(task) if task.found() => Ok(task),
            Some(first) => Err(self.ambiguous(id, first)),
        }
    }

    /// How a message names the task at `nr` of `source` no row shows: by the
    /// id that found it, when `by_id` finds this very task here too, or none
    /// (a removed task), else by its line, `line 3` for a todo line and
    /// `done:3` for the done file's; none without a line.
    pub fn unplaced(
        &self,
        source: Source,
        nr: Option<Nr>,
        id: Option<&FoundId>,
    ) -> Option<Shown> {
        let at = nr.map(|n| (source, n));
        let named = id.filter(|id| self.finds(id, at) != Some(false));
        let line = nr.map(|nr| Shown::unrowed(source, nr));
        named.map(|id| Shown::Id(id.to_string())).or(line)
    }

    /// How a message names `task` of this list, no row showing it: as
    /// `unplaced` does, without asking again whether the id finds it, which
    /// `found_id` has answered for this very list.
    pub fn unrowed(&self, task: &Task) -> Shown {
        self.found_id(task).map_or_else(
            || Shown::unrowed(task.source(), task.nr()),
            |id| Shown::Id(id.to_string()),
        )
    }

    /// The `ambiguous` error for `id`, naming its lines in the file of
    /// `first`, the first of them.
    fn ambiguous(&self, id: &[u8], first: &Task) -> Error {
        let own = first.task_id();
        let others = self.ring(first, false).filter(|t| t.task_id() != own);
        let lines = std::iter::once(first).chain(others);
        ambiguous(self, id, lines.map(|t| self.ref_of(t)).collect())
    }
}

/// Whether typing the id that the lines `held` carry finds `own`, one of
/// them or a line about to take it: no other line of its file has the id,
/// nor of the todo file, where an id is looked for first. `held` is in file
/// order, the todo file's first, so the first line besides `own` settles
/// it. The one rule of which line an id finds.
pub(super) fn finds<T: Copy + PartialEq>(
    own: T,
    held: &[T],
    source: impl Fn(T) -> Source,
) -> bool {
    let other = held.iter().find(|&&t| t != own);
    !other.is_some_and(|&t| twin_of(own, &source)(&t))
}

/// `finds` by counts: whether the id finds `own`, a line of `source`,
/// when `others` is how many other lines of each file carry it, the todo
/// file's first.
pub const fn finds_among(source: Source, others: [usize; 2]) -> bool {
    others[0] == 0 && (matches!(source, Source::Todo) || others[1] == 0)
}

/// Whether a line is a twin of `own`, one that keeps the id from finding
/// it (see `finds`).
pub(crate) fn twin_of<T: Copy + PartialEq>(
    own: T,
    source: impl Fn(T) -> Source,
) -> impl Fn(&T) -> bool {
    let here = source(own);
    move |&t| t != own && (source(t) == here || source(t) == Source::Todo)
}

#[cfg(test)]
thread_local! {
    /// How many lines were looked at for an id, so that a test can hold
    /// each question about an id to a cost that does not grow with it.
    pub(crate) static LOOKED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Counts one line looked at for an id (`LOOKED`).
pub(crate) fn looked() {
    #[cfg(test)]
    LOOKED.with(|n| n.set(n.get() + 1));
}

/// The length of the first id drawn.
pub(super) const FIRST_LENGTH: usize = 4;
/// How many clashes one length takes before the length grows.
const CLASHES_PER_LENGTH: usize = 16;

/// The ids drawn from `seed`, one after the other, of the length asked
/// for: the same in every build and whenever they are drawn again, so that
/// a retry draws what the write it repeats drew.
pub(crate) fn seeded(seed: &[u8]) -> impl FnMut(usize) -> String {
    let mut pick = picked(seed);
    move |length| (0..length).map(|_| char::from(pick())).collect()
}

/// The characters of the ids [`seeded`] draws, one after the other: the
/// seed's FNV-1a hash starts a splitmix64 stream, each step of which picks
/// a character by its top five bits.
fn picked(seed: &[u8]) -> impl FnMut() -> u8 {
    let mut state = seed.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let top = (z ^ (z >> 31)).to_be_bytes()[0] >> 3;
        ID_ALPHABET[usize::from(top)]
    }
}

impl Snapshot {
    /// The first id `next` gives, asked for the length, that no line
    /// carries and `free` takes. After 16 clashes at one length the length
    /// grows by one.
    ///
    /// # Errors
    ///
    /// `io` when `next` fails.
    pub(crate) fn free_id<T: AsRef<[u8]>>(
        &self,
        mut next: impl FnMut(usize) -> Result<T>,
        mut free: impl FnMut(&[u8]) -> bool,
    ) -> Result<T> {
        let lengths = (FIRST_LENGTH..).flat_map(|length| {
            std::iter::repeat_n(length, CLASHES_PER_LENGTH)
        });
        for length in lengths {
            let id = next(length)?;
            if !self.id_in_use(id.as_ref()) && free(id.as_ref()) {
                return Ok(id);
            }
        }
        Err(Error::new(Code::Io, Refusal::NoFreeId))
    }

    /// The line whose new id lets an id find `task`: `task` itself or, where
    /// `lsty id` is known to refuse it one, the next line of its file with
    /// its id. None when no other there has it.
    #[inline]
    pub(crate) fn to_renew<'s>(
        &'s self,
        task: &'s Task,
        reach: &Reach,
    ) -> Option<&'s Task> {
        if !self.renewal_loops(task, reach) {
            return Some(task);
        }
        self.next_twin(task).filter(|twin| *twin != task)
    }

    /// Whether `lsty id` is known to refuse `task` a new id for a loop: a
    /// `dep:` of the task, or of one it leads to, names in vain the id it
    /// would draw, which is known of the first line with an id alone. What
    /// `reach` has no room left to find is not known.
    pub(crate) fn renewal_loops(&self, task: &Task, reach: &Reach) -> bool {
        self.names_in_vain()
            && task.leads()
            && reach.left()
            && self.draws_a_loop(task, reach)
    }

    /// [`Self::renewal_loops`] past what the snapshot knows. The first name
    /// that could be the new id has it drawn, and the walk goes on only when
    /// some line names that very id in vain.
    #[cold]
    #[inline(never)]
    fn draws_a_loop(&self, task: &Task, reach: &Reach) -> bool {
        let own = task.task_id();
        // a link that stands already closes nothing
        let mut named = self.led_to(task, reach).filter(|t| {
            self.names_as_long(t) && !self.waits(t).contains(&own)
        });
        let Some(first) = named.next() else {
            return false;
        };
        let Some(new) = self.named_draw(task, reach) else {
            return false;
        };
        let is_new = |vain: &Vain| vain.name == Some(new);
        let names_new = |t: &Task| self.vain(t).iter().any(is_new);
        names_new(first) || named.any(names_new)
    }

    /// `task` and the tasks it leads to, each once, as far as `reach` has
    /// room: the nearest first, so that a long chain hides no loop beside it.
    fn led_to(
        &self,
        task: &Task,
        reach: &Reach,
    ) -> impl Iterator<Item = &Task> {
        let own = task.task_id();
        let mut found = Found::new(own, self.tasks.len());
        let mut at = 0;
        std::iter::from_fn(move || {
            let t = self.tasks.get(found.get(at)?)?;
            if at > 0 && !reach.take(1) {
                return None;
            }
            at += 1;
            found.add(self.waits(t));
            Some(t)
        })
    }

    /// Whether a `dep:` of `task` names in vain an id as long as a first
    /// draw.
    #[inline]
    fn names_as_long(&self, task: &Task) -> bool {
        self.vain(task).iter().any(|vain| vain.name.is_some())
    }

    /// The id `lsty id` draws for `task`, the first line with its id: only
    /// where the id does not find it and some line names the new one in vain.
    fn named_draw(
        &self,
        task: &Task,
        reach: &Reach,
    ) -> Option<[u8; FIRST_LENGTH]> {
        let have = self.id_of(task)?;
        let found = task.found() && Id::is_valid(have);
        if found || !reach.take(DRAW) {
            return None;
        }
        let mut pick = picked(have);
        let no_more = || Error::new(Code::Io, Refusal::NoFreeId);
        let next = |length| {
            let id = || std::array::from_fn(|_| pick());
            (length == FIRST_LENGTH).then(id).ok_or_else(no_more)
        };
        let new = self.free_id(next, |_| true).ok()?;
        let is_new = |vain: &Vain| vain.name == Some(new);
        self.dangling.iter().any(is_new).then_some(new)
    }
}

/// The `ambiguous` error for an id on the lines `refs`.
pub(crate) fn ambiguous(snap: &Snapshot, id: &[u8], refs: Vec<Ref>) -> Error {
    let text = lossy(id);
    let said = Clause::Twins(text.clone(), refs.len(), Vec::new());
    twin_error(snap, Error::new(Code::Ambiguous, said), text, refs)
}

/// `error` for the twins `refs` of the id `text`, with their fields in
/// file order and the way out: `lsty id` gives a new id to the first of
/// them it is not known to refuse one, as it is of one at most.
pub(crate) fn twin_error(
    snap: &Snapshot,
    error: Error,
    text: String,
    mut refs: Vec<Ref>,
) -> Error {
    let reach = Reach::default();
    let named = refs.iter().find_map(|r| {
        let task = snap.at(r.source, r.nr)?;
        (!snap.renewal_loops(task, &reach)).then_some((r, task))
    });
    let error = match named {
        Some((r, task)) => {
            let at = r.source.pick(r.nr.to_string(), format!("done:{}", r.nr));
            let expect = expect_arg(snap, task);
            error.with_hint(Hint::NewId(snap.name(task, at), expect))
        }
        None => error,
    };
    refs.sort_by_key(|r| (r.source, r.nr));
    error
        .with_field("id", Field::Str(text))
        .with_field("refs", Field::Refs(refs))
}

/// A task's text as a person sees it, its whitespace squashed: the one
/// form a guard is printed and compared in.
pub(crate) fn seen_text(text: &[u8]) -> Vec<u8> {
    let mut seen = Vec::with_capacity(text.len());
    write_seen(text, |part| seen.write_all(part)).ok();
    seen
}

/// The argument of the `--expect` a hint gives to guard `task` by its own
/// text.
pub(crate) fn expect_arg(snap: &Snapshot, task: &Task) -> Guard {
    Guard(snap.line(task).text())
}

pub(crate) fn no_task(id: &[u8]) -> Error {
    let text = lossy(id);
    let said = Clause::NoTask(format!("id:{text}"));
    Error::new(Code::NoTask, said).with_field("id", Field::Str(text))
}

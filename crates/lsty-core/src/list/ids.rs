//! The id index: task indices sorted by id, then by position, so one id's
//! tasks are a contiguous run in file order.

use std::{ops::Range, path::Path};

use super::snapshot::{Snapshot, Task, TaskSet, Twins};
use crate::{
    errs::{
        Clause, Code, Error, Field, FoundId, Hint, Id, Msg, Name, Nr, Ref,
        Result, Shown, Source, lossy, squash_bytes,
    },
    fsio,
    todotxt::Line,
    visible::visible_bytes,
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
    order.sort_unstable_by_key(|&i| (ids.get(i), i));
    order
}

/// The first task of `order` that carries `id`: the one a `dep:` and
/// typing the id look at.
pub(super) fn first<'k>(
    order: &[usize],
    id: &[u8],
    key: impl Fn(usize) -> &'k [u8],
) -> Option<usize> {
    run(order, id, key).first().copied()
}

/// The run of `order` whose tasks carry `id`, in file order.
pub(super) fn run<'o, 'k>(
    order: &'o [usize],
    id: &[u8],
    key: impl Fn(usize) -> &'k [u8],
) -> &'o [usize] {
    let lo = order.partition_point(|&i| key(i) < id);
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
        let held = [todo, run.len() - todo];
        mark(tasks, run, held, finds(first, run, source));
        list.push(Warned { first, held });
    }
    list
}

/// Marks the tasks of `run`, which share an id that as many lines of each
/// file as `held` says carry: the first as found when the id `found` it.
fn mark(tasks: &mut [Task], run: &[usize], held: [usize; 2], found: bool) {
    let [todo, done] = held;
    let (here, there) = (Twins::of(held), Twins::of([done, todo]));
    for (n, &i) in run.iter().enumerate() {
        if let Some(task) = tasks.get_mut(i) {
            task.twins = if n < todo { here } else { there };
        }
    }
    let first = run.first().filter(|_| found);
    if let Some(task) = first.and_then(|&i| tasks.get_mut(i)) {
        task.twins = task.twins.found();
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

    /// The first of `tasks` that another line with its id keeps in its file
    /// when all of them move out of it.
    pub(crate) fn first_held<'a>(
        &self,
        tasks: impl Iterator<Item = &'a Task> + Clone,
    ) -> Option<&'a Task> {
        let mut tasks = tasks.filter(|t| t.id_beside());
        let all = self.tasks.len();
        let (mut leave, mut held) = (TaskSet::default(), TaskSet::default());
        for task in tasks.clone() {
            leave.insert(task.key, all);
        }
        // a few ask the lines of their own ids, each at most as many as
        // there are of them; more read every shared id once
        let few = tasks.clone().count();
        if few.saturating_mul(few) <= all {
            let leaves = |twin: &Task| leave.contains(twin.key);
            return tasks.find(|task| {
                let id = self.id_of(task).unwrap_or_default();
                self.staying(task, id, leaves).next().is_some()
            });
        }
        for at in self.shared_runs().flatten() {
            let lines = self.run_at(at).iter();
            let lines = lines.filter_map(|&i| {
                looked();
                Some(self.tasks.get(i)?.key)
            });
            let left = lines.clone().filter(|&id| leave.contains(id)).count();
            if left > 0 && left < lines.clone().count() {
                lines.for_each(|id| _ = held.insert(id, all));
            }
        }
        tasks.find(|t| held.contains(t.key))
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
        !self.with_id(id).is_empty()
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
        self.line(task).raw().get(id)
    }

    fn id_at(&self, index: usize) -> &[u8] {
        let task = self.tasks.get(index);
        task.and_then(|task| self.id_of(task)).unwrap_or_default()
    }

    /// The first task that carries `id`, the todo file's first: the one a
    /// `dep:` on `id` waits for.
    pub fn first_with(&self, id: &[u8]) -> Option<&Task> {
        let first = first(&self.by_id, id, |i| self.id_at(i));
        self.tasks.get(first?)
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
            Some(first) => Err(self.ambiguous(id, first.source())),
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

    /// The `ambiguous` error for `id`, naming its lines in `source`.
    fn ambiguous(&self, id: &[u8], source: Source) -> Error {
        let refs = self
            .tasks_with_id(id)
            .filter(|task| task.source() == source)
            .map(|task| self.ref_of(task))
            .collect();
        ambiguous(self, id, refs)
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

/// The `ambiguous` error for an id on the lines `refs`.
pub(crate) fn ambiguous(snap: &Snapshot, id: &[u8], refs: Vec<Ref>) -> Error {
    let text = lossy(id);
    let said = Clause::Twins(text.clone(), refs.len(), Vec::new());
    twin_error(snap, Error::new(Code::Ambiguous, said), text, refs)
}

/// `error` for the twins `refs` of the id `text`, with their fields in
/// file order and the way out: `lsty id` gives the first of them a new id.
pub(crate) fn twin_error(
    snap: &Snapshot,
    error: Error,
    text: String,
    mut refs: Vec<Ref>,
) -> Error {
    let named = refs
        .first()
        .and_then(|r| Some((r, snap.at(r.source, r.nr)?)));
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
    visible_bytes(&squash_bytes(text)).into_owned()
}

/// The `--expect` argument a hint gives to guard `task` by its own text,
/// quoted so that a shell reads it back as that text.
pub(crate) fn expect_arg(snap: &Snapshot, task: &Task) -> String {
    let text = lossy(&seen_text(&snap.line(task).text()));
    format!("--expect '{}'", text.replace('\'', "'\\''"))
}

pub(crate) fn no_task(id: &[u8]) -> Error {
    let text = lossy(id);
    let said = Clause::NoTask(format!("id:{text}"));
    Error::new(Code::NoTask, said).with_field("id", Field::Str(text))
}

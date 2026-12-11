//! The id index: task indices sorted by id, then by position, so one id's
//! tasks are a contiguous run in file order.

use std::path::Path;

use super::snapshot::{Snapshot, Task};
use crate::{
    errs::{
        Code, Error, Field, Id, Msg, Nr, Ref, Result, Source, lossy,
        lossy_path, squash_bytes,
    },
    fsio,
};

/// A warning and the id it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Warned {
    id: Vec<u8>,
    text: String,
}

impl Warned {
    #[cfg(test)]
    pub(super) fn text(&self) -> &str {
        &self.text
    }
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

/// Counts of the tasks of one id in each file.
struct Group<'a> {
    id: &'a [u8],
    first: usize,
    todo: usize,
    done: usize,
}

fn groups<'a>(
    order: &[usize],
    todo_tasks: usize,
    key: impl Fn(usize) -> &'a [u8],
) -> Vec<Group<'a>> {
    let mut out: Vec<Group<'a>> = order
        .chunk_by(|&a, &b| key(a) == key(b))
        .filter_map(|run| {
            let &first = run.first()?;
            let todo = run.partition_point(|&i| i < todo_tasks);
            Some(Group {
                id: key(first),
                first,
                todo,
                done: run.len() - todo,
            })
        })
        .collect();
    out.sort_unstable_by_key(|g| g.first);
    out
}

/// The warnings of both files' ids: first those in both files, then those
/// repeated within a file, each in order of first appearance.
pub(super) fn warnings<'a>(
    order: &[usize],
    todo_tasks: usize,
    names: [&Path; 2],
    key: impl Fn(usize) -> &'a [u8],
) -> Vec<Warned> {
    let [todo, done] = names.map(|p| lossy_path(fsio::base_name(p)));
    let groups = groups(order, todo_tasks, key);
    let warned = |g: &Group<'_>, text: String| Warned {
        id: g.id.to_vec(),
        text,
    };
    let mut out = Vec::new();
    for g in groups.iter().filter(|g| g.todo > 0 && g.done > 0) {
        let id = lossy(g.id);
        let text =
            format!("id:{id} is in {todo} and {done}; using the {todo} copy");
        out.push(warned(g, text));
    }
    for g in &groups {
        let id = lossy(g.id);
        for (n, name) in [(g.todo, &todo), (g.done, &done)] {
            if n >= 2 {
                let text = format!("id:{id} is on {n} lines of {name}");
                out.push(warned(g, text));
            }
        }
    }
    out
}

/// The warnings about any of `ids`.
pub(super) fn warnings_for(warned: &[Warned], ids: &[&[u8]]) -> Vec<String> {
    warned
        .iter()
        .filter(|w| ids.contains(&w.id.as_slice()))
        .map(|w| w.text.clone())
        .collect()
}

impl Snapshot {
    /// The indices of the tasks that carry `id`, in file order.
    pub(crate) fn with_id(&self, id: &[u8]) -> &[usize] {
        run(&self.by_id, id, |i| self.id_at(i))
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
    pub(crate) fn tasks_with_id<'a>(
        &'a self,
        id: &[u8],
    ) -> impl ExactSizeIterator<Item = &'a Task> + use<'a> {
        let found = self.with_id(id);
        found.iter().map(|&i| &self.tasks[i])
    }

    /// Whether a `dep:` on the id of `task` would not name its line alone:
    /// another line has it in the same file, or in todo.txt, which a
    /// `dep:` looks in first. Such an id names no single task, so `lsty id`
    /// may give the line a new one.
    pub fn twinned(&self, task: &Task) -> bool {
        self.id_of(task).is_some_and(|id| {
            let twins = self.tasks_with_id(id);
            let here = |t: &&Task| {
                t.source() == task.source() || t.source() == Source::Todo
            };
            twins.filter(here).count() > 1
        })
    }

    /// The `id:` of `task` when `by_id` finds that very task with it.
    pub fn found_id(&self, task: &Task) -> Option<&[u8]> {
        let at = Some((task.source(), task.nr()));
        self.id_of(task)
            .filter(|id| self.finds(id, at) == Some(true))
    }

    /// Whether `by_id` finds the line `at` with `id`; `None` when no line
    /// holds `id`.
    fn finds(&self, id: &[u8], at: Option<(Source, Nr)>) -> Option<bool> {
        match self.look_up(id) {
            Ok(task) => Some(Some((task?.source(), task?.nr())) == at),
            Err(_) => Some(false),
        }
    }

    /// What `by_id` finds: the one task of `id`, none when no line holds
    /// it, or as the error the lines of a file that share it.
    fn look_up(
        &self,
        id: &[u8],
    ) -> std::result::Result<Option<&Task>, &[usize]> {
        let found = self.with_id(id);
        let split = found.partition_point(|&i| i < self.todo_tasks);
        let (todo, done) = found.split_at(split);
        match [todo, done].into_iter().find(|group| group.len() > 1) {
            Some(twins) => Err(twins),
            None => Ok(found.first().and_then(|&i| self.tasks.get(i))),
        }
    }

    /// The task that carries `id`. An id on one line of each file gives
    /// the todo file's task; an id on several lines of a file is
    /// `ambiguous`; an id on no line is `no_task`.
    pub fn by_id(&self, id: impl AsRef<[u8]>) -> Result<&Task> {
        let id = id.as_ref();
        match self.look_up(id) {
            Ok(task) => task.ok_or_else(|| no_task(id)),
            Err(twins) => Err(self.ambiguous(id, twins)),
        }
    }

    /// How a message names the task at `nr` of `source` no row shows: by its
    /// `id:`, one lsty may write, when `by_id` finds this very task, or none
    /// (a removed task),
    /// else by its line, `line 3` for a todo line and `done:3` for the done
    /// file's; none without a line.
    pub fn unplaced(
        &self,
        source: Source,
        nr: Option<Nr>,
        id: Option<&Id>,
    ) -> Option<String> {
        let at = nr.map(|n| (source, n));
        let named = id.filter(|id| {
            self.finds(id.as_str().as_bytes(), at) != Some(false)
        });
        named.map(|id| format!("id:{id}")).or_else(|| {
            nr.map(|nr| match source {
                Source::Todo => format!("line {nr}"),
                Source::Done => source.numbered(nr),
            })
        })
    }

    fn ambiguous(&self, id: &[u8], group: &[usize]) -> Error {
        let text = lossy(id);
        let refs = group
            .iter()
            .filter_map(|&i| self.tasks.get(i))
            .map(|task| Ref {
                nr: task.nr,
                source: task.source,
                id: Some(text.clone()),
            })
            .collect();
        ambiguous(self, id, refs)
    }
}

/// The `ambiguous` error for an id on the lines `refs`.
pub(crate) fn ambiguous(snap: &Snapshot, id: &[u8], refs: Vec<Ref>) -> Error {
    let text = lossy(id);
    let message = format!("id:{text} is on {} lines", refs.len());
    twin_error(snap, Error::new(Code::Ambiguous, message), text, refs)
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
            error.with_hint(
                Msg::from("use ")
                    .lsty()
                    .then("id ")
                    .and(snap.name(task, at))
                    .then(format!(" {expect} to give one a new id")),
            )
        }
        None => error,
    };
    refs.sort_by_key(|r| (r.source, r.nr));
    error
        .with_field("id", Field::Str(text))
        .with_field("refs", Field::Refs(refs))
}

/// The `--expect` argument a hint gives to guard `task` by its own text,
/// quoted so that a shell reads it back as that text.
pub(crate) fn expect_arg(snap: &Snapshot, task: &Task) -> String {
    let text = lossy(&squash_bytes(&snap.line(task).text()));
    format!("--expect '{}'", text.replace('\'', "'\\''"))
}

pub(crate) const NO_TASK: &str = "no task ";

pub(crate) fn no_task(id: &[u8]) -> Error {
    let text = lossy(id);
    Error::new(Code::NoTask, format!("{NO_TASK}id:{text}"))
        .with_field("id", Field::Str(text))
}

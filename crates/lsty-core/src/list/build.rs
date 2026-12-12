//! Deriving the snapshot of two files read at the same moment.

use std::ops::Range;

use jiff::{SignedDuration, Timestamp};

use super::{
    cycle, ids,
    snapshot::{
        Claim, Params, Snapshot, State, Task, TaskId, Twins, next_serial,
    },
};
use crate::{
    dates::Date,
    discover::Found,
    errs::{Nr, Source},
    todotxt::{File, Line, Tags},
};

/// What derive keeps of a line besides its task: what the whole-list
/// steps read.
struct Row<'a> {
    line: &'a Line,
    open: bool,
    /// Where the line's `dep:` values sit in [`Lines::deps`].
    deps: Range<usize>,
}

/// The tasks of both files with the values the whole-list steps need,
/// each line's tags read once.
struct Lines<'a> {
    tasks: Vec<Task>,
    rows: Vec<Row<'a>>,
    /// The `id:` value of every line, empty when there is none.
    ids: Vec<&'a [u8]>,
    /// The `dep:` values of every line, in line order.
    deps: Vec<&'a [u8]>,
    /// The values of second and later `id:` tags.
    extra_ids: Vec<Vec<u8>>,
}

/// The clock readings a task's own flags are worked out against.
struct When {
    today: Date,
    now: Timestamp,
    stale_after: SignedDuration,
}

impl When {
    fn of(params: &Params) -> Self {
        Self {
            today: params.clock.today(),
            now: params.clock.now(),
            stale_after: SignedDuration::try_from(params.stale_after)
                .unwrap_or(SignedDuration::MAX),
        }
    }
}

impl<'a> Lines<'a> {
    fn with_capacity(n: usize) -> Self {
        Self {
            tasks: Vec::with_capacity(n),
            rows: Vec::with_capacity(n),
            ids: Vec::with_capacity(n),
            deps: Vec::new(),
            extra_ids: Vec::new(),
        }
    }

    /// Adds every non-blank line of `file`.
    fn add_file(
        &mut self,
        file: &'a File,
        source: Source,
        when: &When,
        serial: u32,
    ) {
        let lines = file.lines.iter().enumerate();
        for (i, line) in lines.filter(|(_, line)| !line.blank) {
            if let Some(nr) = Nr::from_index(i) {
                let at = Place {
                    nr,
                    source,
                    key: TaskId::new(self.tasks.len(), serial),
                };
                self.add(line, &at, when);
            }
        }
    }

    fn add(&mut self, line: &'a Line, at: &Place, when: &When) {
        let tags = line.tags();
        let start = self.deps.len();
        self.deps.extend_from_slice(&tags.deps);
        // A loop: `extend` would reserve on every line, and few have any.
        for id in &tags.extra_ids {
            self.extra_ids.push(id.to_vec());
        }
        let task = task(line, &tags, at, when);
        let open = task.is_open();
        self.tasks.push(task);
        self.ids.push(tags.id.unwrap_or_default());
        self.rows.push(Row {
            line,
            open,
            deps: start..self.deps.len(),
        });
    }
}

/// Where a task sits.
struct Place {
    nr: Nr,
    source: Source,
    key: TaskId,
}

/// What [`derive()`] finds out about the lines.
struct Derived {
    tasks: Vec<Task>,
    todo_tasks: usize,
    by_id: Vec<usize>,
    extra_ids: Vec<Vec<u8>>,
    warned: Vec<ids::Warned>,
}

impl Snapshot {
    /// Derives the snapshot of two files read at the same moment. It reads
    /// nothing: the clock is the one in `params`.
    pub fn build(
        found: Found,
        todo: File,
        done: File,
        params: &Params,
    ) -> Self {
        let serial = next_serial();
        let derived = derive(&found, &todo, &done, params, serial);
        Self {
            serial,
            found,
            todo,
            done,
            tasks: derived.tasks,
            todo_tasks: derived.todo_tasks,
            by_id: derived.by_id,
            extra_ids: derived.extra_ids,
            warned: derived.warned,
        }
    }
}

fn derive(
    found: &Found,
    todo: &File,
    done: &File,
    params: &Params,
    serial: u32,
) -> Derived {
    let when = When::of(params);
    let mut lines = Lines::with_capacity(todo.lines.len() + done.lines.len());
    lines.add_file(todo, Source::Todo, &when, serial);
    let todo_tasks = lines.tasks.len();
    lines.add_file(done, Source::Done, &when, serial);
    let by_id = ids::sorted(&lines.ids);
    let key = |i: usize| lines.ids.get(i).copied().unwrap_or_default();
    // The groups go once the warnings are made, before the links.
    let groups = ids::groups(&by_id, todo_tasks, key, &mut lines.tasks);
    let warned = ids::warnings(&groups, [&found.todo, &found.done]);
    drop(groups);
    link(&mut lines, &by_id, serial);
    let cyclic = cycle::members(&lines.tasks);
    for (task, in_cycle) in lines.tasks.iter_mut().zip(cyclic) {
        task.cycle = in_cycle;
    }
    lines.extra_ids.sort_unstable();
    // Blank lines reserved room that the snapshot would keep.
    lines.tasks.shrink_to_fit();
    Derived {
        tasks: lines.tasks,
        todo_tasks,
        by_id,
        extra_ids: lines.extra_ids,
        warned,
    }
}

/// A task with what one line alone says; every line of the done file is
/// done, with its mark or without.
fn task(line: &Line, tags: &Tags<'_>, at: &Place, when: &When) -> Task {
    let state = if line.is_done() || at.source == Source::Done {
        State::Done
    } else if tags.underway {
        State::Doing
    } else {
        State::Todo
    };
    let open = state != State::Done;
    let claim = claim(tags);
    Task {
        nr: at.nr,
        source: at.source,
        state,
        claim,
        links: Box::default(),
        blockers: 0,
        dangling: Vec::new(),
        cycle: false,
        later: date(tags.threshold).is_some_and(|d| d > when.today),
        overdue: open && date(tags.due).is_some_and(|d| d < when.today),
        stale: open && is_stale(claim, tags.started, when),
        twins: Twins::None,
        key: at.key,
        id: tags.id.and_then(|id| tag_value(line, b"id", id)),
        started: tags.started,
        ended: tags.ended,
    }
}

fn claim(tags: &Tags<'_>) -> Claim {
    if !tags.underway {
        Claim::None
    } else if tags.owner.is_some() {
        Claim::Agent
    } else {
        Claim::Human
    }
}

/// Where the first `key:` tag with value `value` sits in the line.
fn tag_value(line: &Line, key: &[u8], value: &[u8]) -> Option<Range<usize>> {
    let tag = line.tokens().find(|t| t.is_tag(key) && t.value == value)?;
    let start = tag.start + tag.key.len() + 1;
    Some(start..start + value.len())
}

/// Resolves every `dep:`: the task waits for its prerequisite, which
/// blocks it when both are open, and an id that is nowhere is dangling.
fn link(lines: &mut Lines<'_>, by_id: &[usize], serial: u32) {
    let key = |i: usize| lines.ids.get(i).copied().unwrap_or_default();
    let open = |r: &Row<'_>| r.open;
    let mut rest = Vec::new();
    let mut blockers = Vec::new();
    let tasks = lines.tasks.iter_mut().zip(&lines.rows);
    for (task, row) in tasks.filter(|(_, row)| !row.deps.is_empty()) {
        for &dep in lines.deps.get(row.deps.clone()).unwrap_or_default() {
            let Some(&pre) = ids::run(by_id, dep, key).first() else {
                task.dangling.extend(tag_value(row.line, b"dep", dep));
                continue;
            };
            if open(row) && lines.rows.get(pre).is_some_and(open) {
                blockers.push(TaskId::new(pre, serial));
            } else {
                rest.push(TaskId::new(pre, serial));
            }
        }
        task.blockers = u32::try_from(blockers.len()).unwrap_or(u32::MAX);
        let mut waits = Vec::with_capacity(blockers.len() + rest.len());
        waits.append(&mut blockers);
        waits.append(&mut rest);
        task.links = waits.into_boxed_slice();
    }
}

fn date(text: Option<&str>) -> Option<Date> {
    Date::parse(text?)
}

fn is_stale(claim: Claim, started: Option<Timestamp>, when: &When) -> bool {
    claim == Claim::Agent
        && started.is_some_and(|started| {
            when.now.duration_since(started) > when.stale_after
        })
}

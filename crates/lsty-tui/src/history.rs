//! The history of the session: what each write did, so that `u` and
//! `<C-r>` can put it back, and `.` can do the last change again.

use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use jiff::Timestamp;
use lsty_core::{
    errs::{self, Clause, Code, Hint, Msg, Notice, Nr, Source},
    keys::{Action, Outcome},
    lineid,
    list::Snapshot,
    ops::{self, FileRecord, UndoRecord},
    todotxt::File,
};

use crate::{
    hints::dim,
    messages::notice,
    model::{MESSAGE_LIFE, Model},
    msg::Cmd,
    prompt::Kind as PromptKind,
    rows::Row,
    track::{Place, Remap, Touched, Wrote, same},
};

/// A todo line and the done line it moved to or came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pair {
    todo: Vec<u8>,
    done: Vec<u8>,
}

/// One recorded action.
#[derive(Debug)]
pub(crate) struct Step {
    pub(crate) rec: UndoRecord,
    /// What it said, as data: shown again, naming each task by its place.
    said: Vec<Heard>,
    pairs: Vec<Pair>,
    /// Whether `rec` lands on the reading of this serial, kept so that a
    /// hint drawn every frame checks the file once per reading.
    landed: Cell<Option<(u32, bool)>>,
}

/// One message a step said: the line of a task, or a note after it (where
/// the task went, a move it finished) that a redo says again and an undo
/// does not: it puts the task back.
#[derive(Clone, Debug)]
pub(crate) struct Heard {
    pub(crate) msg: Msg,
    pub(crate) redo_only: bool,
}

impl Step {
    fn new(rec: UndoRecord, said: Vec<Heard>, pairs: Vec<Pair>) -> Self {
        let said = if said.is_empty() {
            vec![Heard {
                msg: Clause::Command(rec.action.clone()).into(),
                redo_only: false,
            }]
        } else {
            said
        };
        Self {
            rec,
            said,
            pairs,
            landed: Cell::new(None),
        }
    }

    /// Whether putting this step back from `snap` would land: see
    /// [`ops::lands`].
    pub(crate) fn lands(&self, snap: &Snapshot) -> bool {
        match self.landed.get() {
            Some((serial, lands)) if serial == snap.serial() => lands,
            _ => {
                let lands = ops::lands(&self.rec, snap);
                self.landed.set(Some((snap.serial(), lands)));
                lands
            }
        }
    }
}

/// The window in which a second `t` puts back what the step on top of the
/// undo stack stopped.
#[derive(Debug)]
pub(crate) struct Stopped {
    until: Timestamp,
    /// Where the tasks it stopped stand in the last reading.
    at: Vec<Place>,
}

/// The undo and redo stacks of the session. Neither is stored.
#[derive(Debug, Default)]
pub(crate) struct History {
    pub(crate) undo: Vec<Step>,
    pub(crate) redo: Vec<Step>,
    /// Any other key, or a mouse press, ends it; a message neither ends nor
    /// extends it.
    pub(crate) stopped: Option<Stopped>,
}

impl History {
    /// Puts a new action on the undo stack.
    pub(crate) fn record(
        &mut self,
        rec: UndoRecord,
        said: Vec<Heard>,
        pairs: Vec<Pair>,
    ) {
        self.undo.push(Step::new(rec, said, pairs));
    }

    /// Follows the tasks of the window to the next reading.
    pub(crate) fn follow(&mut self, moved: &Remap) {
        let at = self.stopped.iter_mut().flat_map(|s| &mut s.at);
        at.for_each(|at| *at = moved.place(*at));
    }

    const fn stack(&mut self, way: Way) -> &mut Vec<Step> {
        match way {
            Way::Undo => &mut self.undo,
            Way::Redo => &mut self.redo,
        }
    }
}

/// Which way a record is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Undo,
    Redo,
}

impl Way {
    const fn action(self) -> Action {
        match self {
            Self::Undo => Action::Undo,
            Self::Redo => Action::Redo,
        }
    }

    /// The way, as a message says it.
    pub(crate) const fn said(self) -> errs::Way {
        match self {
            Self::Undo => errs::Way::Undo,
            Self::Redo => errs::Way::Redo,
        }
    }

    const fn back(self) -> Self {
        match self {
            Self::Undo => Self::Redo,
            Self::Redo => Self::Undo,
        }
    }
}

/// The last change, as `.` runs it again. It is data: what to do and
/// with what, never the tasks it was done to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Again {
    /// An action of the keys, with the count it had.
    Task { action: Action, count: usize },
    /// A move of a block of rows, as many as were selected.
    Block { action: Action, count: usize },
    /// A prompt's action, with the count and the text it had.
    Prompt {
        kind: PromptKind,
        count: usize,
        text: String,
    },
}

impl Again {
    /// The action it runs again.
    pub(crate) const fn action(&self) -> Action {
        match self {
            Self::Task { action, .. } | Self::Block { action, .. } => *action,
            Self::Prompt { kind, .. } => kind.action(),
        }
    }

    /// The count it runs again with: the one typed, else the one it had.
    pub(crate) const fn count(&self, typed: usize) -> usize {
        let (Self::Task { count, .. }
        | Self::Block { count, .. }
        | Self::Prompt { count, .. }) = self;
        if typed > 0 { typed } else { *count }
    }
}

impl Model {
    /// `undo` or `redo`. Tells whether it met a busy lock.
    pub(crate) fn step(&mut self, way: Way) -> bool {
        if way == Way::Undo && self.kept.is_some() {
            self.restore_draft();
            return false;
        }
        self.rewind(way)
    }

    /// Applies the top step of one stack and moves it to the other. A
    /// step refused as its lines changed is dropped; one refused as its id
    /// is now on another line stays, to land once the id is free. One that
    /// met a busy lock stays too, which is what it tells.
    fn rewind(&mut self, way: Way) -> bool {
        let stack = match way {
            Way::Undo => &self.hist.undo,
            Way::Redo => &self.hist.redo,
        };
        // A step whose lines changed is refused by the write, which drops it.
        let Some(top) = stack.last() else {
            self.refused(way.action(), 1);
            return false;
        };
        let result = self.attempt(|env| match way {
            Way::Undo => ops::undo(env, &top.rec),
            Way::Redo => ops::redo(env, &top.rec),
        });
        match result {
            Ok((outcome, clock)) => {
                let Some(step) = self.hist.stack(way).pop() else {
                    return false;
                };
                self.rewound(outcome, clock, way, step);
                false
            }
            Err(e) => {
                let hint = e.hint_said().and_then(Msg::clause);
                let taken =
                    matches!(hint, Some(Clause::Hint(Hint::NowOn(..))));
                if e.code() == Code::ExpectMismatch && !taken {
                    self.hist.stack(way).pop();
                }
                self.fail(&e);
                e.code() == Code::LockTimeout
            }
        }
    }

    /// Shows the files an undo or redo wrote and keeps its record on
    /// the other stack.
    fn rewound(
        &mut self,
        mut outcome: ops::Outcome,
        clock: lsty_core::dates::Clock,
        way: Way,
        step: Step,
    ) {
        let Some(record) = outcome.take_undo() else {
            return;
        };
        let was = self.accept_read(outcome.read(), &clock);
        let touched = moves_of(&record, &step.pairs);
        let files = (outcome.read(), outcome.after());
        let mut said = step.said;
        for heard in &mut said {
            turn(&mut heard.msg, &step.rec, &record, files);
        }
        // A loop, and an id several lines carry that a line put back holds
        // or waits on, are said as this write finds them, not as the step
        // did.
        let looped = outcome.said().iter().filter(|m| {
            matches!(
                m.clause(),
                Some(
                    Clause::Looped(_)
                        | Clause::IdInBoth(..)
                        | Clause::IdOnLinesOf(..)
                )
            )
        });
        let looped: Vec<Msg> = looped.cloned().collect();
        let told: Vec<Msg> = (said.iter())
            .filter(|h| way == Way::Redo || !h.redo_only)
            .flat_map(|h| refound(h.msg.clone(), (way, &record), files))
            .collect();
        let snap = outcome.into_after();
        // An undo says a claim as the lines it put back hold it; a redo says
        // again what the write said: its lines are the same.
        let told: Vec<Msg> = (told.into_iter())
            .map(|msg| match way {
                Way::Undo => ops::claim_after(&msg, &snap),
                Way::Redo => msg,
            })
            .chain(looped)
            .collect();
        let wrote = Wrote {
            record: &record,
            touched: &touched,
            undone: true,
        };
        self.install(snap, clock, Some(&wrote));
        let mut shown = vec![Clause::Way(way.said(), true).into()];
        shown.extend(self.placed(&told, &was));
        self.message.put(shown, self.visual.is_some());
        self.keep_sticky(&touched);
        self.keep_links(&record);
        let next = Step::new(record, said, step.pairs);
        self.hist.stack(way.back()).push(next);
    }

    /// Opens the window of the `t` that just stopped tasks.
    pub(crate) fn remember_stop(&mut self) {
        let until = (self.deps.now)().checked_add(MESSAGE_LIFE).ok();
        let at = self.hist.undo.last().map(|top| touched_by(&top.rec));
        self.hist.stopped =
            until.zip(at).map(|(until, at)| Stopped { until, at });
    }

    /// Whether the window is still open, when `rows` are exactly the tasks
    /// it is about.
    pub(crate) fn stopped_over(&self, rows: &[Row]) -> Option<bool> {
        let stopped = self.hist.stopped.as_ref()?;
        let mut asked: Vec<Place> = rows.iter().map(Row::place).collect();
        let mut own = stopped.at.clone();
        asked.sort_unstable();
        own.sort_unstable();
        (asked == own).then(|| (self.deps.now)() < stopped.until)
    }

    /// Ends the window unless `outcome` keeps it: keys still to come, a
    /// `t`, or a dim key that does nothing (a dim `.` runs with the window
    /// aside, in `repeat`).
    pub(crate) fn keep_stop_window(&mut self, outcome: Outcome) {
        self.hist.stopped = self.hist.stopped.take().filter(|_| {
            matches!(outcome, Outcome::Pending)
                || matches!(outcome, Outcome::Matched { action, count }
                    if action == Action::ToggleStart
                        || dim(self.answers_at(count)(action)))
        });
    }

    /// Tells whether the window is open over the tasks of `count`, and ends
    /// it if they are the tasks.
    pub(crate) fn just_stopped(&mut self, count: usize) -> bool {
        let over = self.stopped_over(self.rows_of(count));
        if over.is_some() {
            self.hist.stopped = None;
        }
        over == Some(true)
    }

    /// Puts back the lines of the step on top of the undo stack, as a
    /// write of its own, or refuses when one no longer stands: the press
    /// was aimed at the line as it was, and the next is a new one. Tells
    /// whether it ran.
    pub(crate) fn put_back(&mut self) -> bool {
        let Some(top) = self.hist.undo.last() else {
            return false;
        };
        let result = self.attempt(|env| ops::undo(env, &top.rec));
        if result
            .as_ref()
            .is_err_and(|e| e.code() == Code::ExpectMismatch)
        {
            self.say_changed();
            return false;
        }
        if self.settle(result).is_none() {
            return false;
        }
        self.message.say(notice(Notice::PutBack));
        if let Some(step) = self.hist.undo.last_mut() {
            step.said = vec![Heard {
                msg: notice(Notice::PutBack).into(),
                redo_only: false,
            }];
        }
        true
    }

    /// `repeat`: the last change again, on the task under the cursor.
    /// A count replaces the one it had, once the press writes.
    pub(crate) fn repeat(&mut self, typed: usize) -> Vec<Cmd> {
        let Some(again) = self.again.clone() else {
            return Vec::new();
        };
        let count = again.count(typed);
        match again {
            Again::Task { action, .. } => {
                let window = self.hist.stopped.take();
                let cmds = self.run(action, count);
                self.hist.stopped = self.hist.stopped.take().or(window);
                return cmds;
            }
            Again::Block { action, .. } => self.move_by(action, true, count),
            Again::Prompt { kind, text, .. } => {
                self.repeat_prompt(kind, count, text);
            }
        }
        Vec::new()
    }
}

/// Where the lines a record wrote and read stand in the lists the
/// operation after it read and left.
#[derive(Default)]
struct Lines {
    post: Vec<Option<usize>>,
    pre: Vec<Option<usize>>,
}

/// Where each of the `kept` lines is in `file`: where it was, without a
/// diff, when the file is as they were.
fn follow(kept: &[Arc<[u8]>], file: &File) -> Vec<Option<usize>> {
    if same(&file.lines, kept) {
        return (0..kept.len()).map(Some).collect();
    }
    lineid::remap(kept, &file.lines)
}

/// Moves the names of `msg`, said of the write `rec`, to the list the
/// operation `undone` left, `left`, which ran over `read`: a task there by
/// the line it has (the lines `rec` read stand where they did, as the file
/// is now), or, when the operation removed it, by its line in `read`.
/// Another writer may have moved lines since, so each is followed. It
/// turns an undo and a redo alike: the record of the one is the other's.
fn turn(
    msg: &mut Msg,
    rec: &UndoRecord,
    undone: &UndoRecord,
    (read, left): (&Snapshot, &Snapshot),
) {
    let remap = Remap::new(read, left, Some(undone), &[]);
    let maps = [Source::Todo, Source::Done].map(|source| {
        let file = rec.files.iter().find(|f| f.source == source);
        file.map_or_else(Lines::default, |f| {
            let post = follow(f.post(), read.file(source));
            let pre = follow(f.pre(), left.file(source));
            let put = undone.files.iter().find(|f| f.source == source);
            let mut lines = Lines { post, pre };
            through(&mut lines, (f, put), (source, &remap));
            lines
        })
    });
    let to = |lines: &[Option<usize>], nr: Nr| {
        Nr::from_index(lines.get(nr.index()).copied().flatten()?)
    };
    let turned = |source: Source, place, held: bool| {
        let lines = source.pick(&maps[0], &maps[1]);
        Some(match place {
            errs::Place::Read(nr) => errs::Place::Written(to(&lines.pre, nr)?),
            errs::Place::Written(nr) => {
                let was = to(&lines.post, nr)?;
                let kept =
                    remap.track(Place { source, nr: was }).filter(|_| !held);
                kept.map_or(errs::Place::Read(was), |now| {
                    errs::Place::Written(now.nr)
                })
            }
        })
    };
    // A moved task is at the row it was moved from, not the one it left.
    msg.turn_names(|name, held| {
        name.map_places(|source, p| turned(source, p, held).unwrap_or(p));
    });
}

/// `msg`, with each task a clause of what a task waits for names as the
/// `dep:` on its id finds it now (see [`Snapshot::by_id`]), in the list
/// that holds the `dep:`: `left` when the write `undone` gives it back,
/// else `read`, tracked to its line in `left` as [`turn`] does. Another
/// writer may have put the id on another line since. A task its id finds
/// no single task for is left out, and a clause left naming none is said
/// no more. When the write gives the `dep:` back, what an edit says of
/// such an id is said in its place (`no task id:b`, or the lines that
/// share it); when it takes the `dep:` off, the waiting line as it leaves
/// it, as the undo of an edit says its line (`undid: 3 C`).
fn refound(
    mut msg: Msg,
    (way, undone): (Way, &UndoRecord),
    (read, left): (&Snapshot, &Snapshot),
) -> Vec<Msg> {
    let [Clause::Of(waiter, of)] = msg.clauses_mut().as_mut_slice() else {
        return vec![msg];
    };
    let errs::Of::Waits(waits, names) = of else {
        return vec![msg];
    };
    let Some(taken) = takes(way, *waits) else {
        return vec![msg];
    };
    let snap = if taken { read } else { left };
    let remap = Remap::new(read, left, Some(undone), &[]);
    let place = |at: Place| {
        let now = if taken { remap.track(at) } else { Some(at) };
        now.map_or(errs::Place::Read(at.nr), |now| {
            errs::Place::Written(now.nr)
        })
    };
    let gone = refind(names, snap, place, !taken);
    if names.is_empty() {
        let Some(line) = line_in(left, waiter).filter(|_| taken) else {
            return gone;
        };
        *of = errs::Of::Line(line);
    }
    let mut told = vec![msg];
    told.extend(gone);
    told
}

/// Names each of `names` as its id finds it in `snap`, at the place
/// `place` gives, and leaves out one its id finds no single task for, with
/// what an edit says of that id when `say`.
fn refind(
    names: &mut Vec<errs::Name>,
    snap: &Snapshot,
    place: impl Fn(Place) -> errs::Place,
    say: bool,
) -> Vec<Msg> {
    let mut gone = Vec::new();
    names.retain_mut(|name| {
        let Some(id) = name.id.as_ref() else {
            return true;
        };
        let task = match snap.by_id(id.as_str()) {
            Ok(task) => task,
            Err(e) => {
                if say {
                    gone.extend(unfound(snap, id.as_str().as_bytes(), &e));
                }
                return false;
            }
        };
        name.typed = task.handle();
        name.id = snap.found_id(task).and_then(errs::Id::new);
        name.source = task.source();
        name.place = Some(place(Place {
            source: task.source(),
            nr: task.nr(),
        }));
        name.shown = None;
        true
    });
    gone
}

/// Whether the write `way` takes off the `dep:` a clause that it `waits`
/// says of, so that `read` holds it; `None` when it neither takes one off
/// nor gives one back.
const fn takes(way: Way, waits: errs::Waits) -> Option<bool> {
    match (way, waits) {
        (Way::Redo, errs::Waits::Now) | (Way::Undo, errs::Waits::NoLonger) => {
            Some(false)
        }
        (Way::Undo, errs::Waits::Now) | (Way::Redo, errs::Waits::NoLonger) => {
            Some(true)
        }
        _ => None,
    }
}

/// The line `name` has in `snap`, where the list shows it.
fn line_in(snap: &Snapshot, name: &errs::Name) -> Option<Vec<u8>> {
    let Some(errs::Place::Written(nr)) = name.place else {
        return None;
    };
    Some(snap.line(snap.at(name.source, nr)?).raw().to_vec())
}

/// What an edit that writes a `dep:` on `id` says when `id` finds no single
/// task in `snap` (`e`): no task, or the lines that share it.
fn unfound(snap: &Snapshot, id: &[u8], e: &errs::Error) -> Vec<Msg> {
    if e.code() == Code::NoTask {
        return vec![e.said().clone()];
    }
    snap.warnings_for(snap.tasks_with_id(id).next()).collect()
}

/// Refines where each line the record `rec` read is in the list its undo
/// `put` left (`lines.pre`, found by text): a line the operation kept or
/// changed goes where `remap` takes the line it wrote; one it took out, to
/// the line the undo put back for it, the nth put back for the nth taken
/// out of the same text, so a twin another writer added is never taken for
/// it.
fn through(
    lines: &mut Lines,
    (rec, put): (&FileRecord, Option<&FileRecord>),
    (source, remap): (Source, &Remap),
) {
    let mut back = HashMap::<&[u8], VecDeque<usize>>::new();
    let added = put.into_iter().flat_map(|p| &p.changes);
    let added = added.filter(|c| c.before.is_empty() && !c.after.is_empty());
    for (c, nr) in added.filter_map(|c| Some((c, c.nr_after?))) {
        back.entry(&c.after).or_default().push_back(nr.index());
    }
    let taken = |c: &&ops::Change| {
        matches!(c.kind, ops::ChangeKind::Removed | ops::ChangeKind::Blanked)
    };
    let mut out = rec.changes.iter().filter(taken).collect::<Vec<_>>();
    out.sort_by_key(|c| c.nr_before);
    for (i, to) in rec.pre_to_post().into_iter().enumerate() {
        let was = to.and_then(|p| lines.post.get(p).copied().flatten());
        let Some(was) = was.and_then(Nr::from_index) else {
            continue;
        };
        if let Some(now) = remap.track(Place { source, nr: was }) {
            lines.pre[i] = Some(now.nr.index());
        }
    }
    for change in out {
        let put_back = back
            .get_mut(change.before.as_slice())
            .and_then(VecDeque::pop_front);
        if let (Some(now), Some(nr)) = (put_back, change.nr_before) {
            lines.pre[nr.index()] = Some(now);
        }
    }
}

/// The places of the lines a record wrote, in file order.
fn touched_by(rec: &UndoRecord) -> Vec<Place> {
    rec.files
        .iter()
        .flat_map(|f| {
            f.changes.iter().filter_map(|c| c.nr_after).map(|nr| Place {
                source: f.source,
                nr,
            })
        })
        .collect()
}

/// The text of the line at `at`, from the side of the record `side`
/// picks; empty when there is none.
fn line_at<'a>(
    rec: &'a UndoRecord,
    at: Place,
    side: impl Fn(&'a FileRecord) -> &'a [Arc<[u8]>],
) -> &'a [u8] {
    let Some(file) = rec.files.iter().find(|f| f.source == at.source) else {
        return &[];
    };
    side(file).get(at.nr.index()).map_or(&[], |line| &**line)
}

/// The lines a record moved between the files, from the lines it wrote
/// and where each stood before.
pub(crate) fn pairs_of(rec: &UndoRecord, touched: &[Touched]) -> Vec<Pair> {
    touched
        .iter()
        .filter_map(|t| {
            let was = t.was.filter(|w| w.source != t.now.source)?;
            let (now, before) = (
                line_at(rec, t.now, FileRecord::post),
                line_at(rec, was, FileRecord::pre),
            );
            let (todo, done) = t.now.source.pick((now, before), (before, now));
            Some(Pair {
                todo: todo.to_vec(),
                done: done.to_vec(),
            })
        })
        .collect()
}

/// The lines a record wrote, each done line with the todo place it came
/// from when it moved there.
fn moves_of(rec: &UndoRecord, pairs: &[Pair]) -> Vec<Touched> {
    let mut origins = (!pairs.is_empty()).then(|| Origins::new(rec, pairs));
    touched_by(rec)
        .into_iter()
        .map(|now| Touched {
            now,
            was: origins
                .as_mut()
                .filter(|_| now.source == Source::Done)
                .and_then(|o| o.of(line_at(rec, now, FileRecord::post))),
        })
        .collect()
}

/// Lines of text.
type Texts<'a> = Vec<&'a [u8]>;

/// Where the todo lines that moved to the done file stood.
struct Origins<'a> {
    /// The todo text paired with a done text, in order.
    todo_of: HashMap<&'a [u8], Texts<'a>>,
    /// The places of the todo lines the record emptied, by their text,
    /// in file order. A place is taken once.
    emptied: HashMap<&'a [u8], VecDeque<Place>>,
}

impl<'a> Origins<'a> {
    fn new(rec: &'a UndoRecord, pairs: &'a [Pair]) -> Self {
        let mut todo_of: HashMap<&[u8], Texts<'_>> = HashMap::new();
        for pair in pairs {
            todo_of.entry(&pair.done).or_default().push(&pair.todo);
        }
        let mut emptied: HashMap<&[u8], VecDeque<Place>> = HashMap::new();
        let todo = rec.files.iter().find(|f| f.source == Source::Todo);
        for change in todo.into_iter().flat_map(|f| &f.changes) {
            if let Some(nr) = change.nr_before
                && change.after.is_empty()
            {
                emptied.entry(&change.before).or_default().push_back(Place {
                    source: Source::Todo,
                    nr,
                });
            }
        }
        Self { todo_of, emptied }
    }

    /// The place of the first todo line the record emptied that was
    /// paired with the done line `text`, if no line took it before.
    fn of(&mut self, text: &[u8]) -> Option<Place> {
        let todos = self.todo_of.get(text)?;
        todos
            .iter()
            .find_map(|todo| self.emptied.get_mut(todo)?.pop_front())
    }
}

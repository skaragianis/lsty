//! The changes of one operation, staged until it has passed every check.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
};

use rustix::fs::Mode as Perm;

use super::{
    Pass,
    env::{Actor, Env},
    finish::closed_as,
    holders::Holders,
    landing::{Landing, list_changed},
    moves::{Halves, Keeps},
    refs::{Landed, Target, find, no_task},
    reopen::reopens_empty,
    result::Passed,
    staged::{LineRef, Mark, Path, Row, StagedFile, scanned},
    step::{Called, step_in, step_of},
};
use crate::{
    dates::Date,
    discover::FileState,
    errs::{
        After, Clause, Code, Error, Field, Fixed, Given, Hint, Msg, Name, Nr,
        Of, Place, Result, Source, Staged, StagedRow, Verb, Words,
    },
    fsio,
    list::{FoundId, Snapshot, State, Task, TaskId, TaskSet},
    todotxt::{Line, share},
};

/// A file written whole: its path, and its bytes with the mode it was
/// read with.
#[derive(Debug)]
pub(super) struct LogFile {
    pub(super) path: PathBuf,
    pub(super) file: fsio::Fetched,
}

/// How a file was read: its permission bits and its stamp, none when it was
/// not there.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Read {
    pub(super) mode: Option<Perm>,
    pub(super) stamp: Option<fsio::Stamp>,
}

/// A write that stopped, settled before the files were read.
#[derive(Debug)]
pub(super) struct Finished {
    /// The lists it renamed: a number the person read in one names no
    /// line now. None when it was given up.
    pub(super) sources: Vec<Source>,
    /// What was said of it.
    pub(super) said: Msg,
}

/// What a target names once it is found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Picked {
    /// A task.
    Task(TaskId),
    /// A blank line: the target is already gone, whichever way it was
    /// blanked. It holds the message that says so.
    Gone(Msg),
}

/// A line the operation is about, and the task it was when marked (none
/// for a line the operation added): a move over a passed copy's line
/// reuses the line, and the task stays the one marked.
#[derive(Clone, Copy, Debug)]
pub(super) struct Primary {
    pub(super) line: LineRef,
    pub(super) was: Option<TaskId>,
}

/// Stages the changes of one operation. Nothing is written until the
/// operation has planned and the rules have passed.
#[derive(Debug)]
pub(super) struct Tx {
    pub(super) snap: Arc<Snapshot>,
    /// How the reading the action was aimed from stands in `snap`: the
    /// only way a line number the person gave reaches it.
    pub(super) landing: Landing,
    pub(super) todo: StagedFile,
    pub(super) done: StagedFile,
    /// The file written first: the one the operation moves lines into, or
    /// the one whose `dep:` tokens follow an id put in place of another.
    pub(super) dest: Option<Source>,
    /// The lines the operation is about; they are reported as tasks.
    primary: Vec<Primary>,
    /// The lines of the operation's own changes, when it says so itself,
    /// as an undo does; otherwise those of its primary tasks.
    pub(super) own: Option<Vec<LineRef>>,
    /// Lines changed as a side effect.
    pub(super) side: Vec<LineRef>,
    /// Lines a move or an undo wrote with the bytes they were read with:
    /// see [`StagedFile::write_over`].
    pub(super) over: Vec<LineRef>,
    /// Whether the step keeps an undo record, the only reader of `over`:
    /// a step notes no line without it.
    pub(super) records: bool,
    /// Lines the operation created as a by-product.
    pub(super) spawned: Vec<LineRef>,
    pub(super) messages: Vec<Msg>,
    /// The messages that tell what a count of the changes cannot, as well
    /// as in `messages`.
    pub(super) notes: Vec<Msg>,
    /// The indices of the messages that report a change made, which
    /// `TODOTXT_VERBOSE` not above 0 leaves out, in ascending order.
    pub(super) reports: Vec<usize>,
    /// The index of the first message of each task `mark_primary` marked,
    /// in ascending order; a line only `push_primary` marked (an add, an
    /// archive, a paste) has none.
    pub(super) heads: Vec<usize>,
    /// The tasks the operation left as they were.
    pub(super) passes: Vec<Passed>,
    /// Messages about an id the operation may remove: the message's
    /// index and the id.
    pub(super) lost: Vec<(usize, Vec<u8>)>,
    /// The new id of the line each replaced id found: a `dep:` on it
    /// follows.
    pub(super) renamed: HashMap<Vec<u8>, FoundId>,
    /// What the moves pair the two halves of a task by.
    pub(super) halves: Halves,
    /// The moved tasks, and the copies they were paired with, whose id is
    /// on yet another line, each with whether its move back found the
    /// identical half.
    pub(super) crowded: Vec<(TaskId, bool)>,
    /// The task the last move took out of its file and the row it went to
    /// in the other ([`Tx::moved_to`]). A note about a task moved follows
    /// its move at once, before any other move.
    sent: Option<(TaskId, LineRef)>,
    /// A file written after the two lists, whole: its path and bytes.
    pub(super) log: Option<LogFile>,
    /// How the todo file and the done file were read.
    pub(super) reads: (Read, Read),
    /// The write that stopped, settled before the files were read.
    pub(super) finished: Option<Finished>,
    /// The list as the staged bytes would leave it, once built. Only
    /// [`Tx::snapshot_after`] sets it, with the states it was built from.
    after: Option<Rebuilt>,
    /// The targets of the call being run, which a hint to repeat it names.
    called: Vec<Target>,
    /// The options of that call, which the hint repeats.
    given: Given,
    /// Who runs it: of an agent, a number its hint names carries a guard.
    pub(super) actor: Actor,
    /// Whether a `do` its hint names, with no option, archives.
    pub(super) archives: bool,
    /// Which lines are the halves of a whole move.
    pub(super) keeps: Keeps,
    /// What answers the questions about ids, once a second is asked since
    /// the list was last built (see [`Tx::with_holders`]).
    pub(super) holders: RefCell<Option<Holders>>,
    /// Whether a question about ids was asked since the list was last
    /// built.
    pub(super) asked: Cell<bool>,
}

/// The list built from staged lines, kept with the states of both files
/// (see [`StagedFile::state`]) so that it is reused only while neither
/// has changed.
#[derive(Debug)]
struct Rebuilt {
    todo: Mark,
    done: Mark,
    snap: Arc<Snapshot>,
}

impl Tx {
    /// The list the staged lines leave now, built once and kept for as
    /// long as neither file has changed. While nothing is staged it is the
    /// list read.
    pub(super) fn snapshot_after(&mut self, env: &Env<'_>) -> Arc<Snapshot> {
        // Read here, so by this clock, and from a todo file that is there.
        let read = self.reads.0.mode.is_some();
        if read && self.todo.writes() + self.done.writes() == 0 {
            return Arc::clone(&self.snap);
        }
        let (todo, done) = (self.todo.state(), self.done.state());
        if let Some(kept) = self
            .after
            .as_ref()
            .filter(|kept| kept.todo == todo && kept.done == done)
        {
            return Arc::clone(&kept.snap);
        }
        self.forget_holders();
        let mut found = env.found.clone();
        if found.state == FileState::Missing {
            // Writing the list made the file.
            found.state = FileState::Exists;
        }
        let snap = Arc::new(Snapshot::build(
            found,
            self.todo.after_file(&self.snap),
            self.done.after_file(&self.snap),
            &env.params(),
        ));
        self.after = Some(Rebuilt {
            todo,
            done,
            snap: Arc::clone(&snap),
        });
        snap
    }

    pub(super) fn new(snap: Snapshot, create: bool) -> Self {
        Self {
            todo: StagedFile::new(Source::Todo, &snap, create),
            done: StagedFile::new(Source::Done, &snap, false),
            snap: Arc::new(snap),
            landing: Landing::same(),
            dest: None,
            primary: Vec::new(),
            own: None,
            side: Vec::new(),
            over: Vec::new(),
            records: false,
            spawned: Vec::new(),
            messages: Vec::new(),
            notes: Vec::new(),
            reports: Vec::new(),
            heads: Vec::new(),
            passes: Vec::new(),
            lost: Vec::new(),
            renamed: HashMap::new(),
            halves: Halves::default(),
            crowded: Vec::new(),
            sent: None,
            log: None,
            reads: (Read::default(), Read::default()),
            finished: None,
            after: None,
            called: Vec::new(),
            given: Given::default(),
            actor: Actor::Human,
            archives: false,
            keeps: Keeps::default(),
            holders: RefCell::default(),
            asked: Cell::new(false),
        }
    }

    pub(super) fn file(&self, source: Source) -> &StagedFile {
        source.pick(&self.todo, &self.done)
    }

    /// Every row of both files whose text is not the one read, with its
    /// place.
    pub(super) fn edited_rows(&self) -> impl Iterator<Item = (LineRef, &Row)> {
        self.rows_where(Row::edited)
    }

    /// Every row of both files that `keep` keeps, with its place: a pass
    /// over each.
    pub(super) fn rows_where(
        &self,
        keep: impl Fn(&Row) -> bool + Copy,
    ) -> impl Iterator<Item = (LineRef, &Row)> {
        [Source::Todo, Source::Done]
            .into_iter()
            .flat_map(move |source| {
                let rows = self.file(source).rows().iter().enumerate();
                rows.inspect(|_| scanned(1))
                    .filter(move |(_, row)| keep(row))
                    .map(move |(index, row)| (LineRef { source, index }, row))
            })
    }

    /// Drops what answers the questions about ids: before the list is
    /// built, and once no rule asks.
    pub(super) fn forget_holders(&mut self) {
        self.holders.get_mut().take();
        self.asked.set(false);
    }

    /// Each file's writes, the todo file's first.
    pub(super) fn writes(&self) -> [u64; 2] {
        [self.todo.writes(), self.done.writes()]
    }

    /// Runs `f`, which writes the row `at` and no other (the order it
    /// may), and files that row in the holders when they held every write
    /// before it.
    pub(super) fn refiled(
        &mut self,
        at: Option<LineRef>,
        f: impl FnOnce(&mut Self),
    ) {
        let before = self.writes();
        #[cfg(test)]
        drop(self.take_touched());
        f(self);
        #[cfg(test)]
        {
            let others = self.take_touched().filter(|&row| Some(row) != at);
            let others: Vec<_> = others.collect();
            assert_eq!(others, [], "a refiled write writes only its own row");
        }
        let mut kept = self.holders.borrow_mut();
        if let Some(held) = kept.as_mut().filter(|held| held.seen == before) {
            if let Some(at) = at {
                self.file_row(held, at);
            }
            held.seen = self.writes();
        }
    }

    /// [`Tx::set_line`], filed in the holders: for a write that asks
    /// again after it.
    pub(super) fn set_line_filed(
        &mut self,
        task: TaskId,
        line: Line,
        path: Path,
    ) {
        let at = self.line_ref(task).ok();
        self.refiled(at, |tx| tx.set_line(task, line, path));
    }

    /// The rows written since the last call, both files.
    #[cfg(test)]
    fn take_touched(&mut self) -> impl Iterator<Item = LineRef> {
        let rows = |source, rows: Vec<usize>| {
            rows.into_iter().map(move |index| LineRef { source, index })
        };
        let todo = rows(Source::Todo, self.todo.take_touched());
        todo.chain(rows(Source::Done, self.done.take_touched()))
    }

    pub(super) fn file_mut(&mut self, source: Source) -> &mut StagedFile {
        source.pick(&mut self.todo, &mut self.done)
    }

    /// The lists as read under the lock.
    pub(super) fn snapshot(&self) -> &Snapshot {
        &self.snap
    }

    /// The task behind `id`, which must come from this transaction.
    pub(super) fn task(&self, id: TaskId) -> Option<&Task> {
        self.snap.task(id)
    }

    /// The line of a task, as read.
    pub(super) fn line(&self, id: TaskId) -> Option<&Line> {
        self.snap.task(id).map(|task| self.snap.line(task))
    }

    /// The line of a task that was resolved a moment ago.
    ///
    /// # Errors
    ///
    /// `no_task` when the task is not in the snapshot, which a resolved
    /// id never is.
    pub(super) fn line_of(&self, id: TaskId) -> Result<&Line> {
        self.line(id).ok_or_else(gone)
    }

    /// The reference to the line of a task.
    pub(super) fn line_ref(&self, id: TaskId) -> Result<LineRef> {
        let task = self.snap.task(id).ok_or_else(gone)?;
        Ok(task.line_ref())
    }

    /// The task as a message names it: by the reference its target used,
    /// or its number, for the command line. The line it is in the list
    /// the write leaves is filled in when the result is built.
    pub(super) fn name(&self, id: TaskId) -> Name {
        match self.line_ref(id) {
            Ok(at) => self.row_name(at),
            Err(_) => Name::new(self.handle(id), Source::Todo, None),
        }
    }

    /// [`Tx::name`] for a clause about the task after the write: its row
    /// is the line a move put it on, when it was archived, which `place_names`
    /// numbers in the list the write leaves.
    pub(super) fn name_sent(&self, id: TaskId) -> Name {
        let name = self.name(id);
        match self.sent.filter(|&(of, _)| of == id) {
            Some((_, to)) => Name {
                row: StagedRow::Row(to),
                source: to.source,
                place: None,
                staged: Staged::Read,
                ..name
            },
            None => name,
        }
    }

    /// Records that a move put the task `id` on the row `to` of the other
    /// file.
    pub(super) fn moved_to(&mut self, id: TaskId, to: LineRef) {
        self.sent = Some((id, to));
    }

    /// How messages name a task: the reference its target used, or its
    /// number.
    pub(super) fn handle(&self, id: TaskId) -> String {
        let Some(task) = self.snap.task(id) else {
            return String::new();
        };
        let row = self.row(task);
        match row.and_then(|r| r.handle.as_ref()) {
            Some(handle) => handle.clone(),
            None => task.handle(),
        }
    }

    /// The line of a task as staged now.
    pub(super) fn current(&self, id: TaskId) -> Option<Line> {
        let task = self.snap.task(id)?;
        let row = self.row(task)?;
        Some(Line::clone(&row.line()))
    }

    fn row(&self, task: &Task) -> Option<&Row> {
        self.row_at(task.line_ref())
    }

    /// The row at `at`.
    pub(super) fn row_at(&self, at: LineRef) -> Option<&Row> {
        self.file(at.source).rows().get(at.index)
    }

    /// The target as the action aimed it, at its line now.
    ///
    /// # Errors
    ///
    /// `expect_mismatch` when the line it names is not there to write.
    pub(super) fn land<'t>(&self, target: &'t Target) -> Result<Landed<'t>> {
        target.land(&self.landing).ok_or_else(list_changed)
    }

    /// The task `target` names now, if it is there to write.
    pub(super) fn task_of(&self, target: &Target) -> Option<&Task> {
        find(&self.snap, &self.land(target).ok()?).ok()?
    }

    /// Whether `target` names a line of the done file that reopening
    /// would leave empty.
    pub(super) fn names_emptied(&self, target: &Target) -> bool {
        // A line of the todo file lands in the todo file.
        if target.source() == Some(Source::Todo) {
            return false;
        }
        #[cfg(test)]
        EMPTIED_ASKED.with(|n| n.set(n.get() + 1));
        self.task_of(target).is_some_and(|task| {
            task.source() == Source::Done
                && reopens_empty(self.snap.line(task))
        })
    }

    /// Finds the task `target` names. A blank line is gone; a line that
    /// is not in the file is `no_task`; a task of the done file is
    /// refused unless the target accepts it.
    pub(super) fn target(&mut self, target: &Target) -> Result<Picked> {
        let landed = self.land(target)?;
        self.picked(&landed)
    }

    /// As [`Self::target`], for a target at its line now.
    pub(super) fn picked(&mut self, landed: &Landed<'_>) -> Result<Picked> {
        let target = landed.target();
        let handle = target.handle();
        let Some(task) = find(&self.snap, landed)? else {
            let (source, nr) = landed.line().unwrap_or((Source::Todo, 0));
            // The line is one of the reading, which `Read` names.
            let place = u32::try_from(nr).ok().and_then(Nr::new);
            let name = Name::new(handle, source, place.map(Place::Read));
            return Ok(Picked::Gone(name.of(Of::Fixed(Fixed::AlreadyGone))));
        };
        if task.source() == Source::Done && !target.archived {
            let name = self.snap.name(task, handle);
            let typed = target.naming(name.clone());
            let hint =
                self.call_step(Verb::Reopen, (task, typed), After::First);
            return Err(closed(&self.snap, task, name, hint));
        }
        let (source, index, id) =
            (task.source(), task.nr().index(), task.task_id());
        if let Some(row) = self.file_mut(source).row_named(index)
            && row.handle.is_none()
        {
            row.handle = Some(handle);
            row.id_typed = target.is_id_typed();
        }
        Ok(Picked::Task(id))
    }

    /// Finds the task `target` names. A blank line is said to be gone and
    /// gives `None`.
    pub(super) fn pick(&mut self, target: &Target) -> Result<Option<TaskId>> {
        match self.target(target)? {
            Picked::Task(id) => Ok(Some(id)),
            Picked::Gone(message) => {
                self.say(message);
                Ok(None)
            }
        }
    }

    /// The task an anchor names: it must be a task of the todo file.
    ///
    /// # Errors
    ///
    /// `no_task` for a blank line or a line that is not there,
    /// `wrong_state` for a task of the done file.
    pub(super) fn anchor(&mut self, anchor: &Target) -> Result<TaskId> {
        let anchor = anchor.clone().current_only();
        match self.target(&anchor)? {
            Picked::Task(id) => Ok(id),
            Picked::Gone(_) => Err(no_task(&anchor)),
        }
    }

    /// Marks the line of a task as one the operation is about.
    pub(super) fn mark_primary(&mut self, id: TaskId) -> Result<()> {
        let line = self.line_ref(id)?;
        self.push_primary(line);
        self.heads.push(self.messages.len());
        Ok(())
    }

    /// Marks `line` as one the operation is about, as the task it is now.
    /// A line can be marked more than once; its row keeps one flag.
    pub(super) fn push_primary(&mut self, line: LineRef) {
        let was =
            self.file_mut(line.source)
                .row_named(line.index)
                .and_then(|row| {
                    row.set_primary(true);
                    row.was()
                });
        self.primary.push(Primary { line, was });
    }

    /// Whether the operation is about the line `at`.
    pub(super) fn is_primary(&self, at: LineRef) -> bool {
        let flagged = self.row_at(at).is_some_and(Row::is_primary);
        #[cfg(test)]
        assert_eq!(flagged, self.listed(at), "primary flag");
        flagged
    }

    /// Whether `at` is in the list of primary lines, by a scan outside
    /// the counters: what the row flags are checked against.
    #[cfg(test)]
    pub(super) fn listed(&self, at: LineRef) -> bool {
        self.primary.iter().any(|p| p.line == at)
    }

    /// The lines the operation is about, each counted as scanned.
    pub(super) fn primaries(
        &self,
    ) -> impl DoubleEndedIterator<Item = &Primary> + ExactSizeIterator {
        self.primary.iter().inspect(|_| scanned(1))
    }

    /// Makes `now` the line the operation is about in place of `old`. A
    /// move goes one way in an operation (todo to done, or done to todo),
    /// so `old` is a line of the file moved from, which only `each_task`
    /// marks, once: clearing its flag leaves no other mark of it (tests
    /// check this).
    pub(super) fn retarget(&mut self, old: LineRef, now: LineRef) {
        if !self.is_primary(old) {
            self.push_primary(now);
            return;
        }
        #[cfg(test)]
        assert_eq!(
            self.primary.iter().filter(|p| p.line == old).count(),
            1,
            "a line retargeted is marked once"
        );
        if let Some(at) = self.primary.iter().rposition(|p| p.line == old) {
            self.primary[at].line = now;
        }
        for (line, on) in [(old, false), (now, true)] {
            if let Some(row) = self.file_mut(line.source).row_named(line.index)
            {
                row.set_primary(on);
            }
        }
    }

    /// The tasks the primary lines were when marked.
    pub(super) fn tasks_before(&self) -> Vec<TaskId> {
        self.primaries().filter_map(|p| p.was).collect()
    }

    /// Runs `each` on every task the targets name, once per task and in
    /// the order given, and marks each as primary. A blank line is said
    /// to be gone and skipped.
    ///
    /// # Errors
    ///
    /// The first error of a target or of `each`.
    pub(super) fn each_task<F>(
        &mut self,
        targets: &[Target],
        given: Given,
        mut each: F,
    ) -> Result<()>
    where
        F: FnMut(&mut Self, TaskId) -> Result<()>,
    {
        let mut seen = TaskSet::default();
        let tasks = self.snap.tasks().len();
        self.call_on(targets, given);
        for target in targets {
            let Some(id) = self.pick(target)? else {
                continue;
            };
            // The other half of a task a move paired is the same task.
            if seen.insert(id, tasks) && !self.halves.paired.contains(id) {
                self.mark_primary(id)?;
                each(self, id)?;
            }
        }
        Ok(())
    }

    /// Notes that the step wrote `lines`; see [`StagedFile::write_over`].
    pub(super) fn write_over(
        &mut self,
        lines: impl IntoIterator<Item = LineRef>,
    ) {
        if !self.records {
            return;
        }
        for line in lines {
            // a line given other bytes is changed already
            let file = self.file_mut(line.source);
            if file.rows()[line.index].as_read() {
                file.write_over(line.index);
                self.over.push(line);
            }
        }
    }

    /// Stages `raw` as the new text of a task. The same text as now
    /// stages nothing.
    pub(super) fn set(
        &mut self,
        id: TaskId,
        raw: impl AsRef<[u8]>,
        path: Path,
    ) {
        let raw = raw.as_ref();
        if let Some(row) = self.changed_row(id, raw, path) {
            row.raw = share(raw);
        }
    }

    /// The row of task `id` when `raw` is not its text, its path raised
    /// to `path`.
    fn changed_row(
        &mut self,
        id: TaskId,
        raw: &[u8],
        path: Path,
    ) -> Option<&mut Row> {
        let task = self.snap.task(id)?;
        let (source, index) = (task.source(), task.nr().index());
        let row = self.file_mut(source).row_mut(index)?;
        if *row.raw == *raw {
            return None;
        }
        row.path = row.path.max(path);
        Some(row)
    }

    /// Drops the parses the rows kept, when every check is done.
    pub(super) fn forget_lines(&mut self) {
        self.todo.forget_lines();
        self.done.forget_lines();
    }

    /// Stages `line` as the new text of a task, keeping the parse for the
    /// checks. The same text as now stages nothing.
    pub(super) fn set_line(&mut self, id: TaskId, line: Line, path: Path) {
        if let Some(row) = self.changed_row(id, line.raw(), path) {
            row.set_line(line);
        }
    }

    /// Stages a task as an empty line that keeps its place.
    pub(super) fn blank(&mut self, id: TaskId) {
        let Some(task) = self.snap.task(id) else {
            return;
        };
        let (source, index) = (task.source(), task.nr().index());
        if let Some(row) = self.file_mut(source).row_mut(index) {
            row.raw = Arc::default();
            row.blanked = true;
        }
    }

    /// Empties the todo-file line `target` names when it holds only
    /// spaces and tabs. It stays a blank line, so it is not a task.
    pub(super) fn clear_spaces(&mut self, target: &Target) {
        let Some((Source::Todo, nr)) =
            self.land(target).ok().and_then(|t| t.line())
        else {
            return;
        };
        let row = usize::try_from(nr - 1)
            .ok()
            .and_then(|index| self.todo.row_mut(index));
        if let Some(row) = row
            && !row.raw.is_empty()
            && Line::is_blank_text(&row.raw)
        {
            row.raw = Arc::default();
            row.blanked = true;
        }
    }

    /// Stages a new line after line `after` of `source`; 0 is the top.
    pub(super) fn insert(
        &mut self,
        source: Source,
        after: usize,
        raw: impl Into<Arc<[u8]>>,
        path: Path,
    ) -> LineRef {
        let index = self.file_mut(source).insert(after, raw.into(), path);
        self.file(source).line_ref(index)
    }

    /// As [`Tx::insert`], a line already parsed, in the todo file.
    pub(super) fn insert_line(
        &mut self,
        after: usize,
        line: Line,
        path: Path,
    ) -> LineRef {
        let index = self.todo.insert(after, line.shared(), path);
        if let Some(row) = self.todo.row_mut(index) {
            row.set_line(line);
        }
        self.todo.line_ref(index)
    }

    /// Stages a new line at the end of `source`.
    pub(super) fn append(
        &mut self,
        source: Source,
        raw: impl Into<Arc<[u8]>>,
        path: Path,
    ) -> LineRef {
        let index = self.file_mut(source).append(raw.into(), path);
        self.file(source).line_ref(index)
    }

    /// Stages tasks, all of one file, after line `after` of it; 0 is the
    /// top.
    pub(super) fn relocate(&mut self, ids: &[TaskId], after: usize) {
        let tasks: Vec<_> =
            ids.iter().filter_map(|&id| self.snap.task(id)).collect();
        let Some(first) = tasks.first() else {
            return;
        };
        let source = first.source();
        let rows: Vec<usize> = tasks.iter().map(|i| i.nr().index()).collect();
        self.file_mut(source).relocate(&rows, after);
    }

    /// Adds a message to the result.
    pub(super) fn say(&mut self, message: impl Into<Msg>) {
        self.messages.push(message.into());
    }

    /// Adds a message that says why a task was left as it was, which
    /// [`Tx::steps_back`] ends with the step `back` from it.
    pub(super) fn pass(
        &mut self,
        id: TaskId,
        (why, due): (Pass, Option<Date>),
        back: bool,
    ) {
        // Every pass is of the task the call is on, the last one marked.
        self.passes.push(Passed {
            at: self.primary.len().saturating_sub(1),
            why,
            message_at: Some(self.messages.len()),
            back,
        });
        let mut said = self.name(id).of(Of::Pass(why, due.map(Into::into)));
        if back {
            said.clauses_mut().reserve(1);
        }
        self.say(said);
    }

    /// Ends what was said of each closed task passed over with the step back
    /// from it, which the person takes on the list `after` the write: there
    /// the task is the one of `tasks` at its place, and each name of the step
    /// is of that list.
    pub(super) fn steps_back(
        &self,
        messages: &mut [Msg],
        tasks: &[TaskId],
        after: &Snapshot,
    ) {
        let (mut opening, keeps) = (after.opening(), Keeps::default());
        for pass in self.passes.iter().filter(|p| p.back) {
            let read = self.primary.get(pass.at).and_then(|p| p.was);
            let read = read.and_then(|id| self.snap.task(id));
            let now = tasks.get(pass.at).and_then(|&t| after.task(t));
            let said = pass.message_at.and_then(|at| messages.get_mut(at));
            let (Some(read), Some(now), Some(said)) = (read, now, said) else {
                continue;
            };
            let by = (&self.actor, self.given);
            let want = (Verb::Reopen, After::First);
            let named = (|| self.name_after(read, after, now), now);
            let asked = (&mut opening, &keeps, by);
            if let Some(hint) = step_in(asked, want, named, None) {
                let mut hint = Clause::from(hint);
                hint.each_name(&mut settle);
                said.clauses_mut().push(hint);
            }
        }
    }

    /// The task `read` as the caller typed it, which is `now` in the list
    /// `after` the write.
    fn name_after(&self, read: &Task, after: &Snapshot, now: &Task) -> Name {
        let name = after.name(now, self.handle(read.task_id()));
        let mut name = self.naming(read.task_id(), name);
        // a number typed is of the list read
        if !name.by_id && read.line_ref() != now.line_ref() {
            name.typed = now.handle();
        }
        name
    }

    /// Takes out the passes that are untrue once the plan is over: a move
    /// of the call went over the line passed over, the copy an interrupted
    /// move left, and left it closed otherwise than the pass says.
    pub(super) fn untrue_passes(&mut self) -> Vec<Passed> {
        let mut passes = std::mem::take(&mut self.passes);
        let untrue = passes.extract_if(.., |pass| {
            let was = self.primary.get(pass.at).and_then(|p| p.was);
            was.filter(|&id| self.halves.paired.contains(id))
                .and_then(|id| self.current(id))
                .is_some_and(|line| closed_as(&line) != pass.why)
        });
        let untrue = untrue.collect();
        self.passes = passes;
        untrue
    }

    /// Adds a message that is also a note.
    pub(super) fn note(&mut self, message: impl Into<Msg>) {
        let message = message.into();
        self.notes.push(message.clone());
        self.say(message);
    }

    /// Adds a message that reports a change made.
    pub(super) fn did(&mut self, message: impl Into<Msg>) {
        self.say(message);
        self.did_last();
    }

    /// Adds a message that reports a change made when `changed`.
    pub(super) fn report(&mut self, changed: bool, message: impl Into<Msg>) {
        if changed {
            self.did(message);
        } else {
            self.say(message);
        }
    }

    /// Takes the last message as a report of a change made.
    pub(super) fn did_last(&mut self) {
        self.reports.push(self.messages.len() - 1);
    }

    /// The error for an edit that would turn a word into a stamp.
    pub(super) fn stamp_word_refusal(&self, id: TaskId) -> Error {
        let handle = self.handle(id);
        stamped(&self.snap, id, &handle, Words::StampWord)
    }
}

/// The error for an id that was resolved a moment ago and is not there.
pub(super) fn gone() -> Error {
    Error::new(Code::NoTask, Fixed::NoSuchTask)
}

/// A `wrong_state` error about `task`, whose `state` field is `state`, with
/// the `hint` of a step that works, if there is one.
pub(super) fn wrong_state(
    snap: &Snapshot,
    task: &Task,
    state: State,
    said: Msg,
    hint: Option<Hint>,
) -> Error {
    Error::new(Code::WrongState, said)
        .with_hint(hint.map_or_default(Msg::from))
        .with_task(snap.ref_of(task))
        .with_field("state", Field::Str(state.as_str().to_owned()))
}

#[cfg(test)]
thread_local! {
    /// How many hints were built, and how many targets were looked up for
    /// a line of the done file that reopening would empty, so that a test
    /// can hold a write that refuses nothing to none of either.
    pub(super) static HINTED: Cell<usize> =
        const { Cell::new(0) };
    pub(super) static EMPTIED_ASKED: Cell<usize> =
        const { Cell::new(0) };
}

/// Counts one hint built (`HINTED`).
pub(super) fn hinted() {
    #[cfg(test)]
    HINTED.with(|n| n.set(n.get() + 1));
}

impl Tx {
    /// Notes `targets` as those of the call, which a hint to repeat it
    /// names, and `given` as its options.
    pub(super) fn call_on(&mut self, targets: &[Target], given: Given) {
        self.called = targets.to_vec();
        self.given = given;
    }

    /// The task `id` as the caller typed it.
    pub(super) fn typed(&self, id: TaskId) -> Name {
        self.naming(id, self.name(id))
    }

    /// `name`, typed as [`Tx::handle`] has it, as the caller typed the task
    /// `id`.
    fn naming(&self, id: TaskId, name: Name) -> Name {
        let row = self.snap.task(id).and_then(|task| self.row(task));
        if !row.is_some_and(|row| row.id_typed) {
            return name;
        }
        let typed = ["id:", &name.typed].concat();
        Name {
            by_id: true,
            ..name.typed(typed)
        }
    }

    /// The refusal of a change to the done or archived `task`.
    pub(super) fn closed(&self, task: &Task) -> Error {
        let id = task.task_id();
        let hint =
            self.call_step(Verb::Reopen, (task, self.typed(id)), After::First);
        closed(&self.snap, task, self.name(id), hint)
    }

    /// The hint of the call that passes for `task` alone, when `want` then
    /// `after` is wanted: nothing is said for a selection, which `want`
    /// would take as a whole ([`step_of`]).
    pub(super) fn step(
        &self,
        task: &Task,
        want: Verb,
        after: After,
    ) -> Option<Hint> {
        let name = self.typed(task.task_id());
        let by = (&self.actor, self.given);
        step_of(
            (&self.snap, &self.keeps, by),
            (want, after),
            (name, task),
            None,
        )
    }

    /// The hint of the call that passes for `refused`, as `name` calls it,
    /// when `want` then `after` is wanted: over every target of the call
    /// that was refused when it is one of them, else of it alone. A
    /// priority goes with each task `pri` names, so its call names only
    /// `refused`.
    pub(super) fn call_step(
        &self,
        want: Verb,
        (refused, name): (&Task, Name),
        after: After,
    ) -> Option<Hint> {
        let alone = matches!(after, After::Priority(_));
        let mut inside = false;
        let mut call: Vec<Called<'_>> = Vec::with_capacity(self.called.len());
        // An agent gives the number of a line of the todo file to `id` alone,
        // which leaves a line there closed: no step names it.
        let human = self.actor.is_human();
        let named =
            |target: &&Target| human || target.source() != Some(Source::Todo);
        for target in self.called.iter().filter(named) {
            if let Some(task) = self.task_of(target) {
                inside |= task.task_id() == refused.task_id();
                call.push((Some(target), task));
            }
            if alone && inside {
                call = vec![(None, refused)];
                break;
            }
        }
        step_of(
            (&self.snap, &self.keeps, (&self.actor, self.given)),
            (want, after),
            (name, refused),
            inside.then_some(call),
        )
    }
}

/// Gives a name taken from the list the write left its line there, for
/// good: its row is one of that list, not a staged one. A name that has
/// its place already keeps it.
fn settle(name: &mut Name) {
    if let StagedRow::Row(at) = std::mem::take(&mut name.row) {
        name.place = Nr::from_index(at.index).map(Place::Written);
    }
}

/// The refusal of a change to a done or archived `task`, which `name`
/// calls as the caller did; `hint` tells how to reopen it, where a step does.
pub(super) fn closed(
    snap: &Snapshot,
    task: &Task,
    name: Name,
    hint: Option<Hint>,
) -> Error {
    let said = task.source().pick(Fixed::IsDone, Fixed::IsArchived);
    wrong_state(snap, task, State::Done, name.of(Of::Fixed(said)), hint)
}

/// The refusal of a text edit that changes a stamp.
pub(super) fn stamped(
    snap: &Snapshot,
    id: TaskId,
    handle: &str,
    hint: impl Into<Msg>,
) -> Error {
    let Some(task) = snap.task(id) else {
        return gone();
    };
    let said = snap
        .name(task, handle.to_owned())
        .of(Of::Fixed(Fixed::StampByText));
    wrong_state(snap, task, task.state(), said, None).with_hint(hint)
}

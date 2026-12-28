//! What a key would do over the tasks it is about: one rule for every key
//! that writes tasks or opens a field on them, and for those with nothing to
//! do in some state, asked by the key itself and by its hint. The core keeps
//! its own checks, for the CLI and for files changed on disk.

use std::cell::LazyCell;

use lsty_core::{
    dates::Date,
    errs::{Did, Notice, Source},
    keys::{Action, Category, Matcher, Mode},
    list::{Snapshot, State, Task, TaskId, TaskSet},
    ops::{Keeps, held_back, reopens_empty},
};

use crate::{
    again::Again,
    cmdline::{NamedRows, split_line},
    field::Field,
    focus::Focus,
    hints,
    history::Step,
    model::{Lost, Model},
    panel::Panel,
    prompt::Kind as PromptKind,
    rows::Row,
};

/// The `lsty` command a key resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Do,
    Wontdo,
    Start,
    Stop,
    Reopen,
    Delete,
    /// `due`, to today.
    Due,
    /// `cycle_priority` and its way back: `pri`, each task from its own.
    Step {
        forward: bool,
    },
}

impl Command {
    /// How the short form of a press that passed tasks over says what it
    /// did, for the commands that can.
    pub(crate) const fn did(self) -> Option<Did> {
        match self {
            Self::Do => Some(Did::Done),
            Self::Wontdo => Some(Did::WontDo),
            Self::Start => Some(Did::Started),
            Self::Stop => Some(Did::Stopped),
            Self::Due => Some(Did::DueToday),
            Self::Reopen | Self::Delete | Self::Step { .. } => None,
        }
    }
}

/// Why a press writes nothing, when the key says so itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No task is open, and some are archived.
    Closed,
    /// Some archived, some open, but for `x` and `T`; or any, for `J` and `K`.
    Archived,
    /// `t`, `T`, `<C-a>` and `<C-x>` on tasks that are all done.
    AllDone,
    /// `x` with no open task, over a done task that reopening would empty;
    /// `dd` over such an archived task beside one it cannot take.
    Emptied,
    /// `t` on todo and done tasks.
    SomeDone,
    /// The key has nothing to work on, and says nothing of its own.
    Quiet,
    /// `J` and `K` in a view that is not in file order.
    Sorted,
    /// `go` on an archived task without an id that finds it; `true` when
    /// it has an id, which says the lines that share it, if any do.
    NoId(bool),
    /// The key has nothing to work on, and says this.
    Says(Notice),
    /// `gD` on tasks that are all due today or done.
    DueToday,
    /// `t` in the window after it stopped tasks whose lines changed since;
    /// `gv`, or a recalled range, when the rows between the ends of the
    /// last selection are not its tasks.
    Changed,
}

/// What a press would do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The key does its work, or says why not: a key that does not write
    /// tasks, or a prompt that may open.
    Applies,
    /// The command runs over the tasks it changes, at least one, and passes
    /// over the rest.
    Resolved(Command),
    /// The press is refused, by the key.
    Refused(Refusal),
    /// The command plans over all the tasks of the list on screen, without
    /// the lock, and says why it writes nothing: it names the blockers or
    /// the task in its message.
    CoreRefuses(Command),
}

impl Answer {
    /// The command a press runs, and whether it writes: none when the key
    /// does its own work or refuses.
    pub(crate) const fn runs(self) -> Option<(Command, bool)> {
        match self {
            Self::Applies | Self::Refused(_) => None,
            Self::CoreRefuses(command) => Some((command, false)),
            Self::Resolved(command) => Some((command, true)),
        }
    }
}

/// What the rule reads of the tasks of a press.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Summary {
    /// The row of the first task.
    lo: usize,
    /// The count it was taken with.
    count: usize,
    total: usize,
    archived: usize,
    /// The archived tasks that reopening would leave with a description:
    /// the ones `del` refuses.
    reopenable: usize,
    /// The done tasks, in either file, that reopening would leave empty,
    /// which only `del` can take.
    emptied: usize,
    todo: usize,
    /// Tasks `gD` would change: not done, and not due today.
    undue: usize,
    doing: usize,
    done: usize,
    blocked_todo: usize,
    /// Open tasks that wait on a task outside the rows, or in a cycle: the
    /// ones `lsty do` refuses, which completes a prerequisite in the rows
    /// first.
    waiting: usize,
    /// Open tasks on a loop, which take no write that leaves them on it.
    looped: usize,
    /// Those of them that `gD` would change.
    looped_undue: usize,
    /// Those of them underway.
    looped_doing: usize,
    /// Whether `reopen` of the done rows leaves a line with the id of one
    /// in the done file, which refuses it.
    held_done: bool,
    /// Whether finishing the open rows, where it archives, leaves one in
    /// the todo file.
    held_open: bool,
}

impl Summary {
    /// One pass over the tasks of `rows`, the first at row `lo`, reading
    /// fields only, but for a task that shares its id. `archives` says
    /// that finishing a task moves it to the done file.
    fn of(
        snap: &Snapshot,
        (today, archives): (Date, bool),
        lo: usize,
        rows: &[Row],
    ) -> Self {
        let mut s = Self {
            lo,
            ..Self::default()
        };
        let keeps = Keeps::default();
        // only a blocker or a twin asks
        let chosen = LazyCell::new(|| {
            let mut set = TaskSet::default();
            for row in rows {
                set.insert(row.id, snap.tasks().len());
            }
            set
        });
        let goes = |id| chosen.contains(id);
        for task in rows.iter().filter_map(|row| snap.task(row.id)) {
            s.total += 1;
            let undue = usize::from(changes_due(task, snap, today));
            s.undue += undue;
            let blocked = usize::from(task.blocked());
            s.count_blocked(snap, (task, undue), goes);
            let emptied = usize::from(emptied(snap, task));
            s.emptied += emptied;
            s.count_held(((snap, &keeps), task), archives, goes);
            match task.state() {
                _ if task.source() == Source::Done => {
                    s.archived += 1;
                    s.reopenable += 1 - emptied;
                }
                State::Todo => {
                    s.todo += 1;
                    s.blocked_todo += blocked;
                }
                State::Doing => s.doing += 1,
                State::Done => s.done += 1,
            }
        }
        s
    }

    /// Counts `task` when it is blocked, as waiting for a task outside the
    /// rows, which are what `goes`, and as on a loop, where `undue` of it is
    /// what `gD` would change.
    fn count_blocked(
        &mut self,
        snap: &Snapshot,
        (task, undue): (&Task, usize),
        goes: impl Fn(TaskId) -> bool,
    ) {
        if !task.blocked() {
            return;
        }
        self.waiting += usize::from(snap.waits_outside(task, goes));
        if task.cycle() {
            self.looped += 1;
            self.looped_undue += undue;
            self.looped_doing += usize::from(task.state() == State::Doing);
        }
    }

    /// Notes that a twin of `task` outside the rows, which are what `goes`,
    /// keeps it in the file the press takes it out of.
    fn count_held(
        &mut self,
        (asked, task): ((&Snapshot, &Keeps), &Task),
        archives: bool,
        goes: impl Fn(TaskId) -> bool,
    ) {
        let goes = |t: &Task| goes(t.task_id());
        if task.state() == State::Done {
            self.held_done = self.held_done
                || held_back(asked, task, Source::Todo, goes) == Some(true);
        } else if archives {
            self.held_open = self.held_open
                || held_back(asked, task, Source::Done, |t| {
                    goes(t) && t.state() != State::Done
                }) == Some(true);
        }
    }
}

/// Whether `task` is done, in either file, and reopening it would leave
/// nothing of its line.
pub(crate) fn emptied(snap: &Snapshot, task: &Task) -> bool {
    task.state() == State::Done && reopens_empty(snap.line(task))
}

impl Model {
    /// The key `action` is: for `.`, the one it repeats, so that a `.` of `p`
    /// is a paste, aimed at a position, and a `.` of `x` writes on its lines.
    pub(crate) fn aimed(&self, action: Action) -> Action {
        match &self.again {
            Some(again) if action == Action::Repeat => again.action(),
            _ => action,
        }
    }

    /// Whether a press of `action` with `count` after keys were `lost`
    /// would write on lines, or act on the tasks of the keys typed: such a
    /// press says the list changed instead.
    pub(crate) fn writes_lost(
        &self,
        action: Action,
        count: usize,
        lost: &Lost,
    ) -> bool {
        let keys = lost.keys().is_some() && action.counts_tasks();
        !lost.is_none()
            && (keys || writes_line(self.aimed(action)))
            && !hints::dim(self.answers_at(count)(action))
    }

    /// What a press with `count` reads.
    pub(crate) fn summary(&self, count: usize) -> Summary {
        let (lo, rows) = match self.selected_rows() {
            Some((lo, hi)) => (lo, self.rows_between(lo, hi)),
            None => self.picked(count),
        };
        let s = self.summary_of(lo, rows);
        Summary { count, ..s }
    }

    /// What a press over `rows`, the first at row `lo`, reads.
    pub(crate) fn summary_of(&self, lo: usize, rows: &[Row]) -> Summary {
        let archives = self.deps.config.auto_archive;
        Summary::of(&self.snap, (self.clock.today(), archives), lo, rows)
    }

    /// The count typed so far; 0 when none, or where a digit is no count.
    pub(crate) fn typed_count(&self) -> usize {
        self.matchers
            .get(&self.key_mode())
            .map_or(0, Matcher::count)
    }

    /// The field that takes the keys now, in the order of `key_mode`.
    fn open_field(&self) -> Option<&Field> {
        self.theme_field()
            .or_else(|| self.help_field())
            .or_else(|| self.line.as_ref().map(|l| &l.field))
            .or_else(|| self.edit.as_ref().map(|d| &d.field))
    }

    /// What the hints ask of the rule, with the count typed so far. A second
    /// summary only with a count, for the keys that do not read it. Over
    /// help or a picker the rule has no say: those keys move there, whatever
    /// lies behind.
    pub(crate) fn answers(&self) -> impl Fn(Action) -> Answer + '_ {
        self.answers_at(self.typed_count())
    }

    /// What the hints would ask with `count` typed. `gx` reads the count
    /// the list holds, for its hint alone: it writes no line. After a
    /// reading, a key about the tasks of a count typed before it that
    /// covers none stays lit, to say the list changed.
    pub(crate) fn answers_at(
        &self,
        count: usize,
    ) -> impl Fn(Action) -> Answer + '_ {
        let ruled = !matches!(self.key_mode(), Mode::Help | Mode::Picker);
        let typed = self.summary(count);
        let one = (count > 1).then(|| self.summary(1));
        let alone = self.visual.is_none() && self.line.is_none();
        let none = alone && self.lost.covers_none(count);
        move |action| {
            if !ruled {
                return Answer::Applies;
            }
            if none && action.counts_tasks() {
                return Answer::Applies;
            }
            if action == Action::Repeat {
                return repeat(self, count);
            }
            let cursor = one.as_ref().filter(|_| !action.reads_count());
            decide(action, self, cursor.unwrap_or(&typed))
        }
    }
}

/// Whether `action` writes on the lines it is about, or opens a field to.
/// `o`, `O`, `p` and `P` take a line as a position only.
pub(crate) const fn writes_line(action: Action) -> bool {
    matches!(action, Action::Repeat)
        || matches!(action.category(), Category::Tasks | Category::Editing)
            && !matches!(
                action,
                Action::Yank
                    | Action::PasteBelow
                    | Action::PasteAbove
                    | Action::OpenLink
                    | Action::InsertBelow
                    | Action::InsertAbove
            )
}

/// Whether `action` opens a field or prompt that writes on its lines at
/// its commit.
pub(crate) fn opens_field(action: Action) -> bool {
    matches!(action.category(), Category::Editing)
        || PromptKind::of(action).is_some()
}

/// `x`: any open task, `lsty do`, which refuses a blocked one; all done,
/// `lsty reopen`, refused when one has nothing to reopen.
const fn complete(s: &Summary) -> Answer {
    if s.todo + s.doing == 0 && s.emptied > 0 {
        Answer::Refused(Refusal::Emptied)
    } else if s.todo + s.doing == 0 && s.held_done {
        Answer::CoreRefuses(Command::Reopen)
    } else if s.todo + s.doing == 0 {
        Answer::Resolved(Command::Reopen)
    } else if s.waiting > 0 || s.held_open {
        Answer::CoreRefuses(Command::Do)
    } else {
        Answer::Resolved(Command::Do)
    }
}

/// `t`: any todo task, `lsty start`, which refuses a done or blocked one
/// and takes over an agent's claim; else any doing, `lsty stop`.
const fn toggle_start(s: &Summary) -> Answer {
    if s.todo == 0 && s.doing == 0 {
        Answer::Refused(Refusal::AllDone)
    } else if s.todo == 0 {
        stop(s)
    } else if s.done > 0 {
        Answer::Refused(Refusal::SomeDone)
    } else if s.blocked_todo > 0 {
        Answer::CoreRefuses(Command::Start)
    } else {
        Answer::Resolved(Command::Start)
    }
}

/// `t` in the window after it stopped these tasks, where it would start
/// them: it puts their claims back, which a blocked task does not refuse.
fn puts_back(m: &Model, s: &Summary) -> bool {
    s.todo > 0
        && s.done == 0
        && m.stopped_over(m.rows_between(s.lo, s.lo + s.total - 1))
            == Some(true)
}

/// The `t` that puts claims back: a step to apply, whose lines still stand
/// in the reading as it left them. Over lines changed since, the press
/// writes nothing and says so without the lock.
fn rewinds(m: &Model, top: Option<&Step>) -> bool {
    top.is_some_and(|top| top.lands(&m.snap))
}

/// `stop`, bound by a user: `lsty stop`, which says so when none is underway.
const fn stop(s: &Summary) -> Answer {
    if s.doing == 0 || s.looped_doing > 0 {
        Answer::CoreRefuses(Command::Stop)
    } else {
        Answer::Resolved(Command::Stop)
    }
}

/// `T`: any open task, `lsty wontdo`.
const fn wontdo(s: &Summary) -> Answer {
    if s.todo + s.doing > 0 && s.held_open {
        Answer::CoreRefuses(Command::Wontdo)
    } else if s.todo + s.doing > 0 {
        Answer::Resolved(Command::Wontdo)
    } else {
        Answer::Refused(Refusal::AllDone)
    }
}

/// `gD`: any task not done and not due today.
const fn due_today(s: &Summary) -> Answer {
    if s.undue == 0 {
        Answer::Refused(Refusal::DueToday)
    } else if s.looped_undue > 0 {
        Answer::CoreRefuses(Command::Due)
    } else {
        Answer::Resolved(Command::Due)
    }
}

/// Whether `gD` changes `task`: it is not done, and not due today already.
pub(crate) fn changes_due(task: &Task, snap: &Snapshot, today: Date) -> bool {
    let due = || snap.line(task).tags().due.and_then(Date::parse);
    task.state() != State::Done && due() != Some(today)
}

/// `<C-a>` and `<C-x>`: a step is never already there, and `lsty pri`
/// refuses a done task; over done tasks alone the key says `x` reopens
/// them.
const fn step(s: &Summary, forward: bool) -> Answer {
    let command = Command::Step { forward };
    if s.todo + s.doing == 0 {
        Answer::Refused(Refusal::AllDone)
    } else if s.done > 0 || s.looped > 0 {
        Answer::CoreRefuses(command)
    } else {
        Answer::Resolved(command)
    }
}

/// `J` and `K`: a task to move, the file's order, nothing archived, and a
/// todo row to move past, at row `past`.
fn moving(m: &Model, s: &Summary, past: Option<usize>) -> Answer {
    let past = past.and_then(|at| m.rows.get(at));
    if s.total == 0 {
        Answer::Refused(Refusal::Quiet)
    } else if m.sorted() {
        Answer::Refused(Refusal::Sorted)
    } else if s.archived > 0 {
        Answer::Refused(Refusal::Archived)
    } else {
        let todo_row = past.is_some_and(|row| row.source != Source::Done);
        quiet(todo_row)
    }
}

/// A key that does its work, or says `why` not.
const fn lit_if(lit: bool, why: Refusal) -> Answer {
    if lit {
        Answer::Applies
    } else {
        Answer::Refused(why)
    }
}

/// A key that does its work, or does nothing and says nothing.
const fn quiet(lit: bool) -> Answer {
    lit_if(lit, Refusal::Quiet)
}

/// `gc`: lit while the filter text, which every panel pick writes into,
/// is there to clear.
fn clear_filters(m: &Model) -> Answer {
    lit_if(!m.search.is_empty(), Refusal::Says(Notice::NoFilters))
}

/// `*`: lit while the cursor task has a project or context to filter by.
fn filter_like_cursor(m: &Model) -> Answer {
    lit_if(m.like_cursor().is_some(), Refusal::Says(Notice::NoTags))
}

/// A dependent of an archived task needs an id that finds it.
fn insert_dependent(m: &Model) -> Answer {
    let no_id = m.cursor_task().filter(|task| {
        task.source() == Source::Done && m.snap.found_text(task).is_none()
    });
    let has_id = no_id.is_some_and(|task| m.snap.id_text(task).is_some());
    lit_if(no_id.is_none(), Refusal::NoId(has_id))
}

/// `.`: as the key it repeats over the tasks it stored or the count typed over
/// them, whose word it does not take. `J` and `K` take a distance, not tasks.
/// Nothing to repeat says nothing. `typed` is the count typed.
fn repeat(m: &Model, typed: usize) -> Answer {
    let Some(again) = &m.again else {
        return Answer::Refused(Refusal::Quiet);
    };
    let s = m.summary(repeats_over(again, typed));
    // `.` ends the window of `t` before it runs, so it starts them anew.
    let back = again.action() == Action::ToggleStart && puts_back(m, &s);
    let answer = if back {
        toggle_start(&s)
    } else {
        decide(again.action(), m, &s)
    };
    match answer {
        Answer::Resolved(_) => Answer::Applies,
        answer @ (Answer::Applies
        | Answer::Refused(_)
        | Answer::CoreRefuses(_)) => answer,
    }
}

/// How many tasks `.` repeats `again` over: the count typed, else the one
/// it stored; one for a key whose count is not a number of tasks.
pub(crate) fn repeats_over(again: &Again, typed: usize) -> usize {
    let one =
        matches!(again, Again::Task { action, .. } if !action.reads_count());
    if one { 1 } else { again.count(typed) }
}

/// Whether `action` has nothing to move over, select or show: no task
/// beside the list, or a panel with no entries.
fn nothing_to_move(action: Action, m: &Model, s: &Summary) -> bool {
    let beside_list = s.total == 0 && m.focus == Focus::List;
    let empty = m.focused_panel().is_some_and(|p| p.entries.is_empty());
    (beside_list && action == Action::EnterVisual)
        || (action.is_motion() && (beside_list || empty))
}

/// `t` that puts a claim back: the step it rewinds must still be there.
fn put_back_answer(m: &Model) -> Answer {
    if rewinds(m, m.hist.undo.last()) {
        Answer::Resolved(Command::Start)
    } else {
        Answer::Refused(Refusal::Changed)
    }
}

/// `gv`: lit while the tasks of the last selection are all shown, as one run
/// and as they were; dim, with a reason, when not or none was ever made.
fn reselect_visual(m: &Model) -> Answer {
    m.last_visual_rows()
        .map_or_else(Answer::Refused, |_| Answer::Applies)
}

/// Whether the command line holds a recalled range with a command after it,
/// outside a selection: it takes the last selection, as `gv` does.
fn recalls_range(m: &Model) -> bool {
    let Some(line) = &m.line else { return false };
    let rest = split_line(line.field.text());
    m.visual.is_none() && rest.is_some_and(|r| !r.trim().is_empty())
}

/// `<C-o>`: lit while a place is left to go back to; dim, with a reason,
/// when none is.
fn jump_back_answer(m: &Model) -> Answer {
    lit_if(m.has_jump_back(), Refusal::Says(Notice::NoJumpBack))
}

/// Whether the open field, if any, would change by `action`.
fn field_acts(m: &Model, action: Action) -> bool {
    m.open_field().is_none_or(|f| f.acts(action))
}

/// Whether the command line, if open, has a candidate to complete with.
fn has_candidates(m: &Model) -> bool {
    m.line.as_ref().is_none_or(|l| !l.no_candidates)
}

/// Whether the candidate popup, if shown, has another to step to.
fn can_step(m: &Model) -> bool {
    m.popup().is_none_or(|p| p.cands.len() > 1)
}

/// `<C-w>p`: lit while a box is left to go back to.
fn focus_last(m: &Model) -> Answer {
    lit_if(
        m.focus_after(Action::FocusLast).is_some(),
        Refusal::Says(Notice::NoBox),
    )
}

/// Running the command line: one with a recalled range takes the last
/// selection, as `gv` does, and is lit as `gv` is; any other always runs.
fn execute(m: &Model) -> Answer {
    if !recalls_range(m) {
        return Answer::Applies;
    }
    match m.named_rows() {
        NamedRows::Rows(..) | NamedRows::Lost => Answer::Applies,
        NamedRows::Refused(why) => Answer::Refused(why),
    }
}

/// `go`: lit when the task has as many links as the count typed; the panel
/// opens the link it has selected.
fn open_link(m: &Model, s: &Summary) -> Answer {
    if s.total == 0 {
        return Answer::Refused(Refusal::Quiet);
    }
    let wanted = if m.focus == Focus::Detail { 1 } else { s.count };
    let lit = m.cursor_links().len() >= wanted.max(1);
    lit_if(lit, Refusal::Says(Notice::NoLink))
}

/// What a press of `action` over the tasks of `s` would do. Every action is
/// named, so a new one does not compile until it is decided. An archived
/// task refuses every key that writes or opens a field on it, except `x` on
/// archived tasks alone and `go` on one with an id.
#[expect(clippy::too_many_lines, reason = "every action is listed")]
pub(crate) fn decide(action: Action, m: &Model, s: &Summary) -> Answer {
    let rule: fn(&Summary) -> Answer = match action {
        action if nothing_to_move(action, m, s) => {
            return Answer::Refused(Refusal::Quiet);
        }
        Action::ToggleEntry => return quiet(
            m.focused_panel().is_some_and(|p| !p.entries.is_empty()),
        ),
        Action::Fold => return quiet(
            m.focused_panel().and_then(Panel::to_fold).is_some(),
        ),
        Action::Unfold => return quiet(
            m.focused_panel().and_then(Panel::to_unfold).is_some(),
        ),
        Action::MoreLines => return quiet(m.can_add_line()),
        Action::FewerLines => return quiet(m.lines_shown() > 1),
        Action::DefaultLines => return quiet(m.can_default_lines()),
        Action::ClearFilters => return clear_filters(m),
        Action::FocusLeft
        | Action::FocusDown
        | Action::FocusUp
        | Action::FocusRight
        | Action::FocusList
        | Action::FocusDetail
        | Action::FocusProjects
        | Action::FocusContexts
        | Action::FocusFilters => {
            return quiet(m.focus_after(action).is_some());
        }
        Action::FilterLikeCursor => return filter_like_cursor(m),
        Action::FocusLast => return focus_last(m),
        Action::ToggleWindowOnly => return quiet(m.can_window_only()),
        Action::ReselectVisual => return reselect_visual(m),
        Action::Execute => return execute(m),
        Action::JumpBack => return jump_back_answer(m),
        Action::ToggleStart if puts_back(m, s) => return put_back_answer(m),
        Action::ToggleComplete => complete,
        Action::ToggleStart => toggle_start,
        Action::Stop => stop,
        Action::Wontdo => wontdo,
        Action::Delete => |_| Answer::Resolved(Command::Delete),
        Action::CyclePriority => |s| step(s, true),
        Action::CyclePriorityBack => |s| step(s, false),
        Action::DueToday => due_today,
        Action::SetDue
        | Action::AddTag
        | Action::RemoveTag
        | Action::EditDescription
        | Action::EditAppend
        | Action::EditLineStart
        | Action::ChangeDescription
        | Action::InsertPrerequisite => |_| Answer::Applies,
        Action::InsertDependent => return insert_dependent(m),
        Action::Yank => return quiet(s.total > 0),
        Action::MoveTaskDown => return moving(m, s, Some(s.lo + s.total)),
        Action::MoveTaskUp => return moving(m, s, s.lo.checked_sub(1)),
        Action::OpenLink => return open_link(m, s),
        Action::Undo => {
            let lit = m.kept.is_some() || !m.hist.undo.is_empty();
            return lit_if(lit, Refusal::Says(Notice::NoUndo));
        }
        Action::Redo => {
            let lit = !m.hist.redo.is_empty();
            return lit_if(lit, Refusal::Says(Notice::NoRedo));
        }
        Action::Repeat => return repeat(m, s.count),
        Action::DeleteChar
        | Action::DeleteWordBack
        | Action::DeleteWordForward
        | Action::DeleteToStart
        | Action::DeleteToEnd => return quiet(field_acts(m, action)),
        Action::CompleteNext | Action::CompletePrev => {
            return quiet(has_candidates(m));
        }
        Action::Next | Action::Prev => return quiet(can_step(m)),
        // These always apply.
        Action::CursorDown
        | Action::CursorUp
        | Action::GoTop
        | Action::GoBottom
        | Action::HalfPageDown
        | Action::HalfPageUp
        | Action::PageDown
        | Action::PageUp
        | Action::ScrollDown
        | Action::ScrollUp
        | Action::CentreView
        | Action::TopView
        | Action::BottomView
        | Action::GoViewTop
        | Action::GoViewMiddle
        | Action::GoViewBottom
        | Action::InsertBelow
        | Action::InsertAbove
        // What is pasted is known only by running the clipboard's program.
        | Action::PasteBelow
        | Action::PasteAbove
        | Action::Search
        | Action::UndoFilter
        | Action::CycleSort
        | Action::ToggleSidebar
        | Action::ToggleDetail
        | Action::EnterVisual
        | Action::ExitVisual
        | Action::SwapVisual
        | Action::FocusNext
        | Action::FocusPrev
        | Action::SelectAndJump
        | Action::CommandLine
        | Action::Help
        | Action::Quit
        | Action::Commit
        | Action::Cancel
        | Action::CursorRowUp
        | Action::CursorRowDown
        | Action::CursorLeft
        | Action::CursorRight
        | Action::WordBack
        | Action::WordForward
        | Action::LineStart
        | Action::LineEnd
        | Action::Accept
        | Action::Close
        | Action::NextLink
        | Action::PrevLink
        | Action::HistoryPrev
        | Action::HistoryNext => return Answer::Applies,
    };
    if s.total == 0 {
        quiet(action == Action::InsertPrerequisite)
    } else if reaches_rule(action, s) {
        rule(s)
    } else {
        refused_over_archived(action, s)
    }
}

/// Whether the rule of the press decides: no archived row is in the way,
/// or the press reaches only open rows, or is the `del` of lines nothing
/// is left to reopen of.
fn reaches_rule(action: Action, s: &Summary) -> bool {
    let open = s.todo + s.doing > 0;
    let on_open = action == Action::ToggleComplete || action == Action::Wontdo;
    s.archived == 0
        || (action == Action::Delete && s.reopenable == 0)
        || (open && on_open)
}

/// The answer for a press an archived row stops, or `x` over archived
/// rows alone, which reopens them, or over any with nothing to reopen.
fn refused_over_archived(action: Action, s: &Summary) -> Answer {
    let reopens = s.archived == s.total || s.emptied > 0;
    if action == Action::Delete && s.emptied > 0 {
        Answer::Refused(Refusal::Emptied)
    } else if s.todo + s.doing > 0 {
        Answer::Refused(Refusal::Archived)
    } else if action == Action::ToggleComplete && reopens {
        complete(s)
    } else {
        Answer::Refused(Refusal::Closed)
    }
}

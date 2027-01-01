//! The keys that write: each one runs the single command it resolves to,
//! as the human.

use std::{
    borrow::Cow,
    cell::{Cell, OnceCell},
    collections::HashMap,
    slice::from_ref,
};

use lsty_cli::{Inline, Places};
use lsty_core::{
    dates::Clock,
    errs::{
        self, Clause, Code, Count, Did, Fixed, Msg, Notice, Nr, Of, Reach,
        Role, Screen, Show, Shown, Source, Tasks,
    },
    keys::Action,
    list::{Claim, Snapshot, Task, TaskId},
    ops::{
        self, ClaimOpts, DoOpts, Env, FileRecord, Outcome, Pass, PriPair,
        Target, UndoRecord, Unmarked, reopens,
    },
    todotxt::{Line, Priority},
};

use crate::{
    again::Again,
    focus::Focus,
    hint::Hint,
    history::{Heard, Step, StepId, pairs_of},
    live::same_state,
    messages::{self, Tone},
    model::{Lost, Model},
    press::{self, Answer, Command, Refusal},
    prompt::summarize,
    rows::Row,
    track::{Moves, Place, Stepped, Touched, Wrote, place_of, vanished},
};

/// The file a write stopped before, which stands as it was read.
pub(crate) struct Stands<'a> {
    pub(crate) file: &'a FileRecord,
    /// Where each line it was to hold is, once asked for.
    lines: OnceCell<HashMap<Nr, Nr>>,
}

impl<'a> Stands<'a> {
    fn of(record: &'a UndoRecord) -> Option<Self> {
        let source = record.unwritten?;
        let file = record.files.iter().find(|f| f.source == source)?;
        Some(Self {
            file,
            lines: OnceCell::new(),
        })
    }

    pub(crate) const fn source(&self) -> Source {
        self.file.source
    }

    /// Where the line at `at` of the list the write was to leave is in the
    /// one that stands; `None` for a line it was to put in, or the blank of
    /// one it was to take out.
    pub(crate) fn place(&self, at: Place) -> Option<Place> {
        if at.source != self.file.source {
            return Some(at);
        }
        let lines = self.lines.get_or_init(|| {
            let to = self.file.pre_to_post().into_iter().enumerate();
            to.filter(|&(_, to)| !vanished(self.file, to))
                .filter_map(|(i, to)| Some((to?, Nr::from_index(i)?)))
                .collect()
        });
        let nr = *lines.get(&at.nr)?;
        Some(Place { nr, ..at })
    }

    /// Whether the file holds a line that the write was to change.
    pub(crate) fn holds_more(&self) -> bool {
        self.file.changes.iter().any(|c| c.nr_before.is_some())
    }

    /// How many lines the files were to hold, which hold `now`.
    pub(crate) fn planned(&self, now: usize) -> usize {
        now - self.file.pre().len() + self.file.post().len()
    }
}

/// Names a task by its place in the list shown, or in `was` when the write
/// removed it; a task with no row by its `id:`, else its line, and by its
/// line in a clause that says its id. The clause that says where a task
/// went (archived or moved) is left out when it shows at the row it had.
pub(crate) struct Namer<'a> {
    model: &'a Model,
    /// The row shown of each task of the list, read once a name asks for
    /// one.
    now: OnceCell<Vec<usize>>,
    was: &'a Places,
}

impl Namer<'_> {
    /// The row a task of `source` at `place` is shown at.
    fn row(
        &self,
        source: Source,
        place: Option<errs::Place>,
    ) -> Option<usize> {
        match place? {
            errs::Place::Written(nr) => {
                let model = self.model;
                let now = self.now.get_or_init(|| rows_by_task(model));
                let task = model.snap.at(source, nr)?;
                let i = *now.get(task.task_id().index())?;
                model.rows.get(i).map(|_| model.place(i))
            }
            errs::Place::Read(nr) => {
                self.was.get(&Place { source, nr }).copied()
            }
        }
    }

    /// Names the task of `name` (by its id only `by_id`).
    pub(crate) fn name(&self, name: &mut errs::Name, by_id: bool) {
        let model = self.model;
        // A task the write only adds is the field open for it.
        let shown = match name.place {
            None if model.new_field() => Shown::Row(model.field_at() + 1),
            place => self
                .row(name.source, place)
                .map_or_else(|| unshown(&model.snap, name, by_id), Shown::Row),
        };
        name.shown = Some(shown);
    }

    /// `msg` with each task named.
    pub(crate) fn msg(&self, mut msg: Msg) -> Msg {
        // a task that shows at the row it had did not go anywhere
        let stays = |m: Moved<'_>| {
            let from = self.row(m.from.0, Some(m.from.1));
            from.is_some() && from == self.row(m.to.source, m.to.place)
        };
        if moved(&msg).is_some_and(stays) {
            msg.unmove();
        }
        // `id:t001 is id:t001` would not say which task it is
        let by_id = !matches!(msg.clause(), Some(Clause::Of(_, Of::IsId(..))));
        msg.show(|name| self.name(name, by_id));
        msg
    }
}

/// The row `model` shows each task of its list at, past the rows for
/// none.
fn rows_by_task(model: &Model) -> Vec<usize> {
    let mut now = vec![usize::MAX; model.snap.tasks().len()];
    for (i, row) in model.rows.iter().enumerate() {
        if let Some(at) = now.get_mut(row.id.index()) {
            *at = i;
        }
    }
    now
}

/// What a write gives, out of which `attempt` takes what it says first.
pub(crate) trait Noted {
    /// What a write that did `outcome` gives.
    fn wrote(outcome: Outcome) -> Self;

    /// Takes out what the write says first: of a write that stopped,
    /// which it settled.
    fn take_note(&mut self) -> Option<Msg>;
}

impl Noted for Outcome {
    fn wrote(outcome: Outcome) -> Self {
        outcome
    }

    fn take_note(&mut self) -> Option<Msg> {
        Self::take_note(self)
    }
}

impl Noted for Inline {
    fn wrote(outcome: Outcome) -> Self {
        Self::Wrote(Box::new(outcome))
    }

    fn take_note(&mut self) -> Option<Msg> {
        match self {
            Self::Wrote(outcome) => outcome.take_note(),
            Self::Read(_) => None,
        }
    }
}

/// Whether the words of the refusal `why` over `tasks` name `x`.
fn names_x(why: Refusal, tasks: &[TaskId]) -> bool {
    match why {
        Refusal::AllDone => true,
        Refusal::Closed | Refusal::Archived | Refusal::NoId(_) => {
            tasks.len() == 1
        }
        Refusal::Quiet
        | Refusal::Changed
        | Refusal::Sorted
        | Refusal::Says(_)
        | Refusal::Emptied
        | Refusal::DueToday
        | Refusal::SomeDone => false,
    }
}

impl Model {
    /// Does a task action over the task under the cursor, or `count`
    /// tasks from it.
    pub(crate) fn act(&mut self, action: Action, count: usize) -> bool {
        let answer = self.answers_at(count)(action);
        let ids = self.tasks_of(count);
        if let Answer::Refused(why) = answer {
            self.refuse(why, &ids);
            return false;
        }
        let again = self.count_for(count, ids.len());
        let toggles = action == Action::ToggleStart;
        let stops = matches!(answer.runs(), Some((Command::Stop, _)));
        let back = toggles && !stops && self.just_stopped(count);
        let selected = self.visual.is_some();
        let ran = self.ending(&ids, |m| {
            if back {
                m.put_back()
            } else {
                m.answered(answer, &ids, selected)
            }
        });
        if ran {
            self.again = Some(Again::Task {
                action,
                count: again,
            });
            if toggles && stops {
                self.remember_stop();
            }
        }
        ran
    }

    /// Does what `answer` says over `tasks`. Tells whether a write ran.
    fn answered(
        &mut self,
        answer: Answer,
        tasks: &[TaskId],
        selected: bool,
    ) -> bool {
        let Some((command, passes)) = answer.runs() else {
            return false;
        };
        let aimed = selected.then(|| self.targets_of(tasks));
        let aimed = aimed.unwrap_or_default();
        let mut result = self.run_over((command, !passes), &aimed, tasks);
        let mut left = Left::default();
        if let Ok((outcome, _)) = &mut result {
            if passes {
                left = Left::of(outcome);
            }
            summarize(outcome, aimed.len());
        }
        // A completion goes on below its press, not to a task it passed over.
        let cursor = self.cursor;
        if !left.why.is_empty()
            && matches!(command, Command::Do | Command::Wontdo)
        {
            self.cursor = (cursor + tasks.len()).min(self.rows.len() - 1);
        }
        // The messages that say where a task went are no line of the count.
        let moves = result.as_ref().map_or(0, |(outcome, _)| {
            outcome.said().iter().filter(|m| moved(m).is_some()).count()
        });
        let reworded = self.rewords(&left);
        let Some(said) = self.settle(result, reworded).filter(|_| passes)
        else {
            self.message.tone = Tone::Alert;
            self.cursor = cursor;
            return false;
        };
        if let Some(did) = command.did().filter(|_| reworded) {
            // A selection keeps the whole message.
            let head = (!selected)
                .then(|| shortened(said.len() - moves, &left, did))
                .flatten();
            self.reword(&said, head, left.tail());
        }
        self.scroll();
        true
    }

    /// Runs `command` over `tasks`, `dry` or to write, as a key does.
    fn run_over(
        &self,
        (command, dry): (Command, bool),
        aimed: &[Target],
        tasks: &[TaskId],
    ) -> errs::Result<(Outcome, Clock)> {
        self.attempt(|env| {
            let env = Env {
                aimed,
                dry,
                unmarked: Unmarked::PassOver,
                ..env.clone()
            };
            self.perform(&env, command, tasks)
        })
    }

    /// Whether the message of the write under way counts the tasks it passed
    /// over: that of one that stopped is not put up.
    fn rewords(&mut self, left: &Left) -> bool {
        !left.why.is_empty() && self.live.halted.get_mut().is_none()
    }

    /// Adds `tail`, the count of the tasks that were already as asked, to
    /// the message of a write, whose lines `head` takes the place of when
    /// there is one.
    pub(crate) fn reword(
        &mut self,
        said: &[Msg],
        head: Option<Msg>,
        tail: Vec<Msg>,
    ) {
        // Passed over, every task: the count is all there is to say.
        if said.is_empty() {
            return self.message.put(tail, false);
        }
        let mut new = head.map_or_else(|| said.to_vec(), |head| vec![head]);
        new.extend(tail);
        self.message.reword(said.len(), new);
    }

    /// Takes what an operation did, or shows why it did not run. Gives
    /// the messages shown, when `keep`, once the operation ran.
    pub(crate) fn settle(
        &mut self,
        result: errs::Result<(Outcome, Clock)>,
        keep: bool,
    ) -> Option<Vec<Msg>> {
        match result {
            Ok((outcome, clock)) => Some(self.adopt(outcome, clock, keep)),
            Err(e) => {
                self.fail(&e);
                None
            }
        }
    }

    /// The references to the lines of `tasks`, which [`Model::attempt`]
    /// aims from the reading the list shows.
    pub(crate) fn targets_of(&self, tasks: &[TaskId]) -> Vec<Target> {
        let mut targets = Vec::with_capacity(tasks.len());
        let tasks = tasks.iter().filter_map(|id| self.snap.task(*id));
        targets.extend(tasks.map(|task| {
            Target::at(task.source(), i64::from(task.nr().get()))
        }));
        targets
    }

    /// Runs `run` over an environment of the current files, as the
    /// human, aimed from the reading the list shows; the clock is the one
    /// it used. What it says first, of a write that stopped, is taken out
    /// of what it gives, for the status line to put first. A write that
    /// stopped after it wrote is one that ran, on what stands of it; its
    /// error and the files read again are shown once the input is over.
    pub(crate) fn attempt<T: Noted>(
        &self,
        run: impl FnOnce(&Env<'_>) -> errs::Result<T>,
    ) -> errs::Result<(T, Clock)> {
        let clock = self.clock_now()?;
        // A reading of an earlier refusal in this input is out of date.
        self.live.read.take();
        let mut env = Env::new(self.snap.found(), &self.deps.config, &clock);
        env.create = true;
        env.record_undo = true;
        env.cancel = self.cancel.clone();
        env.ids = self.deps.ids.as_ref();
        env.aim = Some(&self.snap);
        let read = Cell::new(None);
        env.read_back = Some(&read);
        let stopped = Cell::new(None);
        env.stopped = Some(&stopped);
        #[cfg(any(test, feature = "fuzzing"))]
        {
            env.would_back = Some(&self.live.would);
        }
        #[cfg(test)]
        if let Some(hooks) = self.live.hooks {
            env.hooks = hooks;
        }
        let ran = run(&env);
        if let Some(snap) = read.take() {
            self.live.read.set(Some((snap, clock.clone())));
        }
        let mut ran = match (ran, stopped.take()) {
            (Err(e), Some(outcome)) => {
                self.live.halted.set(Some(e));
                Ok(T::wrote(outcome))
            }
            (ran, _) => ran,
        };
        let note = match &mut ran {
            Ok(done) => done.take_note(),
            Err(e) => e.note().is_some().then(|| e.take_note()).flatten(),
        };
        if note.is_some() {
            self.live.lead.set(note);
        }
        Ok((ran?, clock))
    }

    /// Runs `command` over `tasks`.
    pub(crate) fn perform(
        &self,
        env: &Env<'_>,
        command: Command,
        tasks: &[TaskId],
    ) -> errs::Result<Outcome> {
        let targets = self.targets_of(tasks);
        let claim = ClaimOpts::default();
        match command {
            Command::Do => ops::finish(env, &targets, DoOpts::default()),
            Command::Wontdo => {
                let opts = DoOpts {
                    wontdo: true,
                    ..DoOpts::default()
                };
                ops::finish(env, &targets, opts)
            }
            Command::Start => ops::start(env, &targets, ClaimOpts::default()),
            Command::Stop => ops::stop(env, &targets, claim),
            Command::Due => {
                ops::due(env, &targets, &env.clock.today().to_string())
            }
            Command::Reopen => ops::reopen(env, &targets, claim),
            Command::Delete => ops::del(env, &targets, claim),
            Command::Step { forward } => {
                let last = self.deps.config.priority_range;
                let tasks = tasks.iter().filter_map(|id| self.snap.task(*id));
                let pairs = tasks.zip(targets).map(|(task, target)| {
                    let now = self.snap.line(task).effective_priority();
                    PriPair {
                        target,
                        priority: stepped(now, last, forward),
                    }
                });
                ops::pri(env, &pairs.collect::<Vec<_>>())
            }
        }
    }

    /// Takes the files an operation wrote as the state shown, keeps its
    /// undo record and shows its messages, which it gives back when `keep`.
    pub(crate) fn adopt(
        &mut self,
        outcome: Outcome,
        clock: Clock,
        keep: bool,
    ) -> Vec<Msg> {
        self.adopt_then((outcome, clock), keep, |_, _| ())
    }

    /// `adopt`, running `then` once the list is installed and before the
    /// messages name its rows.
    pub(crate) fn adopt_then(
        &mut self,
        (mut outcome, clock): (Outcome, Clock),
        keep: bool,
        then: impl FnOnce(&mut Self, Option<(&UndoRecord, StepId)>),
    ) -> Vec<Msg> {
        // Why it stopped is said in place of what it did.
        let halted = self.live.halted.get_mut().is_some();
        let rows = if halted {
            Places::default()
        } else {
            self.lines()
        };
        let was = self.accept_from(rows, outcome.read(), &clock);
        if outcome.no_op() {
            let msgs = outcome.take_said();
            then(self, None);
            let said = self.put_said(msgs.clone(), &was, keep);
            self.live.no_op = Some((msgs, self.message.count()));
            return said;
        }
        let touched = touched(&outcome);
        let step = self.hist.new_step();
        let made = step_of(&mut outcome, step, &touched);
        let record = made.as_ref().map(|made| &made.rec);
        let msgs = outcome.take_said();
        let (snap, touched, stands) = self.stands(outcome, touched, record);
        let wrote = record.map(|record| Wrote {
            record,
            touched: &touched,
            step: Stepped::New(step),
            stands,
        });
        let from = self.cursor_place();
        let landed = self.land(snap, clock, wrote.as_ref());
        then(self, record.map(|record| (record, step)));
        let msgs = if halted { Vec::new() } else { msgs };
        let said = self.put_said(msgs, &was, keep);
        if !landed {
            self.stick_cursor(&touched, from);
        }
        if !halted {
            self.keep_sticky(&touched);
        }
        self.hist.record(made);
        said
    }

    /// Puts up `msgs` as `placed` says them, a warning about the text a
    /// write was given first and in the warning tone: the status line then
    /// gives it the whole width, before the line it echoes. Gives them back
    /// as put up when `keep`, else none.
    fn put_said(
        &mut self,
        mut msgs: Vec<Msg>,
        was: &Places,
        keep: bool,
    ) -> Vec<Msg> {
        let warns = |m: &Msg| {
            m.clauses().iter().any(|c| {
                matches!(
                    c,
                    Clause::Of(
                        _,
                        Of::FirstCounts(_) | Of::NotDates(_) | Of::NotValid(_)
                    )
                )
            })
        };
        msgs.sort_by_key(|m| !warns(m));
        if msgs.first().is_some_and(warns) {
            self.message.tone = self.message.tone.max(Tone::Warning);
        }
        let said = self.placed(msgs, was);
        let kept = if keep { said.clone() } else { Vec::new() };
        self.message.put(said, self.visual.is_some());
        kept
    }

    /// Shows `read`, the list an operation read under the lock, when it is
    /// not the one shown. Gives the rows its lines had on the screen at the
    /// press, which a message names a task's earlier row by; a line the
    /// screen did not show as that task has none, whatever row it has in
    /// `read`.
    pub(crate) fn accept_read(
        &mut self,
        read: &Snapshot,
        clock: &Clock,
    ) -> Places {
        self.accept_from(self.lines(), read, clock)
    }

    /// `accept_read`, where the lines had `rows` at the press.
    pub(crate) fn accept_from(
        &mut self,
        rows: Places,
        read: &Snapshot,
        clock: &Clock,
    ) -> Places {
        if read.serial() == self.snap.serial() {
            return rows;
        }
        let follow = |rows: Places| -> Places {
            let moves = Moves::new(&self.snap, read, None);
            let at = |(place, row)| Some((moves.follow(place)?, row));
            // most stay: a map that grows places them all again
            let mut now = Places::with_capacity(rows.len());
            now.extend(rows.into_iter().filter_map(at));
            now
        };
        // `accept` works the moves out again: not both held at once.
        let was = if rows.is_empty() { rows } else { follow(rows) };
        self.accept(Cow::Borrowed(read), clock.clone());
        was
    }

    /// Shows a reading: of the watch, or the one an operation made under
    /// the lock, so that its write lands as on that reading. One that finds
    /// what is shown may still be the first to show a stopped write whole.
    pub(crate) fn accept(&mut self, snap: Cow<'_, Snapshot>, clock: Clock) {
        if same_state(&snap, &self.snap) {
            return self.read_as_shown();
        }
        self.live.shown.busy = false;
        self.settle_steps(Some(&snap));
        self.install(snap.into_owned(), clock, None);
        self.live.landed = false;
    }

    /// Takes in that the files were read and are as the list shown has them.
    pub(crate) fn read_as_shown(&mut self) {
        self.live.shown.busy = false;
        self.settle_steps(None);
        self.live.landed = false;
    }

    /// Settles the steps whose write stopped by `read`, or by the list shown,
    /// and has the last yank follow them.
    fn settle_steps(&mut self, read: Option<&Snapshot>) {
        if let Some(whole) = self.hist.seen(read.unwrap_or(&self.snap)) {
            self.settle_owed();
            self.live.landed = self.finish_links(whole);
        }
        let unmade = self.hist.unmade(read.unwrap_or(&self.snap));
        if !unmade.is_empty() {
            self.settle_owed();
        }
        for step in unmade {
            self.unmake_links(step);
        }
        // before the write of the same key takes its room
        self.end_unmaking();
    }

    /// The list to show of the write of `record`, and where the lines of
    /// `touched` are in it: the one it was to leave, but for a write that
    /// stopped before one of the files the one that stands, and that file.
    /// When another program wrote since ([`Outcome::alone`]) the one it was
    /// to leave is shown first and what stands as an outside edit of it.
    pub(crate) fn stands<'a>(
        &mut self,
        outcome: Outcome,
        touched: Vec<Touched>,
        record: Option<&'a UndoRecord>,
    ) -> (Snapshot, Vec<Touched>, Option<Stands<'a>>) {
        let alone = record.filter(|_| outcome.alone());
        let stands = alone.and_then(Stands::of);
        let after = outcome.into_after();
        let read = self.live.read.get_mut().take_if(|_| stands.is_some());
        let (Some(stands), Some((now, _))) = (stands, read) else {
            return (after, touched, None);
        };
        self.live.stood = Some(Vec::new());
        drop(after);
        let stood = |t: Touched| {
            let now = stands.place(t.now)?;
            Some(Touched { now, ..t })
        };
        let touched = touched.into_iter().filter_map(stood).collect();
        (now, touched, Some(stands))
    }

    /// Names the tasks of the message of a refusal, while it shows, and
    /// the lines of its hint, by their places in the list shown, which is
    /// the one the core read.
    pub(crate) fn name_refusal(&mut self) {
        let (mut said, hint) = std::mem::take(&mut self.live.refused);
        if said.is_none() && hint.is_none() {
            return;
        }
        // one that names no task is up as it is to be
        let bare = |(said, _): &mut (Msg, _)| said.names_mut().is_empty();
        let bare = hint.is_none() && said.as_mut().is_some_and(bare);
        let count = self.message.count();
        let said = said.map(|(said, c)| (c == count).then_some(said));
        if said.is_some() {
            self.release_sticky();
        }
        let said = said.flatten();
        if bare || self.message.text().is_none() {
            return;
        }
        let places = self.lines();
        let mut said = said.map_or_else(
            || self.message.said().to_vec(),
            |said| self.placed([said], &places),
        );
        said.extend(hint.map(|hint| self.hint_tail(&hint, places)));
        self.message.rename(said, self.over_selected());
    }

    /// Whether a refusal is of the tasks selected: a `:` line typed without
    /// the range does not run over them, so its hint is not aimed at them.
    fn over_selected(&self) -> bool {
        self.visual.is_some() && !self.live.unranged
    }

    /// Names the tasks of a message of a write that changed nothing by the
    /// rows left once the rows kept in sight went (`left`), if it still
    /// shows, and gives its hints the keys from where the write left the
    /// person: a selection it was over stays.
    pub(crate) fn rename_no_op(&mut self, left: bool) {
        let Some((msgs, count)) = self.live.no_op.take() else {
            return;
        };
        if self.message.count() == count && self.message.text().is_some() {
            if left {
                let said = self.placed(msgs, &self.lines());
                self.message.put(said, self.visual.is_some());
            }
            // one passed over is of one task, never aimed at the selection
            let keys = self.keys_before(false);
            if keys != errs::Before::default() {
                self.message.key(keys);
            }
        }
    }

    /// The place each shown task has, by its line: the number its row has in
    /// the column.
    pub(crate) fn lines(&self) -> Places {
        let rows = self.rows.iter().enumerate();
        rows.map(|(i, row)| (row.place(), self.place(i))).collect()
    }

    /// `msgs` with each task named by its place in the list shown, or in
    /// `was` when the write removed it ([`Namer`]).
    pub(crate) fn placed(
        &self,
        msgs: impl IntoIterator<Item = Msg>,
        was: &Places,
    ) -> Vec<Msg> {
        let namer = self.namer(was);
        msgs.into_iter().map(|msg| namer.msg(msg)).collect()
    }

    /// Names tasks by their places in the list shown, or in `was` when the
    /// write removed them.
    pub(crate) fn namer<'a>(&'a self, was: &'a Places) -> Namer<'a> {
        Namer {
            model: self,
            now: OnceCell::new(),
            was,
        }
    }

    /// Whether the rule refuses `action` over the tasks of `count`, having
    /// said why.
    pub(crate) fn refused(&mut self, action: Action, count: usize) -> bool {
        let Answer::Refused(why) = self.answers_at(count)(action) else {
            return false;
        };
        let tasks = self.tasks_of(count);
        self.refuse(why, &tasks);
        true
    }

    /// Says why a press over `tasks` writes nothing: in the error style when
    /// a task stands in the way, else as a plain message.
    pub(crate) fn refuse(&mut self, why: Refusal, tasks: &[TaskId]) {
        if why == Refusal::Changed {
            return self.look_again(Fixed::ListChanged);
        }
        // the step is said of the rows left once the message shows
        self.release_sticky();
        let Some(said) = self.refusal_said(why, tasks) else {
            return;
        };
        let warns = matches!(why, Refusal::Sorted | Refusal::Says(_));
        self.message.tone = if warns { Tone::Warning } else { Tone::Alert };
        let over = self.over_selected();
        self.message.put(vec![Clause::Screen(said).into()], over);
    }

    /// What a refused press over `tasks` says: none where it says nothing, or
    /// where an error said it.
    fn refusal_said(
        &mut self,
        why: Refusal,
        tasks: &[TaskId],
    ) -> Option<Screen> {
        // `x`, which these words would name, refuses a row with nothing to
        // reopen, a twin and a loop, too
        if names_x(why, tasks) {
            if tasks.iter().any(|id| self.empties(*id)) {
                return Some(self.emptied(tasks));
            }
            if self.stays_closed(tasks) {
                return None;
            }
        }
        let archived = Screen::Notice(Notice::SomeArchived);
        Some(match why {
            Refusal::Quiet | Refusal::Changed => return None,
            Refusal::Sorted => {
                let name = self.sort.name().to_owned();
                Screen::Sorted(name, self.keys_before(false))
            }
            Refusal::Says(notice) => Screen::Notice(notice),
            Refusal::Emptied => self.emptied(tasks),
            Refusal::Closed | Refusal::Archived => {
                self.named(tasks, Screen::Archived, archived)
            }
            Refusal::NoId(has_id) => {
                let said = self.no_id(tasks, has_id);
                said.map_err(|twins| self.fail(&twins)).ok()?
            }
            Refusal::AllDone => {
                let all = Screen::AllDone(self.reach(tasks));
                self.named(tasks, Screen::Closed, all)
            }
            Refusal::DueToday => Screen::Notice(Notice::DueToday),
            Refusal::SomeDone => Screen::Notice(Notice::SomeDone),
        })
    }

    /// The words of why no id finds the task pressed, or the error of the
    /// lines that share it.
    fn no_id(
        &self,
        tasks: &[TaskId],
        has_id: bool,
    ) -> Result<Screen, errs::Error> {
        let task = tasks.first().and_then(|id| self.snap.task(*id));
        let one = match task.and_then(|task| self.snap.twins_error(task)) {
            Some(e) => return Err(e),
            None if has_id => Screen::IdFindsNone,
            None => Screen::NoId,
        };
        let some = Screen::Notice(Notice::SomeArchived);
        Ok(self.named(tasks, one, some))
    }

    /// Whether `x` refuses the closed `tasks`, for another line with the id
    /// of one or a loop one would be on, having said so: words that name `x`
    /// would be untrue. It is tried only where the list does not prove that
    /// it goes through.
    fn stays_closed(&mut self, tasks: &[TaskId]) -> bool {
        if reopens(&self.snap, tasks) {
            return false;
        }
        let tried = self.run_over((Command::Reopen, true), &[], tasks);
        tried.map_err(|e| self.fail(&e)).is_err()
    }

    /// Whether the task is done, with nothing to reopen.
    fn empties(&self, id: TaskId) -> bool {
        let task = self.snap.task(id);
        task.is_some_and(|task| press::emptied(&self.snap, task))
    }

    /// The refusal of `x` or `dd` over `tasks`, naming by their places the
    /// ones with nothing to reopen.
    fn emptied(&self, tasks: &[TaskId]) -> Screen {
        let of: Vec<_> = tasks
            .iter()
            .copied()
            .filter(|id| self.empties(*id))
            .collect();
        let places = self.lines();
        let shown = of.iter().filter_map(|id| self.snap.task(*id));
        let shown = shown.map(|task| self.shown_as(task, &places));
        Screen::Emptied(shown.collect(), self.reach(&of))
    }

    /// `task` by its row, or by its words when no row shows it.
    fn shown_as(&self, task: &Task, places: &Places) -> Shown {
        let words = || Shown::Words(messages::words_of(self.snap.line(task)));
        places
            .get(&place_of(task))
            .map_or_else(words, |&at| Shown::Row(at))
    }

    /// How a message leads to a key on the tasks `of` it names, and on no
    /// other. The key acts on the tasks selected, on those that `gv` selects
    /// once the `:` line is closed, or on the cursor's; on none where a panel
    /// with no tasks has the focus.
    fn reach(&self, of: &[TaskId]) -> Reach {
        let acts = matches!(self.focus, Focus::List | Focus::Detail);
        let is = |rows: &[Row]| acts && rows.iter().map(|r| &r.id).eq(of);
        let again = || {
            let last =
                self.on_colon().then(|| self.last_visual_rows().ok())?;
            last.map(|(a, c)| (a.min(c), a.max(c)))
        };
        let picked = self.selected_rows().or_else(again);
        if picked.is_some_and(|(lo, hi)| is(self.rows_between(lo, hi))) {
            return Reach::Key(self.keys_before(true));
        }
        let keys = self.keys_before(false);
        if self.rows.get(self.cursor).is_some_and(|r| is(from_ref(r))) {
            return Reach::Key(keys);
        }
        let places = self.lines();
        let row =
            |id: &TaskId| places.get(&place_of(self.snap.task(*id)?)).copied();
        let rows: Option<Vec<_>> = of.iter().map(row).collect();
        rows.map_or(Reach::Away, |rows| Reach::Rows(keys, rows))
    }

    /// A refusal: `one` of the name of a lone task, `many` of several (or
    /// of one the reading no longer holds). The task is named by its row,
    /// or by its words when it is archived: it has no row number in the
    /// todo file.
    fn named(
        &self,
        tasks: &[TaskId],
        one: fn(Shown, Reach) -> Screen,
        many: Screen,
    ) -> Screen {
        let lone = match tasks {
            [id] => self.snap.task(*id),
            _ => None,
        };
        let Some(task) = lone else {
            return many;
        };
        let todo = task.source() == Source::Todo;
        let places = if todo {
            self.lines()
        } else {
            Places::default()
        };
        one(self.shown_as(task, &places), self.reach(tasks))
    }

    /// Shows a refusal of the keys in the error style.
    pub(crate) fn alert(&mut self, said: impl Into<Msg>) {
        self.message.tone = Tone::Alert;
        self.message.say(said);
    }

    /// Shows that the list changed under what was under way, in the error
    /// style, in the words `said`.
    pub(crate) fn look_again(&mut self, said: impl Into<Msg>) {
        self.message.tone = Tone::Alert;
        self.message.look_again(said);
    }

    /// Shows a warning, or a refusal that is no error.
    pub(crate) fn warn(&mut self, said: impl Into<Msg>) {
        self.message.tone = Tone::Warning;
        self.message.say(said);
    }

    /// Shows why an operation did not run, followed by what to do about it
    /// when the error says; one refused on lines that changed also ends a
    /// selection, and one that says so asks to look again.
    pub(crate) fn fail(&mut self, e: &errs::Error) {
        if e.code() == Code::ExpectMismatch {
            self.exit_visual();
            self.lost = Lost::default();
        }
        let said = if e.code() == Code::LockTimeout {
            Clause::Screen(Screen::Busy(self.base_name())).into()
        } else {
            e.said().clone()
        };
        if let Some(Clause::Said(Fixed::ListChanged)) = said.clauses().last() {
            self.look_again(said);
        } else {
            self.alert(said);
        }
        // Its names are lines of the list the core refused against, which
        // `show_read` names them by once it is shown; a failure names none.
        let failure = |c: &Clause| {
            matches!(
                c,
                Clause::Fail(_) | Clause::Stopped(..) | Clause::Pending(..)
            )
        };
        let named = !e.said().clauses().iter().all(failure);
        let said = named.then(|| (e.said().clone(), self.message.count()));
        self.live.refused = (said, Hint::of(e));
    }

    /// What follows the message of a refusal: `hint`, its twins whose id
    /// may change named by `places` or by what keeps them out of the list.
    /// The keys before a command close the field of a new task, whose row
    /// goes: those below it have the place they are left at.
    pub(crate) fn hint_tail(&self, hint: &Hint, mut places: Places) -> Msg {
        if self.new_field() {
            let below = self.field_at() + 1;
            for at in places.values_mut() {
                *at -= usize::from(*at > below);
            }
        }
        let places = &places;
        let scope = self.scope();
        let task = |at: &errs::At| self.snap.at(at.source, at.nr);
        let said = |msg: &Msg| {
            let mut named = self.placed([msg.clone()], places);
            named.pop().unwrap_or_default()
        };
        let keys = self.keys_before(false);
        let show = |at: Option<&errs::At>| {
            at.and_then(task).map_or_else(
                || Show::new(keys, false, Vec::new()),
                |t| scope.shown_by(&self.snap, t, keys),
            )
        };
        let aimed = self.over_selected().then(|| self.keys_before(true));
        hint.tail((places, keys, aimed), show, said)
    }
}

/// What a press left of the tasks the core passed over, and of those it
/// changed.
#[derive(Default)]
pub(crate) struct Left {
    /// Why each task was passed over.
    pub(crate) why: Vec<Pass>,
    /// How many tasks it changed.
    changed: usize,
    /// Whether none of those was an agent's: taking a claim over has one
    /// line, which a count would lose.
    plain: bool,
}

impl Left {
    /// Takes the passes out of `outcome`.
    pub(crate) fn of(outcome: &mut Outcome) -> Self {
        let why = outcome.take_passes();
        let read = outcome.read();
        let tasks = || outcome.before().iter().filter_map(|id| read.task(*id));
        Self {
            why,
            changed: outcome.before().len(),
            plain: !tasks().any(|t| t.claim() == Claim::Agent),
        }
    }

    /// The count of the tasks passed over, for each reason.
    pub(crate) fn tail(&self) -> Vec<Msg> {
        let mut why = self.why.clone();
        why.sort();
        let part = |run: &[Pass]| {
            Count::Tasks(run.len(), Tasks::Passed(run[0])).into()
        };
        why.chunk_by(|a, b| a == b).map(part).collect()
    }
}

/// What the message of a write becomes when some tasks were already as
/// asked, before the count of those: a count of the changed ones where one
/// of its `lines` says each. `did` is what the command did to each.
fn shortened(lines: usize, left: &Left, did: Did) -> Option<Msg> {
    (left.plain && lines == left.changed)
        .then(|| Count::Tasks(left.changed, Tasks::Did(did)).into())
}

/// Where a task went: the task before the write, and the name that says
/// where it is after.
struct Moved<'a> {
    /// The task as the message names it before the write.
    from: (Source, errs::Place),
    to: &'a errs::Name,
}

/// The step `id` of the write `outcome`, about the lines `touched`; none
/// when it has nothing to undo.
fn step_of(
    outcome: &mut Outcome,
    id: StepId,
    touched: &[Touched],
) -> Option<Step> {
    let record = outcome.take_undo()?;
    let pairs = pairs_of(touched, [outcome.read(), outcome.after()]);
    Some(Step::new(id, record, said_again(outcome), pairs))
}

/// What a step says again of what `outcome` said, by the role of each
/// message ([`Msg::role`]): each change, and each note on one, which a
/// redo alone says again unless it is a head (the first message of a task
/// the write ran on, the first of all when it did not run on them one by
/// one). No other note: not one of a task the write passed over, nor one
/// of a claim.
fn said_again(outcome: &Outcome) -> Vec<Heard> {
    let heads = outcome
        .heads()
        .first()
        .map_or(&[0][..], |_| outcome.heads());
    let mut said = Vec::new();
    for (at, msg) in outcome.said().iter().enumerate() {
        let head = heads.binary_search(&at).is_ok();
        let (kept, redo_only) = match msg.role() {
            Role::Line => (true, false),
            Role::Redone => (!is_claim(msg), !head),
            Role::Note | Role::Renewed => (false, false),
        };
        if kept {
            said.push(Heard {
                msg: msg.clone(),
                redo_only,
            });
        }
    }
    said
}

/// Whether `msg` is a note of a claim, which an undo or a redo says as
/// its own write changed it (`claimed::changed`), never from its step.
fn is_claim(msg: &Msg) -> bool {
    matches!(msg.clause(), Some(Clause::Of(_, Of::Claim(..))))
}

/// What a message that says where a task went names: an archived task, or a
/// move, an undone or redone one too.
fn moved(msg: &Msg) -> Option<Moved<'_>> {
    let clause = msg.clause()?;
    if let Clause::Archived(_, Some(at)) = clause {
        return Some(Moved {
            from: at.from?,
            to: at,
        });
    }
    let Clause::Moved {
        first,
        second: Some(second),
        ..
    } = clause
    else {
        return None;
    };
    Some(Moved {
        from: (first.source, first.place?),
        to: second,
    })
}

/// The lines the operation was about, each with the place it stands in
/// now and, when it can be paired, the place it stood in when read. An
/// added line has no entry in `before` and a removed one none in
/// `tasks`; when the counts differ no `was` is kept.
fn touched(outcome: &Outcome) -> Vec<Touched> {
    let now = places(outcome.after(), outcome.tasks());
    let was = places(outcome.read(), outcome.before());
    let paired = now.len() == was.len();
    now.into_iter()
        .enumerate()
        .map(|(i, now)| Touched {
            now,
            was: was.get(i).copied().filter(|_| paired),
        })
        .collect()
}

/// The places the tasks of `ids` have in `snap`.
pub(crate) fn places(snap: &Snapshot, ids: &[TaskId]) -> Vec<Place> {
    ids.iter()
        .filter_map(|id| snap.task(*id))
        .map(place_of)
        .collect()
}

/// How a message names a task no row shows (see `Snapshot::unplaced`), by
/// its id only `by_id`; one a refused write would have added by its words,
/// as no row or line of a file is the one it would have taken; else as the
/// command line does when it has no line.
fn unshown(snap: &Snapshot, name: &errs::Name, by_id: bool) -> Shown {
    let nr = name.place.map(errs::Place::nr);
    let added = name.added().map(Line::parse);
    snap.unplaced(name.source, nr, name.id.as_ref().filter(|_| by_id))
        .or_else(|| Some(Shown::Words(messages::words_of(&added?))))
        .unwrap_or_else(|| Shown::Typed(name.typed.clone()))
}

/// The priority after `cur` in the cycle none, `last`, … A, none when
/// `forward` (raising), or the other way round (lowering). One past
/// `last` goes to `last` when raised and to none when lowered.
pub(crate) fn stepped(
    cur: Option<Priority>,
    last: Priority,
    forward: bool,
) -> Option<Priority> {
    let letter = cur.map(Priority::letter);
    let next = match (letter, forward) {
        (None, true) => Some(last.letter()),
        (Some(c), true) if c > last.letter() => Some(last.letter()),
        (Some(c), true) => Some(c - 1),
        (None, false) => Some(Priority::A.letter()),
        (Some(c), false) if c >= last.letter() => None,
        (Some(c), false) => Some(c + 1),
    };
    next.and_then(Priority::new)
}

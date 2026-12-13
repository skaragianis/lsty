//! The keys that write: each one runs the single command it resolves to,
//! as the human.

use std::cell::Cell;

use lsty_cli::Places;
use lsty_core::{
    dates::Clock,
    errs::{
        self, Clause, Code, Count, Did, Fixed, Msg, Notice, Nr, Of, Screen,
        Shown, Source, Tasks,
    },
    keys::Action,
    list::{Claim, Snapshot, TaskId},
    ops::{
        self, ClaimOpts, DoOpts, Env, Outcome, Pass, PriPair, Target, Unmarked,
    },
    todotxt::Priority,
};

use crate::{
    hint::Hint,
    history::{Again, Heard, pairs_of},
    messages::{self, Tone},
    model::{Lost, Model},
    press::{self, Answer, Command, Refusal},
    prompt::summarize,
    track::{Moves, Place, Touched, Wrote, place_of},
};

/// A task an action is about, as the list showed it.
#[derive(Clone)]
pub(crate) struct Chosen {
    source: Source,
    nr: Nr,
    priority: Option<Priority>,
    /// Done, with nothing to reopen.
    emptied: bool,
}

impl Chosen {
    /// The reference to the line, which [`Model::attempt`] aims from the
    /// reading the list shows.
    pub(crate) fn target(&self) -> Target {
        Target::at(self.source, i64::from(self.nr.get()))
    }
}

impl Model {
    /// Does a task action over the task under the cursor, or `count`
    /// tasks from it.
    pub(crate) fn act(&mut self, action: Action, count: usize) -> bool {
        let answer = self.answers_at(count)(action);
        let ids = self.tasks_of(count);
        let tasks = self.chosen(&ids);
        if let Answer::Refused(why) = answer {
            self.refuse(why, &tasks);
            return false;
        }
        let again = self.count_for(count, tasks.len());
        let toggles = action == Action::ToggleStart;
        let stops = answer == Answer::Resolved(Command::Stop);
        let back = toggles && !stops && self.just_stopped(count);
        let selected = self.visual.is_some();
        let ran = self.ending(&ids, |m| {
            if back {
                m.put_back()
            } else {
                m.answered(answer, &tasks, selected)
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
        tasks: &[Chosen],
        selected: bool,
    ) -> bool {
        let Some((command, passes)) = answer.runs() else {
            return false;
        };
        let aimed: Vec<Target> = tasks
            .iter()
            .filter(|_| selected)
            .map(Chosen::target)
            .collect();
        let mut left = Left::default();
        let result = self.attempt(|env| {
            let env = Env {
                aimed: &aimed,
                dry: !passes,
                unmarked: Unmarked::PassOver,
                ..env.clone()
            };
            let mut outcome = self.perform(&env, command, tasks)?;
            if passes {
                left = Left::of(&mut outcome);
            }
            if selected {
                summarize(&mut outcome, tasks.len());
            }
            Ok(outcome)
        });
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
        let Some(said) = self.settle(result).filter(|_| passes) else {
            self.message.tone = Tone::Alert;
            self.cursor = cursor;
            return false;
        };
        if let Some(did) = command.did().filter(|_| !left.why.is_empty()) {
            // A selection keeps the whole message.
            let head = (!selected)
                .then(|| shortened(said.len() - moves, &left, did))
                .flatten();
            self.reword(&said, head, left.tail());
        }
        self.scroll();
        true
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
    /// the messages shown when the operation ran.
    pub(crate) fn settle(
        &mut self,
        result: errs::Result<(Outcome, Clock)>,
    ) -> Option<Vec<Msg>> {
        match result {
            Ok((outcome, clock)) => Some(self.adopt(outcome, clock)),
            Err(e) => {
                self.fail(&e);
                None
            }
        }
    }

    pub(crate) fn chosen(&self, ids: &[TaskId]) -> Vec<Chosen> {
        ids.iter()
            .filter_map(|id| {
                let task = self.snap.task(*id)?;
                let line = self.snap.line(task);
                Some(Chosen {
                    source: task.source(),
                    nr: task.nr(),
                    priority: line.effective_priority(),
                    emptied: press::emptied(&self.snap, task),
                })
            })
            .collect()
    }

    /// Runs `run` over an environment of the current files, as the
    /// human, aimed from the reading the list shows; the clock is the one
    /// it used.
    pub(crate) fn attempt<T>(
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
        let ran = run(&env);
        if let Some(snap) = read.take() {
            self.live.read.set(Some((snap, clock.clone())));
        }
        Ok((ran?, clock))
    }

    /// Runs `command` over `tasks`.
    pub(crate) fn perform(
        &self,
        env: &Env<'_>,
        command: Command,
        tasks: &[Chosen],
    ) -> errs::Result<Outcome> {
        let targets: Vec<Target> = tasks.iter().map(Chosen::target).collect();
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
                let pairs =
                    tasks.iter().zip(targets).map(|(task, target)| PriPair {
                        target,
                        priority: stepped(task.priority, last, forward),
                    });
                ops::pri(env, &pairs.collect::<Vec<_>>())
            }
        }
    }

    /// Takes the files an operation wrote as the state shown, keeps its
    /// undo record and shows its messages, which it gives back.
    pub(crate) fn adopt(
        &mut self,
        outcome: Outcome,
        clock: Clock,
    ) -> Vec<Msg> {
        self.adopt_then(outcome, clock, |_| ())
    }

    /// `adopt`, running `then` once the list is installed and before the
    /// messages name its rows.
    pub(crate) fn adopt_then(
        &mut self,
        mut outcome: Outcome,
        clock: Clock,
        then: impl FnOnce(&mut Self),
    ) -> Vec<Msg> {
        let was = self.accept_read(outcome.read(), &clock);
        let msgs = outcome.said().to_vec();
        let heads = said_again(&outcome);
        if outcome.no_op() {
            then(self);
            let said = self.put_said(&msgs, &was);
            self.live.no_op = Some((msgs, self.message.count()));
            return said;
        }
        let touched = touched(&outcome);
        let record = outcome.take_undo();
        let snap = outcome.into_after();
        let wrote = record.as_ref().map(|record| Wrote {
            record,
            touched: &touched,
            undone: false,
        });
        let from = self.cursor_place();
        let landed = self.install(snap, clock, wrote.as_ref());
        if let Some(record) = &record {
            self.keep_links(record);
        }
        then(self);
        let said = self.put_said(&msgs, &was);
        if !landed {
            self.stick_cursor(&touched, from);
        }
        self.keep_sticky(&touched);
        // Any write empties redo, one with nothing to undo too.
        self.hist.redo.clear();
        if let Some(record) = record {
            let pairs = pairs_of(&record, &touched);
            let said = heard(&msgs, &heads);
            self.hist.record(record, said, pairs);
        }
        said
    }

    /// Puts up `msgs` as `placed` says them, a warning about the text a
    /// write was given first and in the warning tone: the status line then
    /// gives it the whole width, before the line it echoes.
    fn put_said(&mut self, msgs: &[Msg], was: &Places) -> Vec<Msg> {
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
        let mut msgs = msgs.to_vec();
        msgs.sort_by_key(|m| !warns(m));
        if msgs.first().is_some_and(warns) {
            self.message.tone = self.message.tone.max(Tone::Warning);
        }
        let said = self.placed(&msgs, was);
        self.message.put(said.clone(), self.visual.is_some());
        said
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
        if read.serial() == self.snap.serial() {
            return self.lines();
        }
        let moves = Moves::new(&self.snap, read, None, &[]);
        let at =
            |(place, row): (Place, usize)| Some((moves.follow(place)?, row));
        let was = self.lines().into_iter().filter_map(at).collect();
        self.accept(read.clone(), clock.clone());
        was
    }

    /// Names the tasks of the message of a refusal, while it shows, and
    /// the lines of its hint, by their places in the list shown, which is
    /// the one the core read.
    pub(crate) fn name_refusal(&mut self) {
        let (said, hint) = std::mem::take(&mut self.live.refused);
        if said.is_none() && hint.is_none() {
            return;
        }
        let count = self.message.count();
        let said = said.map(|(said, c)| (c == count).then_some(said));
        if said.is_some() {
            self.release_sticky();
        }
        let said = said.flatten();
        if self.message.text().is_none() {
            return;
        }
        let places = self.lines();
        let mut said = said.map_or_else(
            || self.message.said().to_vec(),
            |said| self.placed(&[said], &places),
        );
        said.extend(hint.map(|hint| self.hint_tail(hint, &places)));
        // A `:` line typed without the range does not run over the tasks
        // selected, so its hint is not aimed at them.
        let selected = self.visual.is_some() && !self.live.unranged;
        self.message.rename(said, selected);
    }

    /// Names the tasks of a message of a write that changed nothing by the
    /// rows left once the rows kept in sight went, if it still shows.
    pub(crate) fn rename_no_op(&mut self) {
        let Some((msgs, count)) = self.live.no_op.take() else {
            return;
        };
        if self.message.count() == count && self.message.text().is_some() {
            let said = self.placed(&msgs, &self.lines());
            self.message.put(said, self.visual.is_some());
        }
    }

    /// The place each shown task has, by its line: the number its row has in
    /// the column.
    pub(crate) fn lines(&self) -> Places {
        let rows = self.rows.iter().enumerate();
        rows.map(|(i, row)| (row.place(), self.place(i))).collect()
    }

    /// `msgs` with each task named by its place in the list shown, or in
    /// `was` when the write removed it; a task with no row by its `id:`,
    /// else its line. The clause that says where a task went (archived or
    /// moved) is left out when it shows at the row it had, and a message
    /// that only says a task no row shows is the id it was named by goes.
    pub(crate) fn placed(&self, msgs: &[Msg], was: &Places) -> Vec<Msg> {
        let now = self.lines();
        let row = |source, place| match place? {
            errs::Place::Written(nr) => now.get(&Place { source, nr }),
            errs::Place::Read(nr) => was.get(&Place { source, nr }),
        };
        // A task the write only adds is the field open for it.
        let shown = |name: &errs::Name| match name.place {
            None if self.new_field() => Shown::Row(self.field_at() + 1),
            place => row(name.source, place).map_or_else(
                || unshown(&self.snap, name),
                |&at| Shown::Row(at),
            ),
        };
        let in_view = |n: &errs::Name| row(n.source, n.place).is_some();
        // a task that shows at the row it had did not go anywhere
        let stays = |m: Moved<'_>| {
            let from = row(m.from.0, Some(m.from.1));
            from.is_some() && from == row(m.to.source, m.to.place)
        };
        msgs.iter()
            .filter(|msg| !unseen_id(msg, in_view))
            .map(|msg| {
                let mut msg = if moved(msg).is_some_and(stays) {
                    msg.unmoved()
                } else {
                    msg.clone()
                };
                for name in msg.names_mut() {
                    name.shown = Some(shown(name));
                }
                msg
            })
            .collect()
    }

    /// Whether the rule refuses `action` over the tasks of `count`, having
    /// said why.
    pub(crate) fn refused(&mut self, action: Action, count: usize) -> bool {
        let Answer::Refused(why) = self.answers_at(count)(action) else {
            return false;
        };
        let tasks = self.chosen(&self.tasks_of(count));
        self.refuse(why, &tasks);
        true
    }

    /// Says why a press over `tasks` writes nothing: in the error style when
    /// a task stands in the way, else as a plain message.
    pub(crate) fn refuse(&mut self, why: Refusal, tasks: &[Chosen]) {
        let archived = Notice::SomeArchived;
        // Words that would name `x`, which a row with nothing to reopen
        // refuses too.
        let names_x = tasks.len() == 1 || why == Refusal::AllDone;
        let said = match why {
            Refusal::Quiet => return,
            Refusal::Sorted => Screen::Sorted(self.sort.name().to_owned()),
            Refusal::Says(notice) => Screen::Notice(notice),
            Refusal::Emptied => self.emptied(tasks),
            Refusal::Closed
            | Refusal::Archived
            | Refusal::NoId(_)
            | Refusal::AllDone
                if names_x && tasks.iter().any(|task| task.emptied) =>
            {
                self.emptied(tasks)
            }
            Refusal::Closed | Refusal::Archived => {
                self.named(tasks, Screen::Archived, archived)
            }
            Refusal::NoId(has_id) => {
                let task = |c: &Chosen| self.snap.at(c.source, c.nr);
                let twins = tasks.first().and_then(task);
                if let Some(e) = twins.and_then(|t| self.snap.twins_error(t)) {
                    return self.fail(&e);
                }
                let one = if has_id {
                    Screen::IdFindsNone
                } else {
                    Screen::NoId
                };
                self.named(tasks, one, archived)
            }
            Refusal::AllDone => {
                self.named(tasks, Screen::Closed, Notice::AllDone)
            }
            Refusal::DueToday => Screen::Notice(Notice::DueToday),
            Refusal::SomeDone => Screen::Notice(Notice::SomeDone),
            Refusal::Changed => return self.look_again(Fixed::ListChanged),
        };
        let said = Clause::Screen(said);
        if matches!(why, Refusal::Sorted | Refusal::Says(_)) {
            self.warn(said);
        } else {
            self.alert(said);
        }
    }

    /// The refusal of `x` or `dd` over `tasks`, naming by their places the
    /// ones with nothing to reopen.
    fn emptied(&self, tasks: &[Chosen]) -> Screen {
        let alone = tasks.iter().all(|task| task.emptied);
        let at = self.places_of(tasks.iter().filter(|task| task.emptied));
        Screen::Emptied(at, alone)
    }

    /// The places of `tasks` in the list shown.
    fn places_of<'a>(
        &self,
        tasks: impl Iterator<Item = &'a Chosen>,
    ) -> Vec<Shown> {
        let places = self.lines();
        let at = tasks.filter_map(|task| {
            places.get(&Place {
                source: task.source,
                nr: task.nr,
            })
        });
        at.map(|&at| Shown::Row(at)).collect()
    }

    /// A refusal: `one` of the name of a lone task, `many` of several (or
    /// of one the reading no longer holds). The task is named by its row,
    /// or by its words when it is archived: it has no row number in the
    /// todo file.
    fn named(
        &self,
        tasks: &[Chosen],
        one: fn(Shown) -> Screen,
        many: Notice,
    ) -> Screen {
        let lone = match tasks {
            [task] => self.snap.at(task.source, task.nr),
            _ => None,
        };
        let Some(task) = lone else {
            return Screen::Notice(many);
        };
        let todo = task.source() == Source::Todo;
        let place = todo.then(|| self.lines().get(&place_of(task)).copied());
        let words = || Shown::Words(messages::name_of(self.snap.line(task)));
        one(place.flatten().map_or_else(words, Shown::Row))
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
            self.lost = Lost::None;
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
        let failure = |c: &Clause| matches!(c, Clause::Fail(_));
        let named = !e.said().clauses().iter().all(failure);
        let said = named.then(|| (e.said().clone(), self.message.count()));
        self.live.refused = (said, Hint::of(e));
    }

    /// What follows the message of a refusal: `hint`, its twins whose id
    /// may change named by `places` or by what keeps them out of the list.
    pub(crate) fn hint_tail(&self, hint: Hint, places: &Places) -> Msg {
        let scope = self.scope();
        let task = |at: &errs::At| self.snap.at(at.source, at.nr);
        let renames = |t| self.snap.found_text(t).is_none();
        let hint = hint.renaming(|at| task(at).is_some_and(renames));
        let said = |msg: &Msg| {
            let mut named = self.placed(std::slice::from_ref(msg), places);
            named.pop().unwrap_or_default()
        };
        hint.tail(places, |at| task(at).and_then(|t| scope.hiding(t)), said)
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

/// Where each line a step says again begins in what `outcome` said: the
/// messages of each task the write ran on (the first message, when it did
/// not run on them one by one), and each change it reported that is no
/// note, a second change of one task too.
fn said_again(outcome: &Outcome) -> Vec<usize> {
    let msgs = outcome.said();
    let lines = (outcome.reports().iter())
        .filter(|&&at| msgs.get(at).is_some_and(|m| !is_note(m)));
    let heads = outcome.heads();
    let first = if heads.is_empty() { &[0][..] } else { heads };
    let mut heads: Vec<usize> = first.iter().chain(lines).copied().collect();
    heads.sort_unstable();
    heads.dedup();
    heads
}

/// What a step says again: each line (`heads`, see [`said_again`]), and
/// after it where the task went, the ids it gave and the notes that are
/// its own.
fn heard(msgs: &[Msg], heads: &[usize]) -> Vec<Heard> {
    let ends = heads.iter().skip(1).copied().chain([msgs.len()]);
    let mut said = Vec::new();
    for (&start, end) in heads.iter().zip(ends) {
        let [line, notes @ ..] = msgs.get(start..end).unwrap_or_default()
        else {
            continue;
        };
        said.push(Heard {
            msg: line.clone(),
            redo_only: false,
        });
        let task = subject(line);
        // The spawn of the task comes before its claim note.
        let notes = notes.iter().filter(|m| !next_added(m));
        let told = |(i, m): &(usize, &Msg)| {
            (*i == 0 && moved(m).is_some())
                || repeats(m, task.as_ref())
                || given_id(m)
        };
        said.extend(notes.enumerate().take_while(told).map(|(_, m)| Heard {
            msg: m.clone(),
            redo_only: !given_id(m),
        }));
    }
    said
}

/// The task a message is about, by its row after the write: where a move
/// went, else the first task it names; none for a message that names no
/// task (a count, `pasted 1 task`).
fn subject(line: &Msg) -> Option<errs::Name> {
    match line.clause() {
        Some(Clause::Moved {
            second: Some(second),
            ..
        }) => Some(second.clone()),
        _ => line.first_name(),
    }
}

/// Whether a message is a note a reader acts on rather than a change it
/// reports: where a task went, a finished move, dependents linked again, a
/// loop, a spawn, a claim, an id given, a stop, a reopen back to a claim.
fn is_note(msg: &Msg) -> bool {
    matches!(
        msg.clause(),
        Some(
            Clause::Moved { .. }
                | Clause::Archived(..)
                | Clause::FinishedMove(_)
                | Clause::Relinked(_)
                | Clause::Looped(_)
                | Clause::Of(
                    _,
                    Of::NextAdded(..)
                        | Of::Claim(..)
                        | Of::IsId(_, false)
                        | Of::Stopped(..)
                        | Of::Reopened(_, Some(_))
                )
        )
    )
}

/// Whether a message is a note that a redo says again: a retry finished an
/// interrupted move, dependents were linked again, a task was stopped, or
/// the claim of the task `task` of the first message was touched; with no
/// such task (a count), the claim of any task of the step.
fn repeats(msg: &Msg, task: Option<&errs::Name>) -> bool {
    match msg.clause() {
        Some(
            Clause::FinishedMove(_)
            | Clause::Relinked(_)
            | Clause::Of(_, Of::Stopped(..)),
        ) => true,
        Some(Clause::Of(name, Of::Claim(..))) => task
            .is_none_or(|t| (t.source, t.place) == (name.source, name.place)),
        _ => false,
    }
}

/// Whether a message says the id the write gave a task: a change of that
/// task, which an undo and a redo say again.
fn given_id(msg: &Msg) -> bool {
    matches!(msg.clause(), Some(Clause::Of(_, Of::IsId(_, false))))
}

/// Whether a message says the next occurrence of a recurring task was added.
fn next_added(msg: &Msg) -> bool {
    matches!(msg.clause(), Some(Clause::Of(_, Of::NextAdded(..))))
}

/// Whether `msg` only says the id of a task no row shows (`in_view`).
fn unseen_id(msg: &Msg, in_view: impl Fn(&errs::Name) -> bool) -> bool {
    let Some(Clause::Of(n, Of::IsId(_, false))) = msg.clause() else {
        return false;
    };
    !in_view(n)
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

/// How a message names a task no row shows (see `Snapshot::unplaced`), or as
/// the command line does when it has no line.
fn unshown(snap: &Snapshot, name: &errs::Name) -> Shown {
    let nr = name.place.map(|place| match place {
        errs::Place::Written(nr) | errs::Place::Read(nr) => nr,
    });
    snap.unplaced(name.source, nr, name.id.as_ref())
        .unwrap_or_else(|| Shown::Typed(name.cli()))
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

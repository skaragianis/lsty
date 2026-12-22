//! The prompts of `gd`, `gt` and `gT`: a line in the status line that
//! asks for one thing and writes it to the tasks it was opened on.

use std::{borrow::Cow, ops::Range};

use lsty_core::{
    case::lower,
    dates::Clock,
    errs::{
        self, Clause, Code, Count, Error, Lsty, Msg, Notice, Source, Tasks,
    },
    keys::Action,
    list::{Task, TaskId},
    ops::{self, Env, Outcome, Target},
    query::split_sigil,
    theme::{Parts, Slot},
    todotxt::{Kind as TokenKind, SEPARATORS, sigil},
};
use ratatui::layout::Rect;

use crate::{
    actions::{Chosen, places},
    cmdpool::filter_span,
    complete::{Candidate, Put, ring},
    field::{Field, Stop, is_sep},
    history::Again,
    line::{Line, LineKind},
    messages,
    model::{Model, Owed},
    press::{Answer, decide},
    search::alternative,
    text::{Span, fit, pad, put, width_of},
    track::{Moves, Place},
};

/// The keys a tag may have that completion offers.
pub(crate) const KNOWN_KEYS: [&str; 6] =
    ["due:", "t:", "rec:", "file:", "id:", "dep:"];

/// What stands between two candidates.
const GAP: &str = "  ";

/// What a prompt asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `set_due`: a fuzzy date; empty clears the date.
    SetDue,
    /// `add_tag`: tags to add.
    AddTag,
    /// `remove_tag`: tags to remove.
    RemoveTag,
}

impl Kind {
    /// The prompt an action opens, if it opens one.
    pub(crate) fn of(action: Action) -> Option<Self> {
        let kinds = [Self::SetDue, Self::AddTag, Self::RemoveTag];
        kinds.into_iter().find(|k| k.action() == action)
    }

    /// The action that opens the prompt.
    pub(crate) const fn action(self) -> Action {
        match self {
            Self::SetDue => Action::SetDue,
            Self::AddTag => Action::AddTag,
            Self::RemoveTag => Action::RemoveTag,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::SetDue => "due: ",
            Self::AddTag => "tag: ",
            Self::RemoveTag => "untag: ",
        }
    }

    /// What `<CR>` does, for its hint.
    const fn enter(self) -> &'static str {
        match self {
            Self::SetDue => "set",
            Self::AddTag => "add",
            Self::RemoveTag => "remove",
        }
    }

    /// Whether an empty text closes the prompt without a write.
    const fn needs_text(self) -> bool {
        !matches!(self, Self::SetDue)
    }
}

/// The candidates for the word under the cursor, and which one is in
/// the text. At 0 the word is as typed; at `i` it is the `i`-th
/// candidate.
#[derive(Debug)]
pub(crate) struct Completion {
    /// The field as it was when the candidates started.
    before: Field,
    /// Where the word is in `before`.
    span: Range<Stop>,
    cands: Vec<Candidate>,
    at: usize,
}

impl Completion {
    /// The candidates `cands` for the word at `span` in `field`.
    pub(crate) fn new(
        field: &Field,
        span: Range<Stop>,
        cands: Vec<Candidate>,
    ) -> Self {
        Self {
            before: field.clone(),
            span,
            cands,
            at: 0,
        }
    }

    /// Moves `by` places round the list and puts that word in `field`, in
    /// place of the word as typed.
    pub(crate) fn step(&mut self, field: &mut Field, by: isize) {
        self.at = ring(self.at, by, self.cands.len() + 1);
        field.clone_from(&self.before);
        if let Some(word) = self.chosen() {
            field.splice(self.span.clone(), word);
        }
    }

    /// Puts back the word and the cursor as they were typed.
    pub(super) fn restore(&self, field: &mut Field) {
        field.clone_from(&self.before);
    }

    /// The candidate in the text, if one is.
    pub(crate) fn chosen(&self) -> Option<&str> {
        let i = self.at.checked_sub(1)?;
        let Put::Text(text) = &self.cands.get(i)?.put else {
            return None;
        };
        Some(text)
    }

    /// Whether a candidate rather than the typed word is in the text.
    pub(crate) const fn stepped(&self) -> bool {
        self.at > 0
    }

    /// The candidates that fit in `w` cells, from one that leaves the
    /// candidate in the text in sight.
    pub(crate) fn spans(&self, w: usize) -> Vec<Span<'_>> {
        let first = self.first_shown(w);
        let mut out = Vec::new();
        for (i, cand) in self.cands.iter().enumerate().skip(first) {
            if i > first {
                out.push(Span::new(GAP, None));
            }
            let slot = if i + 1 == self.at {
                Slot::Selection
            } else {
                Parts::default().word(&cand.label)
            };
            out.push(Span::new(cand.label.as_str(), Some(slot)));
        }
        out
    }

    /// The first candidate shown: as many as fit before the one in the
    /// text, which ends within `w` cells, or one cell less when later
    /// candidates follow and `fit` ends the line with an ellipsis.
    fn first_shown(&self, w: usize) -> usize {
        let Some(at) = self.at.checked_sub(1) else {
            return 0;
        };
        let gap = width_of(GAP);
        let room = w.saturating_sub(usize::from(at + 1 < self.cands.len()));
        let mut used = self.cands.get(at).map_or(0, |c| width_of(&c.label));
        let mut first = at;
        while let Some(prev) = first.checked_sub(1) {
            used +=
                gap + self.cands.get(prev).map_or(0, |c| width_of(&c.label));
            if used > room {
                break;
            }
            first = prev;
        }
        first
    }
}

/// A prompt that is open on tasks fixed when it opened.
#[derive(Debug)]
pub(crate) struct Prompt {
    /// What the prompt writes.
    pub(crate) kind: Kind,
    /// The count the prompt was opened with.
    count: usize,
    /// The lines of the tasks, as they stand in the reading drawn.
    places: Vec<Place>,
    /// What the status line says while a refused `<CR>` is the last word.
    pub(crate) refused: Option<Notice>,
    /// Whether a reading put a task between its tasks: its next `<CR>`
    /// says so.
    split: bool,
    /// Whether a task of it is no longer shown: it has none to write on.
    hidden: bool,
}

impl LineKind {
    /// What the status line shows before the text of the line.
    pub(crate) const fn label(&self) -> &'static str {
        match self {
            Self::Search(..) => "/",
            Self::Command => ":",
            Self::Tasks(prompt) => prompt.kind.label(),
        }
    }

    /// What `<CR>` does on the line, for its hint.
    pub(crate) const fn enter(&self) -> &'static str {
        match self {
            Self::Search(..) => "keep",
            Self::Command => Action::Execute.hint(),
            Self::Tasks(prompt) => prompt.kind.enter(),
        }
    }
}

impl Model {
    /// Opens the prompt of `kind` on the tasks a press with `count` is
    /// about, unless a press over them is refused, as when one is archived.
    pub(crate) fn open_prompt(&mut self, kind: Kind, count: usize) {
        if !self.refused(kind.action(), count) {
            let tasks = self.tasks_of(count);
            let count = self.count_for(count, tasks.len());
            self.open_prompt_on(kind, count, places(&self.snap, &tasks));
        }
    }

    pub(crate) fn open_prompt_on(
        &mut self,
        kind: Kind,
        count: usize,
        places: Vec<Place>,
    ) {
        let prompt = Prompt {
            kind,
            count,
            places,
            refused: None,
            split: false,
            hidden: false,
        };
        self.line = Some(Line::new(LineKind::Tasks(prompt), ""));
    }

    /// Takes the lines of the prompt's tasks to a new reading, each where
    /// its task went. If any is gone, or can no longer be told from a twin,
    /// the prompt has no tasks left to write on; if any changed, its `<CR>`
    /// says so once.
    pub(crate) fn land_prompt(&mut self, moves: &Moves<'_>) {
        if let Some(Line {
            kind: LineKind::Tasks(prompt),
            comp,
            ..
        }) = &mut self.line
        {
            // an open menu shows labels of the old reading
            *comp = None;
            if prompt.places.iter().any(|&at| moves.changed_outside(at)) {
                self.lost.owe(Owed::Seen);
            }
            let places = prompt.places.iter().copied();
            let told = moves.all_told(places.clone(), &self.snap);
            prompt.places = (places.map(|at| moves.follow(at)))
                .collect::<Option<_>>()
                .filter(|_| told)
                .unwrap_or_default();
        }
    }

    /// Notes, when a task now stands between the prompt's tasks, that its
    /// next `<CR>` says so.
    pub(crate) fn split_prompt(&mut self) {
        let split = self
            .prompt()
            .is_some_and(|p| self.run_of(p.places.iter().copied()).is_none());
        if let Some(Line {
            kind: LineKind::Tasks(prompt),
            ..
        }) = &mut self.line
        {
            prompt.split |= split;
        }
    }

    /// The open prompt, if one is.
    pub(crate) fn prompt(&self) -> Option<&Prompt> {
        match &self.line {
            Some(Line {
                kind: LineKind::Tasks(prompt),
                ..
            }) => Some(prompt),
            _ => None,
        }
    }

    /// The tasks of the prompt: none when one is no longer shown.
    fn prompt_tasks(&self) -> Vec<TaskId> {
        let Some(prompt) = self.prompt().filter(|p| !p.hidden) else {
            return Vec::new();
        };
        let tasks = prompt
            .places
            .iter()
            .map(|&at| self.snap.at(at.source, at.nr).map(Task::task_id));
        tasks.collect::<Option<_>>().unwrap_or_default()
    }

    /// `execute`: one operation over the tasks. A refusal keeps the prompt
    /// open with its text: an error, the file changed under the write, a
    /// reading that took what the person saw, or tasks that are gone.
    pub(crate) fn execute_prompt(&mut self) {
        let Some(Line {
            kind: LineKind::Tasks(prompt),
            field,
            ..
        }) = &mut self.line
        else {
            return;
        };
        let (kind, count) = (prompt.kind, prompt.count);
        let seen = std::mem::take(&mut prompt.split)
            || self.lost.owed() == Owed::Seen;
        let text = field.text().trim_matches(is_sep).to_owned();
        let tasks = self.prompt_tasks();
        if seen || tasks.is_empty() {
            self.say_changed();
            return self.refuse_input(Notice::Refused);
        }
        if text.is_empty() && kind.needs_text() {
            self.close_input();
            return;
        }
        let ran = self.write_prompt(kind, &tasks, &text);
        if ran {
            self.again = Some(Again::Prompt { kind, count, text });
        }
    }

    /// Writes what the prompt says over `tasks`; closes the prompt when it
    /// ran, and says what a field says when the file changed under the
    /// write. Tells whether it wrote.
    fn write_prompt(
        &mut self,
        kind: Kind,
        tasks: &[TaskId],
        text: &str,
    ) -> bool {
        let chosen = self.chosen(tasks);
        let (mut ran, mut changed) = (false, false);
        self.ending(tasks, |m| {
            let result = m.attempt(|env| write(env, kind, &chosen, text));
            changed = result
                .as_ref()
                .is_err_and(|e| e.code() == Code::ExpectMismatch);
            if result.is_ok() {
                m.close_input();
            }
            ran = m.took(result, chosen.len());
            ran
        });
        if changed {
            self.refuse_input(Notice::Refused);
        }
        ran
    }

    /// `repeat` of a prompt's action: the same text over the tasks under
    /// the cursor, without opening the prompt. One that changes nothing
    /// says why, and leaves what `.` repeats alone.
    pub(crate) fn repeat_prompt(
        &mut self,
        kind: Kind,
        count: usize,
        text: String,
    ) {
        let answer = decide(kind.action(), self, &self.summary(count));
        let chosen = self.chosen(&self.tasks_of(count));
        if let Answer::Refused(why) = answer {
            self.refuse(why, &chosen);
            return;
        }
        let result = self.attempt(|env| write(env, kind, &chosen, &text));
        if self.took(result, chosen.len()) {
            self.again = Some(Again::Prompt { kind, count, text });
        }
    }

    /// Takes what a prompt's action or a move did: one that changed nothing
    /// says why in the alert tone, with what to do about it when it was typed
    /// wrong. It counts the `chosen` tasks it was about when they are
    /// several. Tells whether it wrote.
    pub(crate) fn took(
        &mut self,
        mut result: errs::Result<(Outcome, Clock)>,
        chosen: usize,
    ) -> bool {
        if let Ok((outcome, _)) = &mut result {
            summarize(outcome, chosen);
        }
        if let Err(e) = &result
            && matches!(e.code(), Code::Usage | Code::InvalidValue)
        {
            self.fail(e);
            return false;
        }
        let wrote = result.as_ref().is_ok_and(|(o, _)| !o.no_op());
        if self.settle(result, false).is_some() && !wrote {
            self.message.tone = messages::Tone::Alert;
        }
        wrote
    }

    /// `complete_next` and `complete_prev`: the word under the cursor
    /// takes the next or the previous candidate.
    pub(crate) fn complete(&mut self, action: Action) {
        let by = if action == Action::CompletePrev {
            -1
        } else {
            1
        };
        if self.line.as_ref().is_some_and(|l| l.comp.is_none()) {
            let comp = self.start_completion();
            if let Some(line) = &mut self.line {
                line.comp = comp;
            }
        }
        if let Some(Line {
            field,
            comp: Some(comp),
            ..
        }) = &mut self.line
        {
            comp.step(field, by);
        }
        self.preview_completed();
    }

    /// Notes for the hint of `<Tab>` whether the key would start anything.
    /// With candidates open the key moves through them, whatever a new start
    /// would find.
    pub(crate) fn note_candidates(&mut self) {
        let Some(line) = &self.line else { return };
        let key = line.comp.is_none().then(|| {
            (
                line.field.text().to_owned(),
                line.field.cursor(),
                self.snap.serial(),
            )
        });
        if line.noted == key {
            return;
        }
        let none = key.is_some() && self.start_completion().is_none();
        if let Some(line) = &mut self.line {
            line.no_candidates = none;
            line.noted = key;
        }
    }

    /// Starts the candidates for the word under the cursor; in a filter
    /// term, for the alternative of the term under the cursor.
    fn start_completion(&mut self) -> Option<Completion> {
        let line = self.line.as_ref()?;
        let field = &line.field;
        let skip = line.command_start();
        let terms = match &line.kind {
            LineKind::Search(..) => Some(field.word_span()),
            LineKind::Command => filter_span(field, skip),
            LineKind::Tasks(_) => None,
        };
        let span = terms.as_ref().map_or_else(
            || field.word_span_after(skip),
            |span| alternative(field, span),
        );
        let from = span.start;
        let typed = field.slice(span.clone());
        let before = field.slice(skip..from);
        let pool = match (&line.kind, terms) {
            (LineKind::Command, Some(Range { start, .. })) => {
                let quoted = field.slice(start..from);
                self.search_pool(&typed, &quoted)
            }
            (LineKind::Search(..), _) => self.search_pool(&typed, &before),
            (LineKind::Tasks(prompt), _) => {
                let kind = prompt.kind;
                self.pool(kind, &typed)
            }
            (LineKind::Command, None) => self.command_pool(&typed, &before),
        };
        let texts = matching(&pool, &typed);
        let cands = self.labelled(texts);
        let line = self.line.as_ref()?;
        (!cands.is_empty()).then(|| Completion::new(&line.field, span, cands))
    }

    /// Takes the open prompt to the rows now shown: notes whether a task
    /// of it is no longer shown, and labels its candidates again.
    pub(crate) fn reshow_prompt(&mut self) {
        let row_of = self.prompt().map(|_| self.row_index());
        if let (
            Some(row_of),
            Some(Line {
                kind: LineKind::Tasks(prompt),
                ..
            }),
        ) = (row_of, &mut self.line)
        {
            prompt.hidden =
                prompt.places.iter().any(|&at| row_of(at).is_none());
        }
        let Some(comp) = self.line.as_ref().and_then(|l| l.comp.as_ref())
        else {
            return;
        };
        let texts = comp
            .cands
            .iter()
            .filter_map(|c| match &c.put {
                Put::Text(text) => Some(text.clone()),
                Put::NeedsId(_) | Put::Dep(_) => None,
            })
            .collect();
        let cands = self.labelled(texts);
        if let Some(comp) = self.line.as_mut().and_then(|l| l.comp.as_mut()) {
            comp.cands = cands;
        }
    }

    /// What can complete `word` in the prompt of `kind`.
    fn pool(&mut self, kind: Kind, word: &str) -> Cow<'_, [String]> {
        match kind {
            Kind::SetDue => Cow::default(),
            Kind::AddTag => match split_sigil(word) {
                Some((kind, _)) => {
                    self.name_pool(kind).written.as_slice().into()
                }
                None => Cow::Owned(KNOWN_KEYS.map(String::from).into()),
            },
            Kind::RemoveTag => self.tokens_of_tasks().into(),
        }
    }

    /// The tokens other than words of the prompt's tasks, as written.
    fn tokens_of_tasks(&self) -> Vec<String> {
        self.prompt_tasks()
            .into_iter()
            .filter_map(|id| self.snap.task(id))
            .flat_map(|task| self.snap.line(task).tokens())
            .filter(|t| t.kind != TokenKind::Word && !t.is_tag(b"id"))
            .filter_map(|t| str::from_utf8(t.name_text()).ok())
            .map(str::to_owned)
            .collect()
    }

    /// What the row above the status line holds, in order: the
    /// candidates of the prompt, why the search does not parse, the
    /// message.
    pub(crate) fn above_holds(&self) -> Option<Above<'_>> {
        let line = self.line.as_ref()?;
        if let Some(comp) = &line.comp {
            return Some(Above::Strip(comp));
        }
        if let LineKind::Search(_, Some(error)) = &line.kind {
            return Some(Above::Unparsed(error));
        }
        self.message.text().map(|_| Above::Message)
    }

    /// Tells whether the message is hidden by the row's other contents,
    /// so that no key took it down unseen.
    pub(crate) fn message_waits(&self) -> bool {
        matches!(
            self.above_holds(),
            Some(Above::Strip(_) | Above::Unparsed(_))
        )
    }

    fn above(&self) -> Option<Vec<Span<'_>>> {
        match self.above_holds()? {
            Above::Strip(comp) => Some(comp.spans(usize::from(self.width))),
            Above::Unparsed(error) => {
                // No model shows the list yet, so a hint that named a task
                // would name it by the wrong number: it names none.
                let words = messages::hinted(error).render(
                    |name, out| {
                        debug_assert!(false, "a query hint names a task");
                        name.cli(out);
                    },
                    &Lsty::TUI,
                    false,
                );
                let message = errs::lossy(&words);
                Some(vec![Span::new(message, Some(Slot::Error))])
            }
            Above::Message => self.message_span().map(|span| vec![span]),
        }
    }

    /// Draws what the prompt has to say on row `y`, over the list.
    pub(crate) fn draw_above(
        &self,
        buf: &mut ratatui::buffer::Buffer,
        at: (u16, u16),
    ) {
        let Some(spans) = self.above() else {
            return;
        };
        let (cells, y) = at;
        let w = usize::from(cells);
        let mut line = fit(spans, w);
        pad(&mut line, w, None);
        crate::draw::clear(buf, Rect::new(0, y, cells, 1), &self.styles);
        put(buf, (0, y), w, &line, &self.styles);
    }
}

/// What the row above an open line holds.
pub(crate) enum Above<'a> {
    Strip(&'a Completion),
    Unparsed(&'a Error),
    Message,
}

/// The candidates of `pool` that match `word`, whatever the case (see
/// [`rank`]): the word itself first, then those that start with it,
/// then names matched at a part, then those that hold it anywhere, each
/// group in byte order, each candidate once.
pub(crate) fn matching(pool: &[String], word: &str) -> Vec<String> {
    let typed = word;
    let word = lower(word);
    let mut out: Vec<(bool, Rank, String)> = pool
        .iter()
        .filter_map(|c| {
            rank(&lower(c), &word).map(|r| (c != typed, r, c.clone()))
        })
        .collect();
    out.sort();
    out.dedup();
    out.into_iter().map(|(.., c)| c).collect()
}

/// How a candidate matches a typed word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// The candidate starts with the word.
    Start,
    /// A part of a `+` or `@` name after `.` or `/` starts with the word
    /// after its sigil: `@r` matches `@people.russ`.
    Part,
    /// The candidate holds the word (for a `+` or `@` word, its name holds
    /// the word after the sigil): `+ork` matches `+work`.
    Anywhere,
}

/// How `candidate` matches `word`, both in lower case; `None` when it
/// does not.
fn rank(candidate: &str, word: &str) -> Option<Rank> {
    let (name, rest) = match split_sigil(word) {
        // A quoted name, typed or offered, ranks by what is inside.
        Some((kind, rest)) => (
            unquoted(candidate.strip_prefix(sigil(kind))?),
            unquoted(rest),
        ),
        None => (candidate, word),
    };
    if name.starts_with(rest) {
        return Some(Rank::Start);
    }
    if name
        .match_indices(SEPARATORS)
        .any(|(i, _)| name[i + 1..].starts_with(rest))
    {
        return Some(Rank::Part);
    }
    name.contains(rest).then_some(Rank::Anywhere)
}

/// `name` without the quote that opens it, when one does.
fn unquoted(name: &str) -> &str {
    name.strip_prefix('"').unwrap_or(name)
}

/// The operation of the prompt over the tasks.
fn write(
    env: &Env<'_>,
    kind: Kind,
    tasks: &[Chosen],
    text: &str,
) -> errs::Result<Outcome> {
    let targets: Vec<Target> = tasks.iter().map(Chosen::target).collect();
    match kind {
        Kind::SetDue => ops::due(env, &targets, text),
        Kind::AddTag => ops::tag(env, &targets, &words(text)),
        Kind::RemoveTag => ops::untag(env, &targets, &words(text)),
    }
}

/// Says a count in place of the messages of several tasks, when `outcome`
/// wrote: `2 tasks changed`, `2 tasks moved`, with those it left as they
/// were after `; `. The notes stay. Text that changed is what counts: a
/// task that only moved in its file is left as it was, unless no task
/// changed its text, and so is one that went to the done file. `chosen` is
/// how many tasks the line or key was about, those it passed over too: one
/// is said in its own words.
pub(crate) fn summarize(outcome: &mut Outcome, chosen: usize) {
    if chosen < 2 {
        return;
    }
    let (read, after) = (outcome.read(), outcome.after());
    let (was, now) = (outcome.before().iter(), outcome.tasks());
    let same: Vec<_> = was
        .zip(now)
        .filter_map(|(&was, &now)| Some((read.task(was)?, after.task(now)?)))
        .filter(|(was, now)| read.line(was).raw() == after.line(now).raw())
        .filter(|(was, now)| {
            now.source() == Source::Done || was.source() == Source::Todo
        })
        .collect();
    let n = outcome.before().len();
    let (kept, did) = if same.len() < n {
        (same.len(), Tasks::Changed(true))
    } else {
        let moved = |(was, now): &&(&Task, &Task)| {
            was.source() == now.source() && was.nr() != now.nr()
        };
        (n - same.iter().filter(moved).count(), Tasks::Moved)
    };
    if kept == n || outcome.no_op() {
        return;
    }
    let mut said = Msg::from(Count::Tasks(n - kept, did));
    if kept > 0 {
        let unchanged = Count::Tasks(kept, Tasks::Changed(false));
        said = said.with(Clause::Count(unchanged));
    }
    outcome.count(said);
}

/// The tags of a prompt's text.
fn words(text: &str) -> Vec<String> {
    text.split(is_sep)
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

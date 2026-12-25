//! A message as data: its clauses and the tasks they name.

use std::{
    borrow::{Borrow, Cow},
    ops::Deref,
    sync::Arc,
};

use super::{
    FoundId, Guard, Nr, Source,
    clause::{
        Before, ById, Clause, Count, Fail, Fixed, Hint, Of, Settle, Shown,
        Words,
    },
    quote::{SHELL, shell_words},
    words,
};

/// The list a name's line number belongs to: `Written` is the list the
/// write leaves, `Read` the list the operation read under the lock (a task
/// the write removed, a refusal); a line that list does not have (one a
/// refused write would only have added, an edit's task gone) has no place.
/// Places of one list are in the order of its lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// The line in the list the write left.
    Written(Nr),
    /// The line in the list the operation read: a task the write
    /// removed, and every name in a refusal.
    Read(Nr),
}

/// Where the report finds the id of a name of a staged row
/// (`place_names`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Staged {
    /// No staged row's: the name has the id it is given.
    #[default]
    No,
    /// By the id the row is written with.
    Written,
    /// By the id its task was read with, which a move keeps: no line of
    /// the write is parsed to find it again.
    Read,
}

/// What a name is in a hint to run a command again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Role {
    /// A task named in the message.
    #[default]
    Plain,
    /// A target of the call the command repeats: a selection is the
    /// command's tasks already, so it names none.
    Call,
    /// The only task the command is for, which a selection would widen:
    /// the hint is left out there.
    Alone,
    /// The task a command other than the refused one is for: named even
    /// where tasks are selected, which that command is not for.
    Own,
}

/// A task a message names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// What the command line prints for it: the reference the caller
    /// wrote, or the line as the operation read it.
    pub typed: String,
    /// The task's `id:`, if it has one that finds it: a command takes it
    /// back.
    pub id: Option<FoundId>,
    /// Whether it names a staged row by an id, which the report makes `id`
    /// where it finds the row (`place_names`).
    pub(crate) staged: Staged,
    /// The file the line is in.
    pub source: Source,
    /// The line, if it has one.
    pub place: Option<Place>,
    /// The staged row it is, while the operation runs, or the line a
    /// refused write would have added.
    pub(crate) row: StagedRow,
    /// The line the task had before the write, for a name that says where
    /// the task went.
    pub from: Option<(Source, Place)>,
    pub(crate) role: Role,
    /// Whether the caller named it by an id, which no guard follows.
    pub(crate) by_id: bool,
    /// How the list on screen names it, once it has.
    pub shown: Option<Shown>,
}

/// The staged row a name is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum StagedRow {
    /// None, or one the operation is done with.
    #[default]
    None,
    /// This one, while the operation runs.
    Row(LineRef),
    /// The line of one a refused write would have added: no file holds it.
    /// Boxed, as a write that names every task holds a name for each.
    Added(Box<Arc<[u8]>>),
}

/// Some names of a clause, and what their order says.
enum Names<'a> {
    /// A name alone, or one of a call, in the order the person typed.
    One(&'a mut Name),
    /// Tasks in no order of their own.
    Set(&'a mut [Name]),
    /// The same, each with its words.
    Blockers(&'a mut [super::Blocker]),
    /// Each waits for the next.
    Path(&'a mut [Name]),
}

/// Puts `set` in the order of its rows: those with none after them, in
/// the order they had.
fn in_rows<T>(set: &mut [T], name: impl Fn(&T) -> &Name) {
    let row = |t: &T| match name(t).shown {
        Some(Shown::Row(row)) => u32::try_from(row).unwrap_or(u32::MAX),
        _ => u32::MAX,
    };
    if set.is_sorted_by_key(row) {
        return;
    }
    // A row and the index of its task in one number, which sorts in fewer
    // steps than a pair of them.
    let of = |(i, t): (u64, &T)| (u64::from(row(t)) << 32) | i;
    let mut order: Vec<u64> = (0..).zip(&*set).map(of).collect();
    order.sort_unstable();
    let index = |packed: u64| {
        usize::try_from(packed & u64::from(u32::MAX)).unwrap_or(usize::MAX)
    };
    for to in 0..order.len() {
        // A task from before `to` went where its own place was filled from.
        let mut from = order[to];
        while index(from) < to {
            from = order[index(from)];
        }
        order[to] = from;
        set.swap(to, index(from));
    }
}

impl Name {
    /// Writes how the command line names the task.
    pub fn cli(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.typed.as_bytes());
    }

    /// The staged row it is, while the operation runs.
    pub(crate) const fn row(&self) -> Option<LineRef> {
        match self.row {
            StagedRow::Row(at) => Some(at),
            StagedRow::None | StagedRow::Added(_) => None,
        }
    }

    /// Its line, when a refused write would have added it.
    pub fn added(&self) -> Option<&[u8]> {
        match &self.row {
            StagedRow::Added(line) => Some(line),
            StagedRow::None | StagedRow::Row(_) => None,
        }
    }

    /// Moves every line this name holds, each with its file, by `to`.
    pub fn map_places(&mut self, mut to: impl FnMut(Source, Place) -> Place) {
        let source = self.source;
        self.place = self.place.map(|place| to(source, place));
        self.from =
            self.from.map(|(source, place)| (source, to(source, place)));
    }

    /// A name that is not a row of a staged file, by no id: `by_found`
    /// gives one that finds the task.
    pub(crate) fn new(
        typed: String,
        source: Source,
        place: Option<Place>,
    ) -> Self {
        Self {
            typed,
            id: None,
            staged: Staged::No,
            source,
            place,
            row: StagedRow::None,
            from: None,
            role: Role::Plain,
            by_id: false,
            shown: None,
        }
    }

    /// A name of a line a write stages, by the id it is written with,
    /// which nothing has checked yet to find the line: the report names the
    /// line by it where it finds the line in the list the write leaves, or
    /// by the one it was read with in the list read (`place_names`), and a
    /// refusal by the id it was read with.
    pub(crate) fn staged(
        typed: String,
        source: Source,
        place: Option<Place>,
    ) -> Self {
        Self {
            staged: Staged::Written,
            ..Self::new(typed, source, place)
        }
    }

    /// Puts after `out` what a message says for this name, `name` writing
    /// a task: a target of a call is left out where a task is `selected`,
    /// a task a command is for alone leaves the whole message out
    /// (`None`), and the task of another command than the refused one is
    /// named.
    fn say(
        &self,
        out: &mut Vec<u8>,
        name: &impl Fn(&Self, &mut Vec<u8>),
        selected: bool,
    ) -> Option<()> {
        if self.role == Role::Plain {
            name(self, out);
            return Some(());
        }
        let start = out.len();
        if !self.left_out(selected) {
            out.push(b' ');
            name(self, out);
        }
        if out.len() > start + 1 {
            return Some(());
        }
        out.truncate(start);
        (self.role != Role::Alone).then_some(())
    }

    /// Whether a message leaves the name out where tasks are `selected`:
    /// a target of a call is one of them already, and the task a command
    /// is for alone would widen to them; the task of another command than
    /// the refused one is not.
    pub fn left_out(&self, selected: bool) -> bool {
        selected && !matches!(self.role, Role::Plain | Role::Own)
    }

    /// This name as a target of the call a hint repeats.
    #[must_use]
    pub(crate) fn called(mut self) -> Self {
        self.role = Role::Call;
        self
    }

    /// This name as the only task a hint's command is for.
    #[must_use]
    pub(crate) fn alone(mut self) -> Self {
        self.role = Role::Alone;
        self
    }

    /// This name as the task of a command other than the refused one.
    #[must_use]
    pub(crate) fn own(mut self) -> Self {
        self.role = Role::Own;
        self
    }

    /// This name for the line `row` of the list the write leaves, which is
    /// line `nr` of it.
    pub(crate) fn written(mut self, nr: Nr, row: LineRef) -> Self {
        self.place = Some(Place::Written(nr));
        self.row = StagedRow::Row(row);
        self
    }

    /// This name for the line the operation read, even when the task is
    /// still in the list the write leaves: the one a message that says
    /// where it went starts with.
    #[must_use]
    pub(crate) fn read(mut self) -> Self {
        self.row = StagedRow::None;
        self
    }

    /// This name for the task that was `from` before the write.
    #[must_use]
    pub(crate) fn moved_from(mut self, from: &Self) -> Self {
        self.from = from.place.map(|place| (from.source, place));
        self
    }

    /// This name as the command line prints `typed`.
    #[must_use]
    pub fn typed(mut self, typed: impl Into<String>) -> Self {
        self.typed = typed.into();
        self
    }

    /// A message that says `of` of this task.
    pub fn of(self, of: Of) -> Msg {
        Clause::Of(self, of).into()
    }
}

/// Names a line of the snapshot, or one staged, for the whole
/// transaction, however lines are inserted, moved or removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LineRef {
    pub(crate) source: Source,
    pub(crate) index: usize,
}

/// A piece of a message as [`super::words`] gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Part<'a> {
    /// Text, which may be the text of a task and is never read again.
    Text(Cow<'a, [u8]>),
    /// The guard of a hint: the text of the line it quotes.
    Guard(&'a Guard),
    /// A task.
    Name(&'a Name),
    /// Tasks, set apart by commas.
    Names(&'a [Name]),
    /// The same, each with its words.
    Blockers(&'a [super::Blocker]),
    /// How a command a message names starts: the program, then the
    /// options of the call that choose its list and its actor.
    Lsty,
    /// The refused call given again: its command and target, then its other
    /// words. Nothing where a shell would not read those back.
    Again(&'a ById),
}

/// A part is no larger than the text most are: every message is a row of
/// them.
const _: () = assert!(size_of::<Part<'_>>() == size_of::<Cow<'_, [u8]>>());

/// How a command a message names starts: the program (`lsty ` on the
/// command line, `:` in the TUI), then the options of the call that choose
/// its list and its actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lsty {
    program: &'static str,
    /// The options as a command gives them, each and a space; `…` for
    /// options no shell reads back: no command, and one that lsty refuses
    /// when it is run.
    options: String,
    json: bool,
}

impl Lsty {
    /// The bare program of the command line.
    pub const CLI: Self = Self {
        program: "lsty ",
        options: String::new(),
        json: false,
    };
    /// The TUI's command line.
    pub const TUI: Self = Self {
        program: ":",
        options: String::new(),
        json: false,
    };

    /// The command line's, with the options of the call that choose its
    /// list and its actor, in the `json` that escapes raw characters or on
    /// a terminal.
    pub fn cli(options: &[String], json: bool) -> Self {
        let options = shell_words(options, json);
        Self {
            program: "lsty ",
            options: options.unwrap_or_else(|| "\u{2026} ".to_owned()),
            json,
        }
    }

    /// `words` as a command gives them, each and a space; `None` when a
    /// shell would not read them back.
    fn words(&self, words: &[String]) -> Option<String> {
        shell_words(words, self.json)
    }

    /// Puts the program and its options after `out`.
    fn start(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.program.as_bytes());
        out.extend_from_slice(self.options.as_bytes());
    }
}

impl Part<'_> {
    /// Puts the bytes of the part after `out`, as [`Msg::parts`] gives them.
    fn say(
        self,
        out: &mut Vec<u8>,
        name: &impl Fn(&Name, &mut Vec<u8>),
        (lsty, selected): (&impl Deref<Target: Borrow<Lsty>>, bool),
    ) -> Option<()> {
        match self {
            Self::Text(text) => append(out, text),
            Self::Guard(text) => {
                out.extend_from_slice(b"--expect '");
                text.write(&SHELL, out).ok();
                out.push(b'\'');
            }
            Self::Name(n) => n.say(out, name, selected)?,
            Self::Names(names) => {
                for (i, n) in names.iter().enumerate() {
                    apart(out, i);
                    n.say(out, name, selected)?;
                }
            }
            Self::Blockers(names) => {
                for (i, super::Blocker(n, text)) in names.iter().enumerate() {
                    apart(out, i);
                    n.say(out, name, selected)?;
                    out.extend_from_slice(b" (");
                    out.extend_from_slice(text.as_ref());
                    out.push(b')');
                }
            }
            Self::Lsty => (**lsty).borrow().start(out),
            Self::Again(call) => {
                let lsty = (**lsty).borrow();
                if let ById::Call(id, command, rest) = call
                    && let Some(rest) = lsty.words(rest)
                {
                    out.extend_from_slice(" \u{2014} ".as_bytes());
                    lsty.start(out);
                    let call = format!("{command} id:{id} {rest}");
                    out.extend_from_slice(call.trim_end().as_bytes());
                }
            }
        }
        Some(())
    }
}

/// Sets the `i`th of some tasks apart from the one before it.
fn apart(out: &mut Vec<u8>, i: usize) {
    if i > 0 {
        out.extend_from_slice(b", ");
    }
}

/// A message: its clauses, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Msg(Vec<Clause>);

impl Msg {
    /// The clauses, in order.
    pub fn clauses(&self) -> &[Clause] {
        &self.0
    }

    /// The clauses, to change them.
    pub fn clauses_mut(&mut self) -> &mut Vec<Clause> {
        &mut self.0
    }

    /// This message and `clause`.
    #[must_use]
    pub fn with(mut self, clause: impl Into<Clause>) -> Self {
        self.0.push(clause.into());
        self
    }

    /// The names, to place them.
    pub fn names_mut(&mut self) -> Vec<&mut Name> {
        let mut names = Vec::new();
        self.each_name(&mut |name| names.push(name));
        names
    }

    /// Gives each name to `each`, in the order the message says them.
    pub fn each_name<'a>(&'a mut self, each: &mut impl FnMut(&'a mut Name)) {
        self.0.iter_mut().for_each(|clause| clause.each_name(each));
    }

    /// Names each task by `name`, for a list on screen, and puts each list
    /// of tasks in the order of its rows, those no row shows after them.
    pub fn show(&mut self, mut name: impl FnMut(&mut Name)) {
        let mut each = |part: Names<'_>| match part {
            Names::One(one) => name(one),
            Names::Path(path) => path.iter_mut().for_each(&mut name),
            Names::Set(set) => {
                set.iter_mut().for_each(&mut name);
                in_rows(set, |n| n);
            }
            Names::Blockers(set) => {
                for b in &mut *set {
                    name(&mut b.0);
                }
                in_rows(set, |b| &b.0);
            }
        };
        self.0.iter_mut().for_each(|c| c.each_part(&mut each));
    }

    /// The first task the message names.
    pub fn first_name(&self) -> Option<Name> {
        let mut said = self.clone();
        said.names_mut().into_iter().next().cloned()
    }

    /// Whether it says that a write that stopped was finished, not given up.
    pub fn says_finish(&self) -> bool {
        let clause = self.clause();
        matches!(clause, Some(Clause::Pending(_, Settle::Finished)))
    }

    /// The one clause of a message that has one.
    pub fn clause(&self) -> Option<&Clause> {
        match self.0.as_slice() {
            [clause] => Some(clause),
            _ => None,
        }
    }

    /// Leaves out where the task went, as the message says it when it is
    /// shown on the row the task is on already.
    pub fn unmove(&mut self) {
        for clause in &mut self.0 {
            if let Clause::Moved { second: at, .. } | Clause::Archived(_, at) =
                clause
            {
                *at = None;
            }
        }
    }

    /// The task a note of a claim, or of whose claim a reopened task is
    /// back to, is about, and its place: a note names its task by its line.
    pub fn claimed(&self) -> Option<(&Name, Place)> {
        let (Clause::Of(name, Of::Claim(..) | Of::Reopened(None, Some(_)))
        | Clause::Of(_, Of::Reopened(Some(name), Some(_)))) = self.clause()?
        else {
            return None;
        };
        Some((name, name.place?))
    }

    /// Says what a move says the other way, as when it is undone or done
    /// again: the task is where it was, then the row it left. Gives each
    /// name of the message to `each`, with whether it is the row the task
    /// left, when this says where a task moved.
    pub fn turn_names(&mut self, mut each: impl FnMut(&mut Name, bool)) {
        if let [
            Clause::Moved {
                first,
                second,
                back,
            },
        ] = self.0.as_mut_slice()
        {
            *back = !*back;
            each(first, !*back);
            if let Some(second) = second {
                each(second, *back);
            }
        } else {
            self.each_name(&mut |n| each(n, false));
        }
    }

    /// Whether the message says anything where tasks are `selected`: one
    /// for a task alone says nothing there.
    pub fn says(&self, selected: bool) -> bool {
        let mut said = self.clone();
        !(selected && said.names_mut().iter().any(|n| n.role == Role::Alone))
    }

    /// The bytes of the message, with `name` writing each task and `lsty`
    /// starting each command, read only for one. Where the person has
    /// `selected` tasks, a command is aimed at them: the targets of a call
    /// are left out, and a message for one task alone says nothing.
    pub fn render(
        &self,
        name: impl Fn(&Name, &mut Vec<u8>),
        lsty: impl Deref<Target: Borrow<Lsty>>,
        selected: bool,
    ) -> Vec<u8> {
        render_all(std::slice::from_ref(self), name, lsty, selected)
    }

    /// The bytes the command line prints.
    pub fn cli(&self) -> Vec<u8> {
        self.render(Name::cli, &Lsty::CLI, false)
    }

    /// The text the command line prints, as [`super::lossy`] reads it.
    pub fn text(&self) -> String {
        super::text_of(self.cli())
    }

    /// The parts of the message, `None` when it says nothing where tasks
    /// are `selected`.
    fn parts(
        &self,
        name: &impl Fn(&Name, &mut Vec<u8>),
        lsty: &impl Deref<Target: Borrow<Lsty>>,
        selected: bool,
    ) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        for (i, clause) in self.0.iter().enumerate() {
            let prev = i.checked_sub(1).and_then(|p| self.0.get(p));
            let set = prev.map_or("", |p| words::between(p, clause));
            out.extend_from_slice(set.as_bytes());
            for part in words::parts(clause) {
                part.say(&mut out, name, (lsty, selected))?;
            }
        }
        Some(out)
    }
}

/// Puts `bytes` after `out`, taking owned ones as they are when `out` is
/// empty.
fn append(out: &mut Vec<u8>, bytes: Cow<'_, [u8]>) {
    if out.is_empty()
        && let Cow::Owned(bytes) = bytes
    {
        *out = bytes;
    } else {
        out.extend_from_slice(&bytes);
    }
}

/// The bytes of `msgs`, each as [`Msg::render`] gives it, those that say
/// nothing left out, set apart as the clauses of one message are.
pub fn render_all(
    msgs: &[Msg],
    name: impl Fn(&Name, &mut Vec<u8>),
    lsty: impl Deref<Target: Borrow<Lsty>>,
    selected: bool,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev: Option<&Clause> = None;
    for msg in msgs {
        let Some(said) = msg.parts(&name, &lsty, selected) else {
            continue;
        };
        let (Some(first), Some(last)) = (msg.0.first(), msg.0.last()) else {
            continue;
        };
        if said.is_empty() {
            continue;
        }
        if let Some(p) = prev {
            out.extend_from_slice(words::between(p, first).as_bytes());
        }
        append(&mut out, said.into());
        prev = Some(last);
    }
    out
}

impl From<Clause> for Msg {
    fn from(clause: Clause) -> Self {
        Self(vec![clause])
    }
}

impl From<Fail> for Msg {
    fn from(fail: Fail) -> Self {
        Clause::Fail(fail).into()
    }
}

impl From<Hint> for Clause {
    fn from(hint: Hint) -> Self {
        Self::Hint(Before::default(), hint)
    }
}

impl From<Hint> for Msg {
    fn from(hint: Hint) -> Self {
        Clause::from(hint).into()
    }
}

impl From<Words> for Msg {
    fn from(words: Words) -> Self {
        Hint::Words(words).into()
    }
}

impl From<Fixed> for Msg {
    fn from(said: Fixed) -> Self {
        Clause::Said(said).into()
    }
}

impl From<Count> for Msg {
    fn from(count: Count) -> Self {
        Clause::Count(count).into()
    }
}

impl Clause {
    /// The names of the clause, in the order it says them.
    pub fn names_mut(&mut self) -> Vec<&mut Name> {
        let mut names = Vec::new();
        self.each_name(&mut |name| names.push(name));
        names
    }

    /// Gives each name of the clause to `each`, in the order it says them.
    pub fn each_name<'a>(&'a mut self, each: &mut impl FnMut(&'a mut Name)) {
        self.each_part(&mut |part| match part {
            Names::One(name) => each(name),
            Names::Set(names) | Names::Path(names) => {
                names.iter_mut().for_each(&mut *each);
            }
            Names::Blockers(set) => {
                for b in set {
                    each(&mut b.0);
                }
            }
        });
    }

    /// Gives the names of the clause to `each`, in the order it says them,
    /// each list of them whole.
    fn each_part<'a>(&'a mut self, each: &mut impl FnMut(Names<'a>)) {
        match self {
            Self::Of(name, of) => {
                each(Names::One(name));
                of.each_part(each);
            }
            Self::Moved { first, second, .. } => {
                each(Names::One(first));
                second.iter_mut().map(Names::One).for_each(each);
            }
            Self::Archived(_, name) => {
                name.iter_mut().map(Names::One).for_each(each);
            }
            Self::IdTaken(_, name)
            | Self::Mismatch(name, ..)
            | Self::FinishedMove(name, _) => each(Names::One(name)),
            Self::Relinked(names)
            | Self::ChangedSince(names)
            | Self::Unblocked(names)
            | Self::Followed(names, _)
            | Self::Twins(_, _, names) => each(Names::Set(names)),
            Self::Cycle(names, _) => each(Names::Path(names)),
            Self::Blocked(name, blockers, _) => {
                each(Names::One(name));
                each(Names::Blockers(blockers));
            }
            Self::Hint(_, hint) | Self::Tail(_, hint) => hint.each_part(each),
            Self::IdInBoth(..)
            | Self::IdOnLinesOf(..)
            | Self::IdLeftIn(..)
            | Self::Unrestored(_)
            | Self::DependentChanged(..)
            | Self::DependentGone(..)
            | Self::Count(_)
            | Self::NothingReady(_)
            | Self::Said(_)
            | Self::Way(..)
            | Self::NoTask(_)
            | Self::Screen(_)
            | Self::TakesNoTasks(_)
            | Self::Fail(_)
            | Self::Logged(_)
            | Self::Command(_)
            | Self::Pending(..)
            | Self::Stopped(..) => {}
        }
    }
}

impl Of {
    fn each_part<'a>(&'a mut self, each: &mut impl FnMut(Names<'a>)) {
        match self {
            Self::Waits(_, names, _) | Self::Stopped(names, _) => {
                each(Names::Set(names));
            }
            Self::BlockedBy(blockers, _) => {
                each(Names::Blockers(blockers));
            }
            Self::Reopened(at, _) => {
                at.iter_mut().map(Names::One).for_each(each);
            }
            Self::Fixed(_)
            | Self::Started(_)
            | Self::StartedBy(..)
            | Self::Resumed(_)
            | Self::StartsOn(_)
            | Self::Done(..)
            | Self::Due(_)
            | Self::Line(_)
            | Self::HasNo(_)
            | Self::HasNoTerm(_)
            | Self::Untagged(_)
            | Self::Tagged(_)
            | Self::AlreadyHas(_)
            | Self::Reset(..)
            | Self::NotDates(_)
            | Self::NotValid(_)
            | Self::FirstCounts(_)
            | Self::IsId(..)
            | Self::IsNowId(..)
            | Self::AlreadyHasId(_)
            | Self::AlreadyIn(_)
            | Self::Pass(..)
            | Self::Prioritized(_)
            | Self::Reprioritized(..)
            | Self::HasPriority(_)
            | Self::Added(..)
            | Self::NextAdded(..)
            | Self::Claim(..) => {}
        }
    }
}

impl Hint {
    fn each_part<'a>(&'a mut self, each: &mut impl FnMut(Names<'a>)) {
        match self {
            Self::Run(call) | Self::StartFirst(call) => {
                each(Names::Path(call.names_mut()));
            }
            Self::NowOn(_, names) => each(Names::Set(names)),
            Self::Undep(task, on) => {
                each(Names::One(task));
                each(Names::Set(on));
            }
            Self::Blocked(or) => {
                if let Some(or) = or.as_deref_mut() {
                    or.each_part(each);
                }
            }
            Self::NewId(name, _) | Self::RenewId(name, _) => {
                each(Names::One(name));
            }
            Self::ById(_)
            | Self::PriorityFirst(_)
            | Self::Usage(_)
            | Self::Words(_)
            | Self::KeptIn(_) => {}
        }
    }
}

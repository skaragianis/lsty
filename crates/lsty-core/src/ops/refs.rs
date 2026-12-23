//! References to tasks on the command line: `12`, `id:k3f9` and
//! `done:12`, alone or in a comma list.

use std::borrow::Cow;

use super::{
    expect::{self, Expect},
    landing::{Landing, list_changed},
};
use crate::{
    errs::{
        Accepted, At, Clause, Code, Error, Field, Invalid, Name, Nr, Result,
        Source, Usage, Words, help_hint,
    },
    list::{self, Snapshot, Task},
    todotxt::Id,
};

/// What a reference names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Key {
    /// A line of a file; the number can be zero or past the end. Only a
    /// line can be guarded.
    Line {
        source: Source,
        nr: i64,
        expect: Option<Expect>,
    },
    /// The task that carries an id, in whichever file it is.
    Id(Id),
}

/// A target whose line, if it names one, is a line of the files now: only
/// a landing ([`Target::land`]), a task of them ([`Landed::of_task`]) or a
/// reading that is them ([`resolve`]) gives one.
#[derive(Debug)]
pub(super) struct Landed<'t>(Cow<'t, Target>);

impl Landed<'_> {
    /// The task `task` of the files now, which messages call `given`.
    pub(super) fn of_task(task: &Task, given: &str) -> Self {
        let nr = i64::from(task.nr().get());
        Self(Cow::Owned(Target::at(task.source(), nr).written(given)))
    }

    /// The target.
    pub(super) fn target(&self) -> &Target {
        &self.0
    }

    /// The file and the line number now of a reference by number; the
    /// number can be zero or past the end of the file. `None` for an
    /// `id:` reference.
    pub(super) fn line(&self) -> Option<(Source, i64)> {
        match self.target().key {
            Key::Line { source, nr, .. } => Some((source, nr)),
            Key::Id(_) => None,
        }
    }
}

/// One reference as given: a line or an id, and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    key: Key,
    given: Option<String>,
    /// Whether a task of the done file is accepted.
    pub(super) archived: bool,
}

impl Target {
    /// Line `nr` of the todo file, with no reference as written.
    pub const fn todo(nr: i64) -> Self {
        Self::at(Source::Todo, nr)
    }

    /// The task that carries `id`, in whichever file it is.
    pub(crate) const fn by_id(id: Id) -> Self {
        Self::new(Key::Id(id))
    }

    /// Line `nr` of the file `source`, with no reference as written.
    pub const fn at(source: Source, nr: i64) -> Self {
        Self::new(Key::Line {
            source,
            nr,
            expect: None,
        })
    }

    const fn new(key: Key) -> Self {
        Self {
            key,
            given: None,
            archived: false,
        }
    }

    /// Records the reference as written, which messages use.
    #[must_use]
    pub(super) fn written(mut self, given: &str) -> Self {
        self.given = Some(given.to_owned());
        self
    }

    /// Names the task by `id`, in place of its number and the text typed.
    pub(super) fn take_id(&mut self, id: Id) {
        self.key = Key::Id(id);
        self.given = None;
    }

    /// Accepts a task of the done file too.
    #[must_use]
    pub(crate) const fn archived(mut self) -> Self {
        self.archived = true;
        self
    }

    /// Guards the target: the line it names must still have `text`. When
    /// `exact`, the task's text must equal it; otherwise it must be a
    /// fragment of the raw line or of the text. Runs of white space count
    /// as one space either way.
    /// An `id:` reference takes no guard: this leaves it as it is.
    pub fn set_expect(&mut self, text: impl Into<Vec<u8>>, exact: bool) {
        if let Key::Line { expect, .. } = &mut self.key {
            *expect = Some(Expect::new(text, exact));
        }
    }

    /// The guard, when the target has one.
    pub(crate) const fn expect(&self) -> Option<&Expect> {
        match &self.key {
            Key::Line { expect, .. } => expect.as_ref(),
            Key::Id(_) => None,
        }
    }

    /// The target as it stands after `landing`: the same line at its number
    /// now; as it is when the action was aimed from no reading.
    ///
    /// # Errors
    ///
    /// `expect_mismatch` when the line is not there to write, by the
    /// rule of [`Landing::line`].
    pub fn landed(&self, landing: Option<&Landing>) -> Result<Self> {
        let Some(landing) = landing else {
            return Ok(self.clone());
        };
        let landed = self.land(landing).ok_or_else(list_changed)?;
        Ok(landed.0.into_owned())
    }

    /// The target at its line after `landing`; `None` when the line is not
    /// there to write, by the rule of [`Landing::line`].
    #[inline]
    pub(super) fn land(&self, landing: &Landing) -> Option<Landed<'_>> {
        if landing.is_same() {
            return Some(Landed(Cow::Borrowed(self)));
        }
        self.moved(landing)
    }

    /// [`Self::land`] where a line may stand elsewhere.
    #[cold]
    fn moved(&self, landing: &Landing) -> Option<Landed<'_>> {
        let Key::Line { source, nr, .. } = self.key else {
            return Some(Landed(Cow::Borrowed(self)));
        };
        let Ok(index) = usize::try_from(nr - 1) else {
            return Some(Landed(Cow::Borrowed(self)));
        };
        let to = landing.line(source, index)?;
        if to == index {
            return Some(Landed(Cow::Borrowed(self)));
        }
        let mut target = self.clone();
        if let Key::Line { nr, .. } = &mut target.key {
            *nr = i64::try_from(to + 1).unwrap_or(i64::MAX);
        }
        target.given = None;
        Some(Landed(Cow::Owned(target)))
    }

    /// A bare number read as the place of a row in a list shown: the target
    /// at the line `line` gives for it. Its reference is then that line's,
    /// except of a number written `012`, which keeps its text.
    /// `done:` and `id:` references stay as they are.
    ///
    /// # Errors
    ///
    /// `no_task` when `line` gives none: no row has that place.
    pub fn placed(
        mut self,
        line: impl FnOnce(u32) -> Option<At>,
    ) -> Result<Self> {
        let Key::Line {
            source: Source::Todo,
            nr,
            ..
        } = self.key
        else {
            return Ok(self);
        };
        let Some(At { source, nr: to }) =
            u32::try_from(nr).ok().and_then(line)
        else {
            return Err(no_task(&self));
        };
        self.key = Key::Line {
            source,
            nr: i64::from(to.get()),
            expect: None,
        };
        Ok(self)
    }

    /// The target, refusing a task of the done file again.
    #[must_use]
    pub(super) const fn current_only(mut self) -> Self {
        self.archived = false;
        self
    }

    /// The file of a reference by number; `None` for an `id:` reference.
    pub const fn source(&self) -> Option<Source> {
        match self.key {
            Key::Line { source, .. } => Some(source),
            Key::Id(_) => None,
        }
    }

    /// The id the target names, when it is an `id:` reference.
    pub const fn id(&self) -> Option<&Id> {
        match &self.key {
            Key::Id(id) => Some(id),
            Key::Line { .. } => None,
        }
    }

    /// The reference as written, none when it was built in code.
    pub fn given(&self) -> Option<&str> {
        self.given.as_deref()
    }

    /// Whether [`Target::reference`] is [`Target::handle`] after `id:`.
    pub(super) fn is_id_typed(&self) -> bool {
        match self.given() {
            Some(given) => given.starts_with("id:"),
            None => self.id().is_some(),
        }
    }

    /// How messages name the target: the reference as written without
    /// `id:`, or its id, or its number, with `done:` before a number in
    /// the done file.
    pub fn handle(&self) -> String {
        let text = self.reference();
        match text.strip_prefix("id:") {
            Some(id) => id.to_owned(),
            None => text,
        }
    }

    /// `name` as this reference calls it.
    pub(super) fn naming(&self, name: Name) -> Name {
        let typed = self.reference();
        Name {
            // also a line found again for a task that was named by its id
            by_id: typed.starts_with("id:"),
            ..name.typed(typed)
        }
    }

    /// The reference as written, or as it would be written for the key:
    /// text that a command takes again.
    pub fn reference(&self) -> String {
        if let Some(given) = &self.given {
            return given.clone();
        }
        match &self.key {
            Key::Id(id) => format!("id:{id}"),
            Key::Line { source, nr, .. } => source.numbered(nr),
        }
    }
}

/// Reads a comma list of references: `12`, `id:k3f9` or `done:12`. Commas at
/// its ends (`3,` of `3, 5`) are skipped, so a word of only commas, or none,
/// is no references; an empty item inside is no reference.
pub fn parse_refs(arg: &str) -> Result<Vec<Target>> {
    let list = arg.trim_matches(',');
    if list.is_empty() {
        return Ok(Vec::new());
    }
    list.split(',').map(parse_ref).collect()
}

/// [`parse_refs`] of a word that must name a task.
pub fn parse_some(arg: &str) -> Result<Vec<Target>> {
    let refs = parse_refs(arg)?;
    let none =
        Error::new(Code::Usage, Usage::MissingArgument).with_hint(help_hint());
    if refs.is_empty() { Err(none) } else { Ok(refs) }
}

/// Reads the one reference a command takes; a comma list is a usage
/// error.
pub fn parse_one(command: &str, arg: &str) -> Result<Target> {
    let [only] = <[Target; 1]>::try_from(parse_some(arg)?).map_err(|_| {
        Error::new(Code::Usage, Usage::OneReference(command.into()))
            .with_hint(help_hint())
    })?;
    Ok(only)
}

fn parse_ref(text: &str) -> Result<Target> {
    if let Some(id) = text.strip_prefix("id:").filter(|id| !id.is_empty()) {
        let id = Id::new(id).ok_or_else(|| invalid_id(id))?;
        // Written as its key is: nothing to keep.
        return Ok(Target::by_id(id));
    }
    let (source, digits) = match text.strip_prefix("done:") {
        Some(rest) => (Source::Done, rest),
        None => (Source::Todo, text),
    };
    let all_digits = digits.bytes().all(|b| b.is_ascii_digit());
    match digits.parse::<i64>() {
        Ok(nr) if all_digits => {
            let at = Target::at(source, nr);
            // Only a number its key writes otherwise (`012`) is kept.
            let padded = digits.len() > 1 && digits.starts_with('0');
            Ok(if padded { at.written(text) } else { at })
        }
        _ => Err(Error::new(Code::Usage, Invalid::NotAReference(text.into()))
            .with_hint(Words::RefForms)),
    }
}

/// The error for an id that lsty may not write.
pub(super) fn invalid_id(id: &str) -> Error {
    let failed = Invalid::NotAnId(id.into()).into();
    Error::invalid_value(failed, id, &[Accepted::Id])
        .with_field("field", Field::Str("id".to_owned()))
}

/// The task a target names; a blank line or a line past the end is
/// `no_task`.
/// The snapshot is the reading the target was given from.
pub fn resolve<'s>(snap: &'s Snapshot, target: &Target) -> Result<&'s Task> {
    let read = Landed(Cow::Borrowed(target));
    find(snap, &read)?.ok_or_else(|| no_task(target))
}

/// The task a target names in the files now, `snap`: `None` for a blank
/// line, `no_task` for a line that is not in the file.
pub(super) fn find<'s>(
    snap: &'s Snapshot,
    landed: &Landed<'_>,
) -> Result<Option<&'s Task>> {
    let target = landed.target();
    let (source, number) = match &target.key {
        Key::Id(id) => return snap.by_id(id.as_str()).map(Some),
        Key::Line { source, nr, .. } => (*source, *nr),
    };
    let nr = u32::try_from(number)
        .ok()
        .and_then(Nr::new)
        .filter(|nr| nr.index() < snap.file(source).lines.len());
    let task = nr.and_then(|nr| snap.at(source, nr));
    expect::check(snap, task, target, (source, number))?;
    nr.map(|_| task).ok_or_else(|| no_task(target))
}

pub(super) fn no_task(target: &Target) -> Error {
    match &target.key {
        Key::Line { nr, .. } => {
            let said = Clause::NoTask(target.handle());
            Error::new(Code::NoTask, said).with_field("nr", Field::Int(*nr))
        }
        Key::Id(id) => list::no_task(id.as_str().as_bytes()),
    }
}

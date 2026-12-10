//! A message as data: plain text and the tasks it names.

use std::borrow::Cow;

use super::{Id, Nr, Source};

/// The list a name's line number belongs to: `Written` is the list the
/// write leaves, `Read` the list the operation read under the lock (a task
/// the write removed, a refusal); a line that list does not have (one a
/// refused write would only have added, an edit's task gone) has no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The line in the list the write left.
    Written(Nr),
    /// The line in the list the operation read: a task the write
    /// removed, and every name in a refusal.
    Read(Nr),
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
}

/// A task a message names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// What the command line prints for it: the reference the caller
    /// wrote, or the line as the operation read it.
    pub typed: String,
    /// The task's `id:`, if it has one that lsty may write: a command takes
    /// it back.
    pub id: Option<Id>,
    /// The file the line is in.
    pub source: Source,
    /// The line, if it has one.
    pub place: Option<Place>,
    /// The staged row it is, while the operation runs.
    pub(crate) row: Option<LineRef>,
    /// The line the task had before the write, for a name that says where
    /// the task went.
    pub from: Option<(Source, Place)>,
    pub(crate) role: Role,
}

impl Name {
    /// How the command line names the task.
    pub fn cli(&self) -> String {
        self.typed.clone()
    }

    /// Moves every line this name holds, each with its file, by `to`.
    pub fn map_places(&mut self, mut to: impl FnMut(Source, Place) -> Place) {
        let source = self.source;
        self.place = self.place.map(|place| to(source, place));
        self.from =
            self.from.map(|(source, place)| (source, to(source, place)));
    }

    /// A name that is not a row of a staged file.
    pub(crate) fn new(
        typed: String,
        id: Option<&[u8]>,
        source: Source,
        place: Option<Place>,
    ) -> Self {
        Self {
            typed,
            id: id.and_then(Id::new),
            source,
            place,
            row: None,
            from: None,
            role: Role::Plain,
        }
    }

    /// What a message says for this name, `name` writing a task: a target
    /// of a call is left out where a task is `selected`, and a task a
    /// command is for alone leaves the whole message out (`None`).
    fn said(
        &self,
        name: &impl Fn(&Self) -> String,
        selected: bool,
    ) -> Option<String> {
        if self.role == Role::Plain {
            return Some(name(self));
        }
        let text = if selected { String::new() } else { name(self) };
        match (self.role, text.is_empty()) {
            (Role::Alone, true) => None,
            (_, true) => Some(text),
            _ => Some(format!(" {text}")),
        }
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

    /// This name for the line `row` of the list the write leaves, which is
    /// line `nr` of it.
    pub(crate) fn written(mut self, nr: Nr, row: LineRef) -> Self {
        self.place = Some(Place::Written(nr));
        self.row = Some(row);
        self
    }

    /// This name for the line the operation read, even when the task is
    /// still in the list the write leaves: the one a message that says
    /// where it went starts with.
    #[must_use]
    pub(crate) fn read(mut self) -> Self {
        self.row = None;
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

    /// A message that starts with this name and goes on with `text`.
    pub fn then(self, text: impl AsRef<[u8]>) -> Msg {
        Msg::from(self).then(text)
    }
}

/// Names a line of the snapshot, or one staged, for the whole
/// transaction, however lines are inserted, moved or removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineRef {
    pub(crate) source: Source,
    pub(crate) index: usize,
}

/// A piece of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Text, which may be the text of a task and is never read again.
    Text(Vec<u8>),
    /// A task.
    Name(Name),
    /// The program a command a message names runs in: `lsty ` on the
    /// command line, `:` in the TUI.
    Lsty,
}

/// What a note of a claim a human's key ended says last when the human has
/// it now.
pub(crate) const NOW_YOURS: &str = "; now yours";

/// How a note says the claim of a task was touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phrase {
    /// The task is claimed by the holder.
    Is,
    /// An agent took the claim over from the holder.
    TakenOver,
    /// A human's key ended the claim of the holder.
    Was,
}

impl Phrase {
    /// The words between the task and the holder.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::Is => " is claimed by ",
            Self::TakenOver => " taken over from ",
            Self::Was => " was claimed by ",
        }
    }
}

/// What a message that a reader acts on says, with the values it says it
/// of; the words are made from them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// A task moved.
    Moved {
        /// The row the task left; when `back`, the row it is at.
        first: Name,
        /// The row it went to; when `back`, the row it left.
        second: Name,
        /// Whether the move was undone.
        back: bool,
    },
    /// A retry finished the interrupted move of a task.
    FinishedMove {
        /// The task, at the reference its target used.
        at: Name,
    },
    /// Dependents were linked again.
    Relinked(Vec<Name>),
    /// The next occurrence of a recurring task was added.
    NextAdded {
        /// The recurring task.
        name: Name,
        /// The text of the new occurrence.
        next: Vec<u8>,
        /// Why it is due.
        why: String,
    },
    /// A claim was touched.
    Claim {
        /// The task.
        name: Name,
        /// How the claim was touched.
        how: Phrase,
        /// Who has the claim.
        holder: Vec<u8>,
        /// Whether it is the human's now.
        yours: bool,
    },
    /// A task was given an id.
    IdGiven {
        /// The task.
        name: Name,
        /// The id.
        id: String,
    },
    /// A task was stopped for waiting on another.
    Stopped(Msg),
    /// A write brought in a loop of open tasks: an undo or redo says it
    /// as its own write finds it.
    Looped(Msg),
    /// A task was reopened.
    BackTo {
        /// The task, where it stands now.
        name: Name,
        /// What the message says before whose claim it is back to.
        reopened: Msg,
        /// Whose claim it is back to.
        back: Vec<u8>,
    },
    /// A done task was put into another file.
    Archived {
        /// The name of the file.
        file: String,
        /// The task, as it stands there.
        at: Name,
    },
}

impl Note {
    /// The names of the note, in the order it says them.
    fn names_mut(&mut self) -> Vec<&mut Name> {
        match self {
            Self::Moved { first, second, .. } => vec![first, second],
            Self::Relinked(names) => names.iter_mut().collect(),
            Self::NextAdded { name, .. }
            | Self::Claim { name, .. }
            | Self::IdGiven { name, .. }
            | Self::FinishedMove { at: name }
            | Self::Archived { at: name, .. } => vec![name],
            Self::BackTo { name, reopened, .. } => {
                let mut names = reopened.names_mut();
                names.push(name);
                names
            }
            Self::Stopped(said) | Self::Looped(said) => said.names_mut(),
        }
    }

    /// What the note says when it is shown on the row the task is on
    /// already: where it went is left out.
    fn unmoved(&self) -> Msg {
        if let Self::Moved { first, back, .. } = self {
            first
                .clone()
                .then(if *back { " moved back" } else { " moved" })
        } else if let Self::Archived { file, .. } = self {
            Msg::from(format!("archived to {file}"))
        } else {
            self.said()
        }
    }

    /// What the note says.
    fn said(&self) -> Msg {
        match self {
            Self::Moved { second, back, .. } => self
                .unmoved()
                .then(if *back { " from " } else { " to " })
                .and(second.clone()),
            Self::FinishedMove { at } => {
                Msg::from("finished an interrupted move of ").and(at.clone())
            }
            Self::Relinked(names) => {
                Msg::from("relinked ").and_list(names.iter().cloned())
            }
            Self::NextAdded { name, next, why } => name
                .clone()
                .then(" next: ")
                .then(next)
                .then(format!(" ({why})")),
            Self::Claim {
                name,
                how,
                holder,
                yours,
            } => name.clone().then(how.words()).then(holder).then(if *yours {
                NOW_YOURS
            } else {
                ""
            }),
            Self::IdGiven { name, id } => {
                name.clone().then(format!(" is id:{id}"))
            }
            Self::BackTo { reopened, back, .. } => reopened.clone().then(back),
            Self::Stopped(said) | Self::Looped(said) => said.clone(),
            Self::Archived { at, .. } => {
                self.unmoved().then(" as ").and(at.clone())
            }
        }
    }
}

/// What a message says: text and the tasks it names, in order, or a note a
/// reader acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Body {
    Free(Vec<Part>),
    Note(Box<Note>),
}

/// A message: a template of text and the tasks it names, in order, and
/// what it says when it is one a reader acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    body: Body,
}

impl Default for Msg {
    fn default() -> Self {
        Self {
            body: Body::Free(Vec::new()),
        }
    }
}

impl Msg {
    /// The parts, in order.
    #[cfg(test)]
    pub(crate) fn parts(&self) -> Vec<Part> {
        self.parts_ref().into_owned()
    }

    fn parts_ref(&self) -> Cow<'_, [Part]> {
        match &self.body {
            Body::Free(parts) => Cow::Borrowed(parts),
            Body::Note(note) => Cow::Owned(note.said().into_parts()),
        }
    }

    fn into_parts(self) -> Vec<Part> {
        match self.body {
            Body::Free(parts) => parts,
            Body::Note(note) => note.said().into_parts(),
        }
    }

    /// The names, to place them.
    pub fn names_mut(&mut self) -> Vec<&mut Name> {
        match &mut self.body {
            Body::Free(parts) => parts
                .iter_mut()
                .filter_map(|part| match part {
                    Part::Name(name) => Some(name),
                    Part::Text(_) | Part::Lsty => None,
                })
                .collect(),
            Body::Note(note) => note.names_mut(),
        }
    }

    /// The first task the message names.
    pub fn first_name(&self) -> Option<Name> {
        self.parts_ref().iter().find_map(|part| match part {
            Part::Name(name) => Some(name.clone()),
            Part::Text(_) | Part::Lsty => None,
        })
    }

    /// What the message says, when it is a note a reader acts on.
    pub fn note(&self) -> Option<&Note> {
        match &self.body {
            Body::Note(note) => Some(note),
            Body::Free(_) => None,
        }
    }

    fn of(note: Note) -> Self {
        Self {
            body: Body::Note(Box::new(note)),
        }
    }

    /// Says that the task `from` moved to the row `to`.
    pub fn moved(from: Name, to: Name) -> Self {
        Self::of(Note::Moved {
            first: from,
            second: to,
            back: false,
        })
    }

    /// Says that a retry finished the interrupted move of the task `at`.
    pub fn finished_move(at: Name) -> Self {
        Self::of(Note::FinishedMove { at })
    }

    /// Says that the dependents of the moved lines `nrs` were linked again.
    pub fn relinked(nrs: impl IntoIterator<Item = Name>) -> Self {
        Self::of(Note::Relinked(nrs.into_iter().collect()))
    }

    /// Says that `next`, with the `why` it is due, is the new occurrence
    /// of the recurring task `name`.
    pub fn next_added(name: Name, next: impl AsRef<[u8]>, why: &str) -> Self {
        Self::of(Note::NextAdded {
            name,
            next: next.as_ref().to_vec(),
            why: why.to_owned(),
        })
    }

    /// Says that the task `name` is now the `id`.
    pub fn id_given(name: Name, id: impl std::fmt::Display) -> Self {
        Self::of(Note::IdGiven {
            name,
            id: id.to_string(),
        })
    }

    /// Says that `holder` has the claim of the task `name`, as `how`; and
    /// that it is the human's now, when `yours`.
    pub fn claim(
        name: Name,
        how: Phrase,
        holder: impl AsRef<[u8]>,
        yours: bool,
    ) -> Self {
        Self::of(Note::Claim {
            name,
            how,
            holder: holder.as_ref().to_vec(),
            yours,
        })
    }

    /// Says that the done task `at` was put into the file `file`.
    pub fn archived(file: impl std::fmt::Display, at: Name) -> Self {
        Self::of(Note::Archived {
            file: file.to_string(),
            at,
        })
    }

    /// What the message says when it is shown on the row the task is on
    /// already: where it went is left out.
    #[must_use]
    pub fn unmoved(&self) -> Self {
        self.note().map_or_else(|| self.clone(), Note::unmoved)
    }

    /// Says that a task was stopped, as `said` says.
    pub fn stopped(said: Self) -> Self {
        Self::of(Note::Stopped(said))
    }

    /// Says that a write brought in a loop, as `said` says.
    pub fn looped(said: Self) -> Self {
        Self::of(Note::Looped(said))
    }

    /// Says that the task `name`, `reopened`, is back to a claim, as
    /// `back` says; with no `back` it says no more than `reopened`.
    pub fn back_to(name: Name, reopened: Self, back: Vec<u8>) -> Self {
        if back.is_empty() {
            reopened
        } else {
            Self::of(Note::BackTo {
                name,
                reopened,
                back,
            })
        }
    }

    /// The task a note of a claim, or of whose claim a reopened task is
    /// back to, is about.
    pub fn claimed(&self) -> Option<&Name> {
        if let Some(Note::Claim { name, .. } | Note::BackTo { name, .. }) =
            self.note()
        {
            Some(name)
        } else {
            None
        }
    }

    /// Says what a move says the other way, as when it is undone or done
    /// again: the task is where it was, then the row it left. Gives each
    /// name of the message to `each`, with whether it is the row the task
    /// left, when this says where a task moved.
    pub fn turn_names(&mut self, mut each: impl FnMut(&mut Name, bool)) {
        if let Body::Note(note) = &mut self.body
            && let Note::Moved {
                first,
                second,
                back,
            } = &mut **note
        {
            *back = !*back;
            each(first, !*back);
            each(second, *back);
        } else {
            self.names_mut().into_iter().for_each(|n| each(n, false));
        }
    }

    /// This message and `text`, which adds no part when it is empty. It no
    /// longer says what it did.
    #[must_use]
    pub fn then(self, text: impl AsRef<[u8]>) -> Self {
        let text = text.as_ref();
        self.push((!text.is_empty()).then(|| Part::Text(text.to_vec())))
    }

    /// This message and a task. It no longer says what it did.
    #[must_use]
    pub fn and(self, name: Name) -> Self {
        self.push(Some(Part::Name(name)))
    }

    /// This message and the program a command runs in: the command it goes
    /// on with is written for the caller.
    #[must_use]
    pub fn lsty(self) -> Self {
        self.push(Some(Part::Lsty))
    }

    /// This message and what `other` says.
    #[must_use]
    pub fn join(self, other: Self) -> Self {
        let mut parts = self.into_parts();
        parts.extend(other.into_parts());
        Self {
            body: Body::Free(parts),
        }
    }

    fn push(self, part: Option<Part>) -> Self {
        let mut parts = self.into_parts();
        parts.extend(part);
        Self {
            body: Body::Free(parts),
        }
    }

    /// This message and the tasks `names`, set apart by commas.
    #[must_use]
    pub fn and_list(mut self, names: impl IntoIterator<Item = Name>) -> Self {
        for (i, name) in names.into_iter().enumerate() {
            if i > 0 {
                self = self.then(", ");
            }
            self = self.and(name);
        }
        self
    }

    /// The bytes of the message, with `name` writing each task and `lsty`
    /// the program of a command. Where the person has `selected` tasks, a
    /// command is aimed at them: the targets of a call are left out, and a
    /// message for one task alone says nothing.
    pub fn render(
        &self,
        name: impl Fn(&Name) -> String,
        lsty: &str,
        selected: bool,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        for part in &*self.parts_ref() {
            match part {
                Part::Text(text) => out.extend_from_slice(text),
                Part::Name(n) => match n.said(&name, selected) {
                    Some(text) => out.extend_from_slice(text.as_bytes()),
                    None => return Vec::new(),
                },
                Part::Lsty => out.extend_from_slice(lsty.as_bytes()),
            }
        }
        out
    }

    /// The bytes the command line prints.
    pub fn cli(&self) -> Vec<u8> {
        self.render(Name::cli, "lsty ", false)
    }
}

impl From<Name> for Msg {
    fn from(name: Name) -> Self {
        Self {
            body: Body::Free(vec![Part::Name(name)]),
        }
    }
}

impl From<&str> for Msg {
    fn from(text: &str) -> Self {
        Self::default().then(text)
    }
}

impl From<String> for Msg {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl From<Vec<u8>> for Msg {
    fn from(text: Vec<u8>) -> Self {
        Self::default().then(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(typed: &str, place: Place) -> Name {
        Name::new(typed.to_owned(), None, Source::Done, Some(place))
    }

    #[test]
    fn renders_names_by_the_function_and_text_as_it_is() {
        let nr = Nr::new(4).unwrap();
        let said = name("done:4", Place::Read(nr))
            .then(" and ")
            .and(name("k3f9", Place::Written(nr)))
            .then(" \u{1}%n{}");
        assert_eq!(said.cli(), b"done:4 and k3f9 \x01%n{}");
        assert_eq!(
            said.render(|_| "X".into(), ":", false),
            b"X and X \x01%n{}"
        );
        let run = Msg::from("use ")
            .lsty()
            .then("do")
            .and(name("2", Place::Read(nr)).called());
        assert_eq!(run.cli(), b"use lsty do 2");
        assert_eq!(run.render(|_| "9".into(), ":", false), b"use :do 9");
        assert_eq!(run.render(|_| "9".into(), ":", true), b"use :do");
        let alone =
            Msg::from("use del").and(name("2", Place::Read(nr)).alone());
        assert_eq!(alone.render(|_| "9".into(), ":", true), b"");
        assert_eq!(alone.render(|_| String::new(), ":", false), b"");
        let none = run.render(|_| String::new(), ":", false);
        assert_eq!(none, b"use :do");
    }
}

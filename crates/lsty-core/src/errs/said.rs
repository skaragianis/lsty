//! A message as data: plain text and the tasks it names.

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

/// How a message names a task no row shows: by its `id:` when lsty may
/// write it, else by its line, `line 3` for a todo line and `done:3` for
/// the done file's.
pub fn unplaced(source: Source, nr: Nr, id: Option<&Id>) -> String {
    id.map_or_else(
        || match source {
            Source::Todo => format!("line {nr}"),
            Source::Done => source.numbered(nr),
        },
        |id| format!("id:{id}"),
    )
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
    pub(crate) row: Option<(Source, usize)>,
    /// The line the task had before the write, for a name that says where
    /// the task went.
    pub from: Option<(Source, Place)>,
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
        }
    }

    /// This name for the line `row` of the list the write leaves, which is
    /// line `nr` of it.
    pub(crate) fn written(mut self, nr: Nr, row: (Source, usize)) -> Self {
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

/// A piece of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Text, which may be the text of a task and is never read again.
    Text(Vec<u8>),
    /// A task.
    Name(Name),
}

/// What a message that says where a task moved says between the name of the
/// row it left and that of the row it went to.
const MOVED_TO: &[u8] = b" moved to ";
/// What a message that says where an undone move went says between its
/// names: the row the task is at, then the row it left. A redone move says
/// `MOVED_TO` again.
const MOVED_BACK: &[u8] = b" moved back from ";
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
    fn words(self) -> &'static [u8] {
        match self {
            Self::Is => b" is claimed by ",
            Self::TakenOver => b" taken over from ",
            Self::Was => b" was claimed by ",
        }
    }
}

/// What a message says, when a reader has to know without reading its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// A task moved: its name, where it went.
    MovedTo,
    /// An undone move: the row the task is at, then the row it left.
    MovedBack,
    /// A retry finished an interrupted move.
    FinishedMove,
    /// Dependents were linked again.
    Relinked,
    /// The next occurrence of a recurring task was added.
    NextAdded,
    /// A claim was touched: the task, the holder.
    Claim(Phrase),
    /// A task was given an id: the task, the id.
    IdGiven,
    /// The steps that open a task that came back still done: its name.
    StillDone,
    /// A task was reopened: its last part says whose claim it is back to.
    BackTo,
}

/// A message: a template of text and the tasks it names, in order, and
/// what it says when it is one a reader acts on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Msg {
    parts: Vec<Part>,
    kind: Option<NoteKind>,
}

impl Msg {
    /// The parts, in order.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The names, to place them.
    pub fn names_mut(&mut self) -> impl Iterator<Item = &mut Name> {
        self.parts.iter_mut().filter_map(|part| match part {
            Part::Name(name) => Some(name),
            Part::Text(_) => None,
        })
    }

    /// What the message says, when it is of a kind a reader acts on.
    pub fn kind(&self) -> Option<NoteKind> {
        self.kind
    }

    fn of(kind: NoteKind, msg: Self) -> Self {
        Self {
            kind: Some(kind),
            ..msg
        }
    }

    /// Says that the task `from` moved to the row `to`.
    pub fn moved(from: Name, to: Name) -> Self {
        Self::of(NoteKind::MovedTo, from.then(MOVED_TO).and(to))
    }

    /// Says that a retry finished the interrupted move of the task `at`.
    pub fn finished_move(at: Name) -> Self {
        let said = Self::default().then("finished an interrupted move of ");
        Self::of(NoteKind::FinishedMove, said.and(at))
    }

    /// Says that the dependents of the moved lines `nrs` were linked again.
    pub fn relinked(nrs: impl IntoIterator<Item = Name>) -> Self {
        Self::of(NoteKind::Relinked, Self::from("relinked ").and_list(nrs))
    }

    /// Says that `next`, with the `why` it is due, is the new occurrence
    /// of the recurring task `name`.
    pub fn next_added(name: Name, next: impl AsRef<[u8]>, why: &str) -> Self {
        let said = name.then(" next: ").then(next).then(format!(" ({why})"));
        Self::of(NoteKind::NextAdded, said)
    }

    /// Says that the task `name` is now the `id`.
    pub fn id_given(name: Name, id: impl std::fmt::Display) -> Self {
        Self::of(NoteKind::IdGiven, name.then(format!(" is id:{id}")))
    }

    /// Says `steps`, those that open a task that came back still done.
    pub fn still_done(steps: Self) -> Self {
        Self::of(NoteKind::StillDone, steps)
    }

    /// Says that `holder` has the claim of the task `name`, as `how`; and
    /// that it is the human's now, when `yours`.
    pub fn claim(
        name: Name,
        how: Phrase,
        holder: impl AsRef<[u8]>,
        yours: bool,
    ) -> Self {
        let said = name.then(how.words()).then(holder);
        let said = if yours { said.then(NOW_YOURS) } else { said };
        Self::of(NoteKind::Claim(how), said)
    }

    /// Says that `reopened` task is back to a claim, as `back` says; with
    /// no `back` it says no more than `reopened`.
    pub fn back_to(reopened: Self, back: Vec<u8>) -> Self {
        if back.is_empty() {
            reopened
        } else {
            Self::of(NoteKind::BackTo, reopened.then(back))
        }
    }

    /// The task and the holder, when this is a note of a claim.
    pub fn claim_of(&self) -> Option<(&Name, &[u8])> {
        match (self.kind, &self.parts[..]) {
            (
                Some(NoteKind::Claim(_)),
                [Part::Name(name), _, Part::Text(holder), ..],
            ) => Some((name, holder)),
            _ => None,
        }
    }

    /// Says a move the other way, as when it is undone or done again: the
    /// task is where it was, then the row it left. Tells which of its names
    /// is the row the task is at, when this says where a task moved.
    pub fn turn_move(&mut self) -> Option<usize> {
        let (kind, words, held) = match self.kind? {
            NoteKind::MovedTo => (NoteKind::MovedBack, MOVED_BACK, 1),
            NoteKind::MovedBack => (NoteKind::MovedTo, MOVED_TO, 0),
            NoteKind::FinishedMove
            | NoteKind::Relinked
            | NoteKind::NextAdded
            | NoteKind::Claim(_)
            | NoteKind::IdGiven
            | NoteKind::StillDone
            | NoteKind::BackTo => {
                return None;
            }
        };
        let [_, Part::Text(text), Part::Name(_), ..] = &mut self.parts[..]
        else {
            return None;
        };
        *text = words.to_vec();
        self.kind = Some(kind);
        Some(held)
    }

    /// This message without its last `n` parts, which no longer says what
    /// it did.
    #[must_use]
    pub fn without_last(&self, n: usize) -> Self {
        let keep = self.parts.len().saturating_sub(n);
        Self {
            parts: self.parts[..keep].to_vec(),
            kind: None,
        }
    }

    /// This message and `text`, which adds no part when it is empty. It no
    /// longer says what it did.
    #[must_use]
    pub fn then(mut self, text: impl AsRef<[u8]>) -> Self {
        self.kind = None;
        if !text.as_ref().is_empty() {
            self.parts.push(Part::Text(text.as_ref().to_vec()));
        }
        self
    }

    /// This message and a task. It no longer says what it did.
    #[must_use]
    pub fn and(mut self, name: Name) -> Self {
        self.kind = None;
        self.parts.push(Part::Name(name));
        self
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

    /// The bytes of the message, with `name` writing each task.
    pub fn render(&self, name: impl Fn(&Name) -> String) -> Vec<u8> {
        let mut out = Vec::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.extend_from_slice(text),
                Part::Name(n) => out.extend_from_slice(name(n).as_bytes()),
            }
        }
        out
    }

    /// The bytes the command line prints.
    pub fn cli(&self) -> Vec<u8> {
        self.render(Name::cli)
    }
}

impl From<Name> for Msg {
    fn from(name: Name) -> Self {
        Self {
            parts: vec![Part::Name(name)],
            kind: None,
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
        assert_eq!(said.render(|_| "X".into()), b"X and X \x01%n{}");
    }
}

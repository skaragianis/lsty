//! A task as a message names it, and where its line is.

use std::sync::Arc;

use super::{
    FoundId, Msg, Nr, Source,
    clause::{Clause, Of, Shown},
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

impl Place {
    /// The number of the line, in whichever list.
    pub const fn nr(self) -> Nr {
        match self {
            Self::Written(nr) | Self::Read(nr) => nr,
        }
    }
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
    /// wrote, or the line as the operation read it. Empty when that is only
    /// the number of its line, which [`Self::cli`] then writes.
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

impl Name {
    /// Writes how the command line names the task.
    pub fn cli(&self, out: &mut Vec<u8>) {
        match self.place {
            Some(at) if self.typed.is_empty() => {
                out.extend(self.source.numbered(at.nr()).into_bytes());
            }
            _ => out.extend_from_slice(self.typed.as_bytes()),
        }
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
    pub(super) fn say(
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

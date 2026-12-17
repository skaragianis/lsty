//! A press of a key over the list and what its hint said.

#[cfg(test)]
use std::{cell::RefCell, collections::BTreeSet};

use lsty_core::{dates::Date, errs::Shown, keys::Action};

#[cfg(test)]
use super::said::ClauseKind;
use super::{Files, Message, Rows, Spot, clip::Moved, line_at};
use crate::{history::Way, press::Command};

/// A press and what it said.
pub(super) struct Press<'a> {
    pub(super) said: Message,
    /// The places of the rows before the key.
    pub(super) was: &'a Rows,
    /// The files as the list before the key read them.
    pub(super) listed: &'a Files,
    /// How a message names the done task the key acts on, as the list
    /// showed it before the key.
    pub(super) closed: Option<Shown>,
    /// The lines the rule of the key reads, of the list before it: those
    /// of the rows of its count, the cursor's for a key that reads none.
    pub(super) over: &'a [(usize, usize)],
    /// The lines the key acts on, of the list before it (`was`).
    pub(super) rows: &'a [(usize, usize)],
    /// The lines on disk the key acts on: `rows`, followed to where another
    /// writer moved them while the list has not read it.
    pub(super) seen: &'a [(usize, usize)],
    /// What the key does; for `.`, what it repeats.
    pub(super) aim: Option<Action>,
    /// The command the key runs, if it runs one.
    pub(super) runs: Option<Command>,
    /// Whether the key was typed into the `:` line.
    pub(super) colon: bool,
    /// The command a `:` line the key ran over the range of the selection
    /// names ([`super::Side::ranged`]).
    pub(super) ranged: Option<&'a str>,
    /// Whether a selection is on as the message is said: its hint then
    /// names no task.
    pub(super) selected: bool,
    /// The day the key ran on.
    pub(super) today: Date,
    pub(super) name: &'a str,
    /// The files whose lines a message names, before and after the key; the
    /// list shown, on both sides, when it has not read them (the key wrote
    /// nothing). `kept_lines`, `named` and `moved` read the files on disk.
    pub(super) files: [&'a Files; 2],
    /// Where each line of the todo file, and of the done file, before the
    /// key is after it.
    pub(super) moved: [&'a Moved; 2],
}

/// Each kind of clause a check read and the class of the key that said it.
#[cfg(test)]
pub(crate) type Kinds = BTreeSet<(ClauseKind, &'static str)>;

#[cfg(test)]
thread_local! {
    /// The kinds the checks read, while a test collects them
    /// ([`Press::seen`]).
    pub(crate) static SEEN: RefCell<Option<Kinds>> =
        const { RefCell::new(None) };
}

impl Press<'_> {
    /// Adds each kind of clause the press said to [`SEEN`], with the class of
    /// its key ([`Press::class`]).
    #[cfg(test)]
    pub(super) fn seen(&self) {
        let class = self.class();
        SEEN.with_borrow_mut(|seen| {
            let Some(seen) = seen else { return };
            for c in &self.said.clauses {
                seen.insert((c.kind.sort(), class));
            }
        });
    }

    /// The class of the key: `undo`, `redo`, `write` when it changed the
    /// files, else `refused`.
    #[cfg(test)]
    pub(super) fn class(&self) -> &'static str {
        match self.way() {
            Some(Way::Undo) => "undo",
            Some(Way::Redo) => "redo",
            None if self.files[0] != self.files[1] => "write",
            None => "refused",
        }
    }

    /// Whether the key is an undo or a redo.
    pub(super) const fn history(&self) -> bool {
        self.way().is_some()
    }

    /// The way an undo or a redo goes; none for another key.
    pub(super) const fn way(&self) -> Option<Way> {
        match self.aim {
            Some(Action::Undo) => Some(Way::Undo),
            Some(Action::Redo) => Some(Way::Redo),
            _ => None,
        }
    }

    /// The line before the key that is `at` after it, followed as its file
    /// moved.
    pub(super) fn back(&self, (file, at): Spot) -> Option<Spot> {
        let was = self.moved[file].iter().position(|&to| to == Some(at));
        was.map(|was| (file, was))
    }

    /// Whether the line `at` of `after` is not a line of `before` as it was,
    /// followed as its file moved: its twins do not count. A press that
    /// wrote nothing rewrote none, at a row of a list that has not read
    /// the files too.
    pub(super) fn rewrote(
        &self,
        (before, after): (&Files, &Files),
        at: Spot,
    ) -> bool {
        let was = self.back(at).and_then(|was| line_at(before, was));
        before != after && was != line_at(after, at)
    }

    /// Whether the key moves a task up or down its file.
    pub(super) const fn moves(&self) -> bool {
        matches!(self.aim, Some(Action::MoveTaskDown | Action::MoveTaskUp))
    }

    /// Whether the key edits the words of a line, as a stamp can change by
    /// text (core `Tx::stamp_word_refusal` and `Tx::stamp_error`): a field
    /// or a prompt it commits, a `:` line, `gD`, and a `.` that repeats a
    /// prompt (`gt`, `gd`, `gT`).
    pub(super) const fn edits_words(&self) -> bool {
        matches!(
            self.aim,
            Some(
                Action::Commit
                    | Action::Accept
                    | Action::Execute
                    | Action::DueToday
                    | Action::AddTag
                    | Action::SetDue
                    | Action::RemoveTag
            )
        )
    }
}

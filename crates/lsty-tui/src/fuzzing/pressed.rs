//! A press of a key over the list and what its hint said.

use lsty_core::{dates::Date, errs::Shown, keys::Action};

use super::{
    Files, Message, Rows, Spot,
    claims::{Moved, rows_kept},
};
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
    /// Whether the `:` line the key ran held the range of the selection.
    pub(super) ranged: bool,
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
    /// Where each line of the todo file before the key is after it.
    pub(super) moved: &'a Moved,
}

impl Press<'_> {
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
    /// moved: the todo file as `moved` says, the done file as `rows_kept`
    /// pairs its lines.
    pub(super) fn back(&self, (file, at): Spot) -> Option<Spot> {
        let kept;
        let moved = if file == 0 {
            self.moved
        } else {
            let [read, wrote] = self.files.map(|f| [f[file].clone(), vec![]]);
            kept = rows_kept((&read, &wrote));
            &kept
        };
        let was = moved.iter().position(|&to| to == Some(at));
        was.map(|was| (file, was))
    }

    /// Whether the key moves a task up or down its file.
    pub(super) const fn moves(&self) -> bool {
        matches!(self.aim, Some(Action::MoveTaskDown | Action::MoveTaskUp))
    }
}

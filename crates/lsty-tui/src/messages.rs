//! The texts the writes of the list show, besides those of the
//! operations.

use lsty_core::{
    errs::{self, Before, Clause, Msg, Notice, Screen},
    todotxt::Line,
};

use crate::text::head;

/// How the message in the status line is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tone {
    /// What happened.
    #[default]
    Notice,
    /// A warning, or a refusal that is no error: it comes first on the status
    /// line.
    Warning,
    /// An error: nothing was done.
    Alert,
}

/// The message of a query's error `e`, followed by its hint when it has
/// one.
pub(crate) fn hinted(e: &errs::Error) -> Msg {
    let hint = e.hint_said().map_or(&[][..], Msg::clauses);
    hint.iter().fold(e.said().clone(), |msg, clause| {
        msg.with(if let Clause::Hint(_, hint) = clause {
            Clause::Tail(Before::default(), hint.clone())
        } else {
            clause.clone()
        })
    })
}

/// How a message names a task by its words ([`errs::TaskWords`]), 24 cells
/// at most, so what the message says after it still fits.
pub(crate) fn words_of(line: &Line) -> String {
    head(&errs::TaskWords::of(line).lossy(), 24)
}

/// What the list on screen says in the words `notice`.
pub(crate) fn notice(notice: Notice) -> Clause {
    Clause::Screen(Screen::Notice(notice))
}

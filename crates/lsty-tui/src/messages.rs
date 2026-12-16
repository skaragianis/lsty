//! The texts the writes of the list show, besides those of the
//! operations.

use lsty_core::{
    errs::{self, Clause, Msg, Notice, Screen},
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
        msg.with(if let Clause::Hint(hint) = clause {
            Clause::Tail(hint.clone())
        } else {
            clause.clone()
        })
    })
}

/// How a message names a task by its words: the start of its text, or of
/// its line as written when it has no text, only tags, 24 cells at most,
/// so what the message says after it still fits.
pub(crate) fn words_of(line: &Line) -> String {
    let text = errs::lossy(&line.text());
    let name = if text.is_empty() {
        errs::lossy(line.raw())
    } else {
        text
    };
    head(&name, 24)
}

/// What the list on screen says in the words `notice`.
pub(crate) fn notice(notice: Notice) -> Clause {
    Clause::Screen(Screen::Notice(notice))
}

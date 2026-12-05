//! The text line of the status line, whichever kind is open.

use lsty_core::errs::Error;

use crate::{
    cmdline::split_line,
    field::Field,
    filter::Filter,
    prompt::{Completion, Prompt},
};

/// The line being typed in the status line: a search, the `:` line or a
/// prompt on tasks.
#[derive(Debug)]
pub(crate) struct Line {
    /// The text being typed.
    pub(crate) field: Field,
    /// The candidates offered now; a search never has any.
    pub(crate) comp: Option<Completion>,
    /// Whether `<Tab>` has nothing to complete, for its hint.
    pub(crate) no_candidates: bool,
    /// The text, cursor and reading `no_candidates` was worked out for.
    pub(crate) noted: Option<(String, usize, u32)>,
    pub(crate) kind: LineKind,
}

/// What the line is for.
#[derive(Debug)]
pub(crate) enum LineKind {
    /// The search; the list follows its text, or the last text that
    /// parsed, which it holds, already parsed, beside the error of the
    /// text now, when it does not parse.
    Search(Filter, Option<Error>),
    /// The `:` line, whose commands write through themselves.
    Command,
    /// A prompt that writes to tasks fixed when it opened.
    Tasks(Prompt),
}

impl Line {
    /// Closes the candidates; with `undo`, puts back the word and the
    /// cursor as they were typed before the first `<Tab>`.
    pub(crate) fn close_strip(&mut self, undo: bool) {
        if let Some(comp) = self.comp.take()
            && undo
        {
            comp.restore(&mut self.field);
        }
    }

    /// Where the command starts: after the range of a `:` line, else
    /// at the start.
    pub(crate) fn command_start(&self) -> usize {
        match self.kind {
            LineKind::Command => split_line(&self.field.text()).0.unwrap_or(0),
            LineKind::Search(..) | LineKind::Tasks(_) => 0,
        }
    }

    /// A line of `kind` with `text` typed.
    pub(crate) fn new(kind: LineKind, text: &str) -> Self {
        Self {
            field: Field::new(text),
            comp: None,
            no_candidates: false,
            noted: None,
            kind,
        }
    }
}

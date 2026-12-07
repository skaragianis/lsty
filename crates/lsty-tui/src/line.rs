//! The text line of the status line, whichever kind is open.

use lsty_core::errs::Error;

use crate::{
    cmdline::split_line,
    field::{Field, Stop},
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
    pub(crate) noted: Option<(String, Stop, u32)>,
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
    pub(crate) fn command_start(&self) -> Stop {
        match self.kind {
            LineKind::Command => after_range(&self.field),
            LineKind::Search(..) | LineKind::Tasks(_) => Field::start(),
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

/// Where the command of the `:` line `field` starts: after its range.
pub(crate) fn after_range(field: &Field) -> Stop {
    let (text, start) = (field.text(), Field::start());
    let head = split_line(text).map_or("", |r| &text[..text.len() - r.len()]);
    field.after(start, head).unwrap_or(start)
}

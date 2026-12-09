//! The task a message names.

use std::fmt;

/// A task as a message names it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Name {
    /// A row of the list, by its place: `3`.
    Row(usize),
    /// A task no row shows, by its line of the todo file: `line 3`.
    Line(usize),
    /// A task no row shows, by its line of the done file: `done:3`.
    Done(usize),
    /// A task by its `id:`: `id:a`.
    Id(String),
    /// A word that names no task, as a count (`tasks`) does.
    Other(String),
}

impl Name {
    /// The name `text` is; `line:N` is `line N` as one word.
    pub(super) fn parse(text: &str) -> Self {
        let number = |n: &str| n.parse().ok();
        let line = text
            .strip_prefix("line")
            .and_then(|n| n.strip_prefix([' ', ':']));
        let named = if let Some(n) = line {
            number(n).map(Self::Line)
        } else if let Some(n) = text.strip_prefix("done:") {
            number(n).map(Self::Done)
        } else if let Some(id) = text.strip_prefix("id:") {
            Some(Self::Id(id.to_owned()))
        } else {
            number(text).map(Self::Row)
        };
        named.unwrap_or_else(|| Self::Other(text.to_owned()))
    }

    /// The place of the row it names.
    pub(super) fn row(&self) -> Option<usize> {
        match self {
            Self::Row(row) => Some(*row),
            Self::Line(_) | Self::Done(_) | Self::Id(_) | Self::Other(_) => {
                None
            }
        }
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Row(n) => write!(f, "{n}"),
            Self::Line(n) => write!(f, "line {n}"),
            Self::Done(n) => write!(f, "done:{n}"),
            Self::Id(id) => write!(f, "id:{id}"),
            Self::Other(word) => f.write_str(word),
        }
    }
}

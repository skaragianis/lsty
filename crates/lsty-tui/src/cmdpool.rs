//! What the word under the text cursor of the `:` line can be completed
//! to.

use std::{borrow::Cow, ops::Range};

use lsty_cli::{inline_names, inline_options};
use lsty_core::{case::lower, list::SortField, query::split_sigil, theme};

use crate::{
    cmdline::{full_name, own_names},
    complete::Put,
    field::Field,
    model::Model,
    setform,
    words::split_words,
};

impl Model {
    /// The words that `word` may become on the line whose text before
    /// it is `before`.
    pub(crate) fn command_pool(
        &mut self,
        word: &str,
        before: &str,
    ) -> Cow<'_, [String]> {
        let Some(given) = split_words(before) else {
            return Cow::default();
        };
        let Some(first) = given.first() else {
            return command_names().into();
        };
        let Ok(command) = full_name(first) else {
            return Cow::default();
        };
        let command = lower(&command);
        if word.starts_with("--") {
            inline_options(&command).into()
        } else if let Some((kind, _)) = split_sigil(word) {
            self.name_pool(kind).written.as_slice().into()
        } else if word.starts_with("file:") {
            self.file_pool(word).into()
        } else {
            self.argument_pool(&command, given.len()).into()
        }
    }

    /// The names of the commands of the line and of the commands the
    /// CLI runs inline.
    fn argument_pool(&self, command: &str, given: usize) -> Vec<String> {
        match command {
            "theme" if given == 1 => theme::names(
                &self.deps.themes,
                &self.deps.cwd,
                self.deps.config.no_config,
            ),
            "sort" if given == 1 => {
                SortField::NAMES.iter().map(|n| (*n).to_owned()).collect()
            }
            "set" => setform::names(),
            _ => Vec::new(),
        }
    }

    /// The paths that `word`, which starts with `file:`, may become.
    pub(crate) fn file_pool(&mut self, word: &str) -> Vec<String> {
        self.candidates_for(word)
            .into_iter()
            .filter_map(|c| match c.put {
                Put::Text(text) => Some(text),
                Put::NeedsId(_) => None,
            })
            .collect()
    }
}

fn command_names() -> Vec<String> {
    own_names()
        .chain(inline_names())
        .map(str::to_owned)
        .collect()
}

/// The filter term under the cursor of the `:` line, when its command
/// reads one there: a word that is no option, or the value of
/// `--filter=`. `None` too after an open quote.
pub(crate) fn filter_span(field: &Field, skip: usize) -> Option<Range<usize>> {
    let span = field.word_span_after(skip);
    let (from, to) = (span.start, span.end);
    let given = split_words(&field.slice(skip, from))?;
    let command = lower(&full_name(given.first()?).ok()?);
    if !inline_options(&command).iter().any(|o| o == "--filter") {
        return None;
    }
    let word = field.slice(from, to);
    if let Some(value) = word.strip_prefix("--filter=") {
        let start = to - value.chars().count();
        return (field.cursor >= start).then_some(start..to);
    }
    (!word.starts_with("--")).then_some(from..to)
}

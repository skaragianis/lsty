//! The filter language: a parser and an evaluator.
//!
//! One language serves saved filters, the built-in narrowing filters,
//! `--filter` and the `TERM` arguments of the list commands. Terms are
//! combined with "and", `|` gives alternatives inside a term, and a
//! leading `-` negates the whole term. [`Query::parse`] and
//! [`Query::parse_args`] build a query, and [`Query::matches`] tests an
//! task of a snapshot against it.
//! Dates in a query are resolved when it is evaluated, against the
//! [`Context`] it is given.

mod atom;
mod builtin;
mod eval;
#[cfg(any(test, feature = "fuzzing"))]
pub mod fuzzing;
mod model;
mod parse;
mod word;

pub use atom::{
    reads_plain, split_sigil, state_words, write_name, write_quoted,
};
pub use builtin::{DOING_FILTER, Names};
pub use model::{Category, Context, Query};
pub(crate) use word::contains;
pub use word::is_upper;

/// Whether the end of `text` is inside a quote that is not closed.
pub fn in_open_quote(text: &str) -> bool {
    !parse::split_outside(text, b' ').1
}

#[cfg(test)]
mod builtin_tests;
#[cfg(test)]
mod eval_tests;
#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod test_util;

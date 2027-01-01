//! The todo.txt line grammar and a file model that keeps every byte.
//!
//! [`Line::parse`] splits one line into its done mark, priority, dates and
//! the tokens of its description. [`File::parse`] splits a file into lines
//! and [`File::to_bytes`] writes it back, byte for byte, whatever the input.
//! Bytes that are not UTF-8 are kept as they are, so text is `&[u8]`.

use std::sync::Arc;

mod build;
mod file;
mod filelink;
#[cfg(any(test, feature = "fuzzing"))]
pub mod fuzzing;
mod id;
mod line;
mod name;
mod nr;
mod parse;
mod tags;
mod tokens;
mod trim;
mod url;

#[cfg(test)]
pub(crate) use build::{BUILT, CUT, WORDS};
pub(crate) use build::{Parts, anchored, anchored_cut, anchored_line, build};
pub use file::File;
pub use filelink::FileLink;
pub(crate) use filelink::clean;
pub(crate) use id::ID_ALPHABET;
pub use id::{FoundId, Id, wanted_id};
pub(crate) use line::{Day, Holds, Stamp, is_stamp, is_wontdo};
pub use line::{
    Eol, Holder, Kind, Line, Owner, Priority, TokenView, starts_key,
};
pub use name::{SEPARATORS, name_levels, name_parent, sigil};
pub(crate) use name::{holds_name, trim_name};
pub use nr::Nr;
pub(crate) use parse::{
    BOM, day_of, exact, head_len, is_date, needs_date, raw_id, typed_parts,
};
pub use parse::{inside_span, is_gap, raw_deps, raw_tokens};
pub(crate) use tags::{
    FEW, Firsts, Key, RecUnit, compared, first_of_each, parse_stamp, scan,
};
pub use tags::{Rec, Tags, is_claim_key, is_structural};
pub use trim::{BREAKS, argument_of, one_line, trim, trim_range, word_of};
pub(crate) use trim::{trim_gaps, trim_gaps_end};
pub(crate) use url::url_in;

/// A slice shared by an `Arc`. An empty slice shares one static
/// allocation (`Arc::from(&[][..])` makes a new one each time).
pub(crate) fn share<T: Clone>(raw: &[T]) -> Arc<[T]> {
    if raw.is_empty() {
        Arc::default()
    } else {
        Arc::from(raw)
    }
}

#[cfg(test)]
mod build_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod filelink_tests;
#[cfg(test)]
mod id_tests;
#[cfg(test)]
mod interop_tests;
#[cfg(test)]
pub(crate) mod invariant_tests;
#[cfg(test)]
mod line_tests;
#[cfg(test)]
mod name_tests;
#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod tags_tests;
#[cfg(test)]
mod trim_tests;
#[cfg(test)]
mod url_tests;

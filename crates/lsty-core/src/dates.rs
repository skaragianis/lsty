//! The clock, the fuzzy-date grammar and date arithmetic.
//!
//! A [`Clock`] is one reading of time for one action. Fuzzy dates such as
//! `fri`, `+3d` or `tomorrow` resolve to a [`Date`], which also does the
//! arithmetic recurrence uses.

mod clock;
mod date;
mod duration;
mod fuzzy;

pub use clock::Clock;
pub use date::Date;
pub use duration::{format_elapsed, parse_duration};
/// The forms a date takes, as a refusal of one lists them.
#[cfg(any(test, feature = "fuzzing"))]
pub const ACCEPTED: [&str; 4] = fuzzy::ACCEPTED;
/// The words a refusal of a date starts with, before what was typed.
#[cfg(any(test, feature = "fuzzing"))]
pub const NOT_A_DATE: &str = fuzzy::NOT_A_DATE;
pub(crate) use fuzzy::{Fuzzy, resolve};

#[cfg(test)]
mod clock_tests;
#[cfg(test)]
mod date_tests;
#[cfg(test)]
mod duration_tests;
#[cfg(test)]
mod fuzzy_tests;

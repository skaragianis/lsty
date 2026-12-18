//! Both files of a list read at one moment, with the state that no single
//! line says: whether a task is blocked and by what, dangling
//! prerequisites, dependency cycles, later, overdue and stale.
//!
//! [`load()`] reads both files under one shared lock and [`Snapshot::build`]
//! derives the state from what it is given. A [`Snapshot`] owns its files
//! and its tasks: an [`Task`] keeps its position and the values derived
//! for it, and asks the snapshot for its line and tags.

mod build;
mod counts;
mod cycle;
mod ids;
mod load;
mod names;
mod snapshot;
mod sort;

pub use counts::Count;
/// The words a refusal of a task no line holds starts with.
#[cfg(any(test, feature = "fuzzing"))]
pub const NO_TASK: &str = ids::NO_TASK;
#[cfg(test)]
pub(crate) use cycle::{ENTERED, REACHED};
pub(crate) use cycle::{Links, Loops, Walk};
#[cfg(not(any(test, feature = "fuzzing")))]
pub(crate) use ids::NO_TASK;
pub(crate) use ids::{ambiguous, expect_arg, no_task, twin_error};
pub use load::load;
pub use snapshot::{Claim, Params, Snapshot, State, Task, TaskId};

pub use crate::sortfield::SortField;

#[cfg(test)]
mod build_tests;
#[cfg(test)]
mod counts_tests;
#[cfg(test)]
mod ids_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod names_tests;
#[cfg(test)]
mod sort_tests;
#[cfg(any(test, feature = "fuzzing"))]
#[expect(
    clippy::expect_used,
    reason = "the fixture fails by panicking, in the fuzz target too"
)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the fuzz target takes part")
)]
pub(crate) mod test_util;

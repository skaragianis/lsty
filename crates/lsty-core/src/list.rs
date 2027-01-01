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
mod rank;
mod reach;
mod snapshot;
mod sort;

pub use counts::{Count, Rolled};
pub(crate) use cycle::{Alone, Graph, Loops, OnLoop, Opening, Rounds, Walk};
#[cfg(test)]
pub(crate) use cycle::{CROSSED, ENTERED, REACHED};
#[cfg(test)]
pub(crate) use ids::LOOKED;
pub use ids::finds_among;
pub(crate) use ids::{
    ambiguous, expect_arg, no_task, seeded, twin_error, twin_of,
};
pub use load::load;
pub(crate) use rank::{Lender, Wanted};
pub(crate) use reach::Reach;
pub use snapshot::{
    Claim, Near, Params, Snapshot, State, Task, TaskId, TaskSet,
};
pub(crate) use sort::Order;

pub use crate::{errs::FoundId, sortfield::SortField};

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

//! What commands do with a list. Every change goes through one run: lock,
//! read again, check everything, apply everything, write. An operation
//! over several tasks is all-or-nothing, and its [`Outcome`] says what
//! changed and, when asked, what an undo needs.

mod add;
mod archive;
mod cascade;
mod claim;
mod cycle;
mod del;
mod dep;
mod due;
mod edit;
mod env;
mod expect;
mod finish;
mod grant;
mod id;
mod idrules;
mod ids;
mod ifabsent;
mod landing;
mod lifecycle;
mod moves;
mod newline;
mod next;
mod order;
mod paste;
mod pri;
mod refs;
mod relink;
mod reopen;
mod report;
mod restore;
mod result;
mod rules;
mod run;
mod seen;
mod spawn;
mod staged;
mod stamps;
mod start;
mod stop;
mod tag;
mod text;
mod tokens;
mod tx;
mod typed;
mod undo;
mod undo_apply;

pub use add::{AddParams, IdChoice, Place, add};
pub use archive::{archive, archive_named};
pub use claim::claim_after;
pub use del::del;
pub use dep::{dep, undep};
pub use due::due;
pub use edit::{EditPlan, edit, joined_lines, prepare_edit};
pub use env::{Actor, Env, Owner, Toggle, Unmarked};
pub use expect::id_hint;
pub use finish::finish;
pub use grant::{DEAD_DEP, Grant};
pub use id::id;
pub use ids::{IdSource, OsIds, fresh_id};
pub use landing::{LIST_CHANGED, Landing};
pub use lifecycle::{ClaimOpts, DoOpts};
/// The refusal of a new task that starts with a done mark.
#[cfg(any(test, feature = "fuzzing"))]
pub const NEW_DONE: &str = newline::NEW_DONE;
pub use next::{NextParams, Reading, Started, Survey, next_read, next_start};
pub use order::{Placement, deduplicate, down, reorder, up};
pub use paste::{PasteLine, paste};
pub use pri::{PriPair, depri, parse_letter, pri};
pub use refs::{Target, parse_one, parse_refs, parse_some, resolve};
pub use relink::Relink;
/// The words a dependent no line holds any longer is named after.
#[cfg(any(test, feature = "fuzzing"))]
pub const DEPENDENT_OF: &str = relink::DEPENDENT_OF;
/// The words a `dep:` a paste could not put back ends with.
#[cfg(any(test, feature = "fuzzing"))]
pub const NOT_RESTORED: &str = relink::NOT_RESTORED;
/// The words after a dependent and its `dep:` a paste did not put back
/// because it would close a cycle.
#[cfg(any(test, feature = "fuzzing"))]
pub const CLOSES_CYCLE: &str = relink::CLOSES_CYCLE;
/// The words after a task a change would leave with no description.
#[cfg(any(test, feature = "fuzzing"))]
pub const EMPTIED: &str = lifecycle::EMPTIED;
/// The words between a task and the tasks it waits for.
#[cfg(any(test, feature = "fuzzing"))]
pub const BLOCKED_BY: &str = lifecycle::BLOCKED_BY;
/// The words after the blockers of a task on a dependency cycle.
#[cfg(any(test, feature = "fuzzing"))]
pub const CYCLE_NOTE: &str = lifecycle::CYCLE_NOTE;
/// The words after the path of a loop a write brought in.
#[cfg(any(test, feature = "fuzzing"))]
pub const ON_CYCLE: &str = cycle::ON_CYCLE;
/// The words after the tasks of a cycle a change would close.
#[cfg(any(test, feature = "fuzzing"))]
pub const WOULD_CYCLE: &str = cycle::WOULD_CYCLE;
/// The words before the holder of a claim a stopped dependent lost.
#[cfg(any(test, feature = "fuzzing"))]
pub const WAS_CLAIMED: &str = cascade::WAS_CLAIMED;
/// The words after a task reopened.
#[cfg(any(test, feature = "fuzzing"))]
pub const REOPENED: &str = reopen::REOPENED;
/// The words between a done task moved back and its place.
#[cfg(any(test, feature = "fuzzing"))]
pub const REOPENED_AS: &str = restore::REOPENED_AS;
/// The words after a task deleted.
#[cfg(any(test, feature = "fuzzing"))]
pub const DELETED: &str = del::DELETED;
/// The words after a dependent changed behind the list.
#[cfg(any(test, feature = "fuzzing"))]
pub const CHANGED_SINCE: &str = relink::CHANGED_SINCE;
pub use reopen::{reopen, reopens_empty};
pub use report::report;
pub use restore::restore;
pub use result::{Outcome, Pass};
pub use seen::Seen;
pub use staged::ChangeKind;
pub use start::start;
pub use stop::stop;
pub use tag::{tag, untag};
pub use text::{append, del_term, prepend, replace};
pub use typed::edit_typed;
pub use undo::{Change, FileRecord, UndoRecord};
pub use undo_apply::{lands, redo, undo};

#[cfg(test)]
mod add_tests;
#[cfg(test)]
mod claims_tests;
#[cfg(test)]
mod dep_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod expect_tests;
#[cfg(test)]
mod grant_tests;
#[cfg(test)]
mod growth_tests;
#[cfg(test)]
mod id_tests;
#[cfg(test)]
mod ifabsent_tests;
#[cfg(test)]
mod invariant_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod moves_tests;
#[cfg(test)]
mod next_tests;
#[cfg(test)]
mod order_tests;
#[cfg(test)]
mod paste_tests;
#[cfg(test)]
mod pri_tests;
#[cfg(test)]
mod refs_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod spawn_tests;
#[cfg(test)]
mod staged_tests;
#[cfg(test)]
mod stamps_tests;
#[cfg(test)]
pub(crate) mod test_util;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod undo_apply_tests;
#[cfg(test)]
mod wontdo_tests;

/// The non-zero counts of tasks, each followed by its word: `2 tasks
/// blocked`, `1 task later`.
#[must_use]
pub fn tally(counts: &[(usize, &str)]) -> Vec<String> {
    let said = |&(n, what): &(usize, &str)| {
        (n > 0).then(|| format!("{} {what}", counted(n, "task")))
    };
    counts.iter().filter_map(said).collect()
}

/// `n` of `what`: `1 task`, `2 tasks`.
#[must_use]
pub fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

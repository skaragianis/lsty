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
mod holders;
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
mod step;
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
pub use cascade::may_name;
pub use claim::claim_after;
pub use del::del;
pub use dep::{dep, undep};
pub use due::due;
pub use edit::{EditPlan, edit, prepare_edit};
pub use env::{Actor, Env, Kept, Owner, Toggle, Unmarked};
pub use expect::{id_hint, name_by_id};
pub use finish::finish;
pub use grant::{DEAD_DEP, Grant};
pub use id::id;
pub use ids::{IdSource, OsIds, fresh_id};
pub use landing::{Compared, LIST_CHANGED, Landing, Stand};
pub use lifecycle::{ClaimOpts, DoOpts};
pub use moves::{Keeps, held_back};
pub use next::{NextParams, Reading, Started, Survey, next_read, next_start};
pub use order::{Placement, deduplicate, down, reorder, up};
pub use paste::{PasteLine, paste};
pub use pri::{PriPair, depri, parse_letter, pri};
pub use refs::{Target, parse_one, parse_refs, parse_some, resolve};
pub use relink::{OldCut, Relink};
pub use reopen::{reopen, reopens_empty};
pub use report::report;
pub use restore::restore;
pub use result::Outcome;
pub use seen::Seen;
pub use staged::ChangeKind;
pub use start::start;
pub use step::{Stop, passing, reopens};
pub use stop::stop;
pub use tag::{tag, untag};
pub use text::{append, del_term, prepend, replace};
pub use typed::edit_typed;
pub use undo::{Back, Change, FileRecord, InOrder, UndoRecord};
pub use undo_apply::{lands, redo, undo};

pub use crate::errs::{Pass, counted};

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

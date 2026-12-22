use std::collections::{BTreeMap, btree_map::Entry};

use super::snapshot::{Snapshot, Task};
use crate::{
    errs::Source,
    todotxt::{Kind, name_levels},
};

/// How many tasks carry a name: the open ones of the todo file that the
/// caller's predicate lets in, and all of them in both files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    /// The open tasks of the todo file that the predicate lets in.
    pub open: usize,
    /// The tasks of the todo file and of the done file.
    pub total: usize,
}

/// The count of a name and the levels below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rolled {
    /// The tasks at or below the name.
    pub count: Count,
    /// Whether a task of the todo file is one of them.
    pub in_todo: bool,
}

impl Snapshot {
    /// Counts each name of `kind` and every level above it over the tasks
    /// at or below that level, each task once. Only names at or above a
    /// name that a task of the todo file carries are listed, and those of
    /// `kept`, whatever carries them; the done file adds to the totals.
    /// `counts` says which open tasks of the todo file count as open.
    pub fn rolled_counts(
        &self,
        kind: Kind,
        counts: impl Fn(&Task) -> bool,
        kept: &[&[u8]],
    ) -> BTreeMap<Vec<u8>, Rolled> {
        let mut tallies: BTreeMap<&[u8], Rolled> = BTreeMap::new();
        for name in kept {
            tallies.insert(name, Rolled::default());
        }
        let mut keys: Vec<&[u8]> = Vec::new();
        for task in self.tasks() {
            self.levels_of(task, kind, &mut keys);
            let in_todo = task.source() == Source::Todo;
            let open = in_todo && task.is_open() && counts(task);
            for key in &keys {
                let t = match tallies.entry(key) {
                    Entry::Occupied(t) => t.into_mut(),
                    Entry::Vacant(t) if in_todo => t.insert(Rolled::default()),
                    // The todo file came first: only the done file has it.
                    Entry::Vacant(_) => continue,
                };
                t.count.total += 1;
                t.count.open += usize::from(open);
                t.in_todo |= in_todo;
            }
        }
        let owned = tallies.into_iter();
        owned.map(|(name, t)| (name.to_vec(), t)).collect()
    }

    /// Fills `keys` with each name of `kind` on a task and every level above
    /// it, each once.
    fn levels_of<'s>(
        &'s self,
        task: &Task,
        kind: Kind,
        keys: &mut Vec<&'s [u8]>,
    ) {
        keys.clear();
        // Not `flat_map`, which costs every line more than this loop.
        for t in self.line(task).tokens().filter(|t| t.kind == kind) {
            keys.extend(name_levels(t.value));
        }
        keys.sort_unstable();
        keys.dedup();
    }

    /// The count of a name of `kind` that no task of the todo file carries:
    /// the tasks of the done file at or below it.
    pub fn done_count(&self, kind: Kind, name: &[u8]) -> Rolled {
        let done = self.file(Source::Done).lines.iter();
        let total = done.filter(|line| line.carries(kind, name)).count();
        Rolled {
            count: Count { open: 0, total },
            in_todo: false,
        }
    }
}

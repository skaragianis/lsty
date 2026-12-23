use std::collections::BTreeMap;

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

/// The count of a name and the levels below it. A type of its own, so that
/// the map of these shares no code with the one of [`Snapshot::names`]: the
/// compiler inlines a map's code only where one place uses it.
#[derive(Default)]
struct Rolled(Count);

/// Counts a task under `name`. Only a task of the todo file lists a name:
/// those come first, so a name the done file is the first to give is its
/// alone and is left out.
fn tally<'n>(
    counts: &mut BTreeMap<&'n [u8], Rolled>,
    name: &'n [u8],
    in_todo: bool,
    open: bool,
) {
    let Rolled(count) = if in_todo {
        counts.entry(name).or_default()
    } else if let Some(count) = counts.get_mut(name) {
        count
    } else {
        return;
    };
    count.total += 1;
    count.open += usize::from(open);
}

impl Snapshot {
    /// Counts each name of `kind` and every level above it over the tasks
    /// at or below that level, each task once. Only names at or above a
    /// name that a task of the todo file carries are listed; the done
    /// file adds to their totals. `counts` says which open tasks of the
    /// todo file count as open.
    pub fn rolled_counts(
        &self,
        kind: Kind,
        counts: impl Fn(&Task) -> bool,
    ) -> BTreeMap<Vec<u8>, Count> {
        let mut tallies: BTreeMap<&[u8], Rolled> = BTreeMap::new();
        let mut keys: Vec<&[u8]> = Vec::new();
        for task in self.tasks() {
            keys.clear();
            let names = self.line(task).tokens().filter(|t| t.kind == kind);
            keys.extend(names.flat_map(|t| name_levels(t.value)));
            keys.sort_unstable();
            keys.dedup();
            let in_todo = task.source() == Source::Todo;
            let open = in_todo && task.is_open() && counts(task);
            for key in &keys {
                tally(&mut tallies, key, in_todo, open);
            }
        }
        let owned = tallies.into_iter();
        owned.map(|(name, n)| (name.to_vec(), n.0)).collect()
    }

    /// The count of a name of `kind` that no task of the todo file carries:
    /// the tasks of the done file at or below it.
    pub fn done_count(&self, kind: Kind, name: &[u8]) -> Count {
        let done = self.file(Source::Done).lines.iter();
        Count {
            open: 0,
            total: done.filter(|line| line.carries(kind, name)).count(),
        }
    }
}

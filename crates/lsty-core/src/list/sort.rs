use std::cmp::{Ordering, Reverse};

use jiff::Timestamp;

use super::snapshot::{Snapshot, Task};
use crate::{
    case::lower,
    errs::{self, Nr, Source},
    sortfield::SortField,
    todotxt::Priority,
};

/// The value one task is ordered by. Every key of one sort and rank is of
/// the same variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key<'a> {
    Nr(Nr),
    Letter(bool, Option<u8>),
    Date(bool, Option<&'a str>),
    Text(String, &'a [u8]),
    Done(Reverse<Option<&'a str>>, Reverse<Option<Timestamp>>),
}

// Written out, as a derived order cannot be inlined where a sort asks it.
impl Ord for Key<'_> {
    #[expect(clippy::inline_always, reason = "a sort asks it of every pair")]
    #[inline(always)]
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Nr(a), Self::Nr(b)) => a.cmp(b),
            (Self::Letter(a, x), Self::Letter(b, y)) => (a, x).cmp(&(b, y)),
            (Self::Date(a, x), Self::Date(b, y)) => (a, x).cmp(&(b, y)),
            (Self::Text(a, x), Self::Text(b, y)) => (a, x).cmp(&(b, y)),
            (Self::Done(a, x), Self::Done(b, y)) => (a, x).cmp(&(b, y)),
            // never asked: the keys of one sort and rank are alike
            _ => Ordering::Equal,
        }
    }
}

impl PartialOrd for Key<'_> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Where one task stands in a sort: tasks of the todo file before those
/// of the done file, except for done tasks in the done sort, then by key.
pub(crate) type Order<'a> = (u8, Key<'a>);

impl Snapshot {
    /// Orders `tasks`, which come from this snapshot, by `field`. Tasks of
    /// the todo file stay before those of the done file, except for done
    /// tasks in the done sort, and ties keep their order.
    pub fn sort<'a>(&'a self, tasks: &mut [&'a Task], field: SortField) {
        tasks.sort_by_cached_key(|task| self.order(task, field));
    }

    /// Where `task`, which comes from this snapshot, stands in the sort by
    /// `field`. Inlined, as a sort asks it of every task.
    #[inline]
    pub(crate) fn order<'a>(
        &'a self,
        task: &'a Task,
        field: SortField,
    ) -> Order<'a> {
        let key = self.sort_key(task, field);
        let rank = if matches!(key, Key::Done(..)) {
            0
        } else {
            1 + u8::from(task.source() == Source::Done)
        };
        (rank, key)
    }

    #[expect(clippy::inline_always, reason = "a sort asks it of every task")]
    #[inline(always)]
    fn sort_key<'a>(&'a self, task: &'a Task, field: SortField) -> Key<'a> {
        let line = self.line(task);
        match field {
            SortField::Done if !task.is_open() => {
                Key::Done(Reverse(line.completed()), Reverse(task.ended()))
            }
            SortField::File | SortField::Done => Key::Nr(task.nr()),
            SortField::Priority => {
                let letter = line.effective_priority().map(Priority::letter);
                Key::Letter(letter.is_none(), letter)
            }
            SortField::Due => {
                let due = line.tags().due;
                Key::Date(due.is_none(), due)
            }
            SortField::Created => {
                let created = line.created();
                Key::Date(created.is_none(), created)
            }
            SortField::Alpha => {
                let text = line.description();
                Key::Text(lower(&errs::lossy(text)), text)
            }
        }
    }
}

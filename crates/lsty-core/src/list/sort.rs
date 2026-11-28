use std::cmp::Reverse;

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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Nr(Nr),
    Letter(bool, Option<u8>),
    Date(bool, Option<&'a str>),
    Text(String, &'a [u8]),
    Done(Reverse<Option<&'a str>>, Reverse<Option<Timestamp>>),
}

impl Snapshot {
    /// Orders `tasks`, which come from this snapshot, by `field`. Tasks of
    /// the todo file stay before those of the done file, except for done
    /// tasks in the done sort, and ties keep their order.
    pub fn sort<'a>(&'a self, tasks: &mut [&'a Task], field: SortField) {
        tasks.sort_by_cached_key(|task| {
            let key = self.sort_key(task, field);
            let rank = if matches!(key, Key::Done(..)) {
                0
            } else {
                1 + u8::from(task.source() == Source::Done)
            };
            (rank, key)
        });
    }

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

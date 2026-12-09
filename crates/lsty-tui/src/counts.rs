//! Which tasks an action is about.

use lsty_core::list::TaskId;

use crate::{model::Model, rows::Row};

/// The tasks of `rows`.
pub(crate) fn ids_of(rows: &[Row]) -> Vec<TaskId> {
    rows.iter().map(|row| row.id).collect()
}

impl Model {
    /// The first row and the rows of an action: the one under the cursor,
    /// or `count` shown rows from the cursor down (fewer when the list
    /// ends). `count` is 0 when none was typed. After a reading, those of
    /// a count typed before it are the tasks it still covers (see
    /// [`crate::model::Lost::held`]), and none when they no longer stand as
    /// they were held.
    pub(crate) fn picked(&self, count: usize) -> (usize, &[Row]) {
        let Some(held) = self.lost.held(count) else {
            let rest = self.rows.get(self.cursor..).unwrap_or_default();
            return (self.cursor, rest.get(..count.max(1)).unwrap_or(rest));
        };
        let lo = self
            .rows
            .iter()
            .position(|r| Some(&r.place()) == held.first());
        let rows = lo.and_then(|lo| self.rows.get(lo..lo + held.len()));
        let rows =
            rows.filter(|r| r.iter().map(Row::place).eq(held.iter().copied()));
        (lo.unwrap_or(self.cursor), rows.unwrap_or_default())
    }

    /// The shown rows `lo` to `hi`, both included.
    pub(crate) fn rows_between(&self, lo: usize, hi: usize) -> &[Row] {
        self.rows.get(lo..=hi).unwrap_or_default()
    }
}

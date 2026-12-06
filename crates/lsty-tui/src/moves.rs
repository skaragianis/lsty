//! `J` and `K`: move the task under the cursor, or the selected block,
//! past the next shown task, in one write.

use lsty_core::{
    errs::Source,
    keys::Action,
    ops::{self, Placement, Target},
};

use crate::{
    actions::Chosen,
    counts::ids_of,
    history::Again,
    model::Model,
    press::{Answer, Summary, decide},
    prompt::summarize,
};

/// The rows `lo` to `hi` a move takes and the row it goes past, if any.
pub(crate) struct Span {
    /// The first row it takes.
    lo: usize,
    /// The last row it takes.
    hi: usize,
    /// The row it goes past.
    past: Option<usize>,
}

impl Model {
    /// What a move takes and goes past; `None` when it takes no rows. The
    /// selection, or with `block` as many rows as `count` picks from the
    /// cursor, goes past the next row; else the cursor's task goes past
    /// `count` shown tasks, held within the todo rows.
    pub(crate) fn move_span(
        &self,
        down: bool,
        block: bool,
        count: usize,
    ) -> Option<Span> {
        let n = self.picked_rows(count).len();
        let span = if block {
            Some((n > 0).then(|| (self.cursor, self.cursor + n - 1))?)
        } else {
            self.selected_rows()
        };
        if let Some((lo, hi)) = span {
            let past = down.then_some(hi + 1).or_else(|| lo.checked_sub(1));
            return Some(Span { lo, hi, past });
        }
        let todo = self.rows[self.cursor..]
            .iter()
            .take_while(|r| r.source != Source::Done)
            .count();
        let to = if down {
            self.cursor + count.max(1).min(todo.saturating_sub(1))
        } else {
            self.cursor.saturating_sub(count.max(1))
        };
        Some(Span {
            lo: self.cursor,
            hi: self.cursor,
            past: (to != self.cursor).then_some(to),
        })
    }

    /// The target of the task at `row`, the one a move goes past.
    fn anchor_row(&self, row: Option<usize>) -> Option<Target> {
        let id = self.rows.get(row?)?.id;
        self.chosen(&[id]).first().map(Chosen::target)
    }

    /// `move_task_down` and `move_task_up`: moves the rows of `move_span`
    /// past its row in one write, unless the rule refuses; it then sets what
    /// `.` repeats. With a count the task
    /// passes that many shown tasks, or as many as there are. In VISUAL
    /// mode the selection moves as a block and the count is dropped; with
    /// `block`, a `.` after a block move, `count` rows from the cursor move
    /// as one block again.
    pub(crate) fn move_by(
        &mut self,
        action: Action,
        block: bool,
        count: usize,
    ) {
        let down = action == Action::MoveTaskDown;
        let Some(Span { lo, hi, past }) = self.move_span(down, block, count)
        else {
            return;
        };
        let selected = self.selected_rows().is_some();
        let again = if block || selected {
            Again::Block {
                action,
                count: hi - lo + 1,
            }
        } else {
            Again::Task { action, count }
        };
        let rows = self.rows_between(lo, hi);
        let s = Summary::of(&self.snap, self.clock.today(), lo, rows);
        let answer = decide(again.action(), self, &s);
        let tasks = self.chosen(&ids_of(rows));
        if let Answer::Refused(why) = answer {
            self.refuse(why, &tasks);
            return;
        }
        let Some(anchor) = self.anchor_row(past) else {
            return;
        };
        let targets: Vec<Target> = tasks.iter().map(Chosen::target).collect();
        let place = if down {
            Placement::After(anchor)
        } else {
            Placement::Before(anchor)
        };
        let result = self.attempt(|env| {
            let mut outcome = ops::reorder(env, &targets, &place)?;
            if selected {
                summarize(&mut outcome, tasks.len());
            }
            Ok(outcome)
        });
        if self.took(result) {
            self.again = Some(again);
        }
    }
}

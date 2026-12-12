//! The last selection as the `hints` fuzz follows it beside the list, to
//! check `gv`: a lit `gv` selects as many rows as the selection held, and
//! of the todo file the texts it held, with the person's own writes since,
//! as a task is told by its text.

use std::cell::Cell;

use lsty_core::{errs::Source, keys::Action};

use super::{Hint, Model, Press, Row, Side, claims, dim};
use crate::visual::ENDED;

/// The step byte that presses `gv`. No seed held it, so the seeds keep
/// their keys.
pub(super) const GV: u8 = 0xB2;

/// How many selections the list has ended.
fn ended() -> usize {
    ENDED.with(Cell::get)
}

/// A selection the list ended, by the texts of the todo file it held.
pub(super) struct Remembered {
    /// Which selection of the list it is ([`ended`]).
    ended: usize,
    /// How many rows it held.
    len: usize,
    /// The texts of the todo file it held, and the new text of each line
    /// the person's own writes since rewrote between its ends.
    plus: Vec<Vec<u8>>,
    /// The old text of each of those lines.
    minus: Vec<Vec<u8>>,
}

impl Remembered {
    /// The selection of the rows `rows` of the todo file `todo` and of the
    /// done file, not yet ended.
    fn of(rows: &[Row], todo: &[u8]) -> Self {
        let texts = claims::lines(todo);
        let todo = rows.iter().filter(|r| r.source == Source::Todo);
        Self {
            ended: 0,
            len: rows.len(),
            plus: todo.map(|r| texts[r.nr.index()].into()).collect(),
            minus: Vec::new(),
        }
    }

    /// Follows the person's own write, which made the todo file `was` into
    /// `now`, putting each of its lines at `moved`: each line `between` the
    /// ends (of `was`), a task before and after, counts with its text after
    /// in place of its text before. As a task is told by its text, which
    /// line it is does not matter; another program's write changes no text.
    fn follow(
        &mut self,
        moved: &[Option<usize>],
        [was, now]: [&[u8]; 2],
        between: &[usize],
    ) {
        let [was, now] = [was, now].map(claims::lines);
        let task = |l: &&&[u8]| !l.trim_ascii().is_empty();
        for &i in between {
            let new = moved.get(i).copied().flatten().and_then(|j| now.get(j));
            if let Some((old, new)) =
                was.get(i).filter(task).zip(new.filter(task))
            {
                self.plus.push(new.to_vec());
                self.minus.push(old.to_vec());
            }
        }
    }

    /// Checks the rows a lit `gv` of `m` selected, on the todo file `todo`,
    /// when this is the selection it took them from.
    fn held(&self, m: &Model, todo: &[u8], name: &str) {
        let Some((a, b)) = m.selected_rows() else {
            return;
        };
        if self.ended != ended() {
            return;
        }
        let rows = &m.rows[a.min(b)..=a.max(b)];
        assert_eq!(rows.len(), self.len, "gv: another count: {name}");
        let texts = claims::lines(todo);
        let rows = rows.iter().filter(|r| r.source == Source::Todo);
        let minus = self.minus.iter().map(Vec::as_slice);
        let shown = rows.map(|r| texts[r.nr.index()]);
        let mut shown: Vec<_> = shown.chain(minus).collect();
        let mut held: Vec<_> = self.plus.iter().map(Vec::as_slice).collect();
        shown.sort_unstable();
        held.sort_unstable();
        assert_eq!(shown, held, "gv: other texts than it held: {name}");
    }
}

/// How many selections the list had ended before a key, the selection
/// then, if the list had read the files, and the lines of the todo file on
/// disk from end to end of the last selection and of this one.
type Made = (usize, Option<Remembered>, [Vec<usize>; 2]);

impl Side {
    /// Whether the list holds the todo file as it is on disk.
    pub(super) fn read(&self) -> bool {
        self.model.snap.todo().to_bytes() == self.files()[0]
    }

    /// The todo and done files on disk.
    pub(super) fn files(&self) -> [Vec<u8>; 2] {
        super::files(self.dir.path())
    }

    /// What [`Side::remember`] takes before a key, with the todo file
    /// `todo` on disk.
    pub(super) fn made(&self, todo: &[u8]) -> Made {
        let m = &self.model;
        let rows = m.selected_rows().map(|(a, b)| &m.rows[a..=b]);
        let read = m.snap.todo().to_bytes() == todo;
        let rows = rows.unwrap_or_default();
        let lines = |rows: &[Row]| {
            let todo = rows.iter().filter(|r| r.source == Source::Todo);
            let on_disk = todo.flat_map(|r| self.follow((0, r.nr.index())));
            on_disk.map(|(_, line)| line).collect()
        };
        (
            ended(),
            read.then(|| Remembered::of(rows, todo)),
            [lines(m.last_visual_between()), lines(rows)],
        )
    }

    /// Takes the selection the key `press` ended, or follows the one
    /// remembered through its write; then checks the rows a lit `gv`
    /// selected, if the list `read` the files.
    pub(super) fn remember(
        &mut self,
        (before, selected, [between, ending]): Made,
        press: &Press<'_>,
        (asked, read): (Hint, bool),
    ) {
        let now = ended();
        if now != before {
            let selected = selected.filter(|_| now == before + 1);
            self.last = selected.map(|s| Remembered { ended: now, ..s });
        }
        let Some(last) = &mut self.last else {
            return;
        };
        let [was, wrote] = press.files.map(|f| &f[0][..]);
        // A key that ended the selection wrote between its ends.
        let between = if now == before { between } else { ending };
        last.follow(press.moved, [was, wrote], &between);
        let gv = |(a, answer)| a == Action::ReselectVisual && !dim(answer);
        if asked.is_some_and(gv) && read {
            last.held(&self.model, wrote, press.name);
        }
    }
}

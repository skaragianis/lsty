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

/// A selection the list ended, by the lines of the todo file it held.
pub(super) struct Remembered {
    /// Which selection of the list it is ([`ended`]).
    ended: usize,
    /// How many rows it held.
    len: usize,
    /// Where each line of the todo file it held is now, none once gone, and
    /// its text as it was selected or the person's own writes left it.
    lines: Vec<Line>,
}

/// Where a line held is now, if anywhere, and its text.
type Line = (Option<usize>, Vec<u8>);

impl Remembered {
    /// The selection of the rows `rows` of the todo file `todo` and of the
    /// done file, not yet ended.
    fn of(rows: &[Row], todo: &[u8]) -> Self {
        let texts = claims::lines(todo);
        let line = |r: &Row| (Some(r.nr.index()), texts[r.nr.index()].into());
        let todo = rows.iter().filter(|r| r.source == Source::Todo);
        Self {
            ended: 0,
            len: rows.len(),
            lines: todo.map(line).collect(),
        }
    }

    /// Follows the lines through a write that put each line of the todo
    /// file at `moved`. The person's own write, which made the todo file
    /// `own[0]` into `own[1]`, gives a line it left standing its new text,
    /// only while the line was the text held; another program's write
    /// changes no text, so a line it rewrote is no longer one of the texts
    /// held, even after the person's own write.
    fn follow(&mut self, moved: &[Option<usize>], own: Option<[&[u8]; 2]>) {
        let [was, now] = own.map_or_default(|f| f.map(claims::lines));
        for (at, text) in &mut self.lines {
            let held = at.and_then(|i| was.get(i)) == Some(&&text[..]);
            *at = at.and_then(|i| moved.get(i).copied().flatten());
            let new = at.and_then(|j| now.get(j)).filter(|_| held);
            if let Some(new) = new.filter(|l| !l.trim_ascii().is_empty()) {
                *text = new.to_vec();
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
        let mut shown: Vec<_> = rows.map(|r| texts[r.nr.index()]).collect();
        let mut held: Vec<_> = self.lines.iter().map(|l| &l.1[..]).collect();
        shown.sort_unstable();
        held.sort_unstable();
        assert_eq!(shown, held, "gv: other texts than it held: {name}");
    }
}

/// How many selections the list had ended before a key, and the selection
/// then, if the list had read the files.
type Made = (usize, Option<Remembered>);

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
        (ended(), read.then(|| Remembered::of(rows, todo)))
    }

    /// Takes the selection the key `press` ended, or follows the one
    /// remembered through its write; then checks the rows a lit `gv`
    /// selected, if the list `read` the files.
    pub(super) fn remember(
        &mut self,
        (before, selected): Made,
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
        last.follow(press.moved, (was != wrote).then_some([was, wrote]));
        let gv = |(a, answer)| a == Action::ReselectVisual && !dim(answer);
        if asked.is_some_and(gv) && read {
            last.held(&self.model, wrote, press.name);
        }
    }

    /// Follows the last selection through a write of another program, which
    /// made the todo file `before` into `after`.
    pub(super) fn rewritten(&mut self, before: Vec<u8>, after: Vec<u8>) {
        let Some(last) = &mut self.last else {
            return;
        };
        let [before, after] = [before, after].map(|f| [f, Vec::new()]);
        last.follow(&claims::rows_kept((&before, &after)), None);
    }
}

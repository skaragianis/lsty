//! The last selection as the `hints` fuzz follows it beside the list, to
//! check `gv`: a lit `gv` selects as many rows as the selection held, and
//! of the todo file the very lines it held, where the writes since put
//! them, or, once another program changed the file, lines of their texts.

use std::{cell::Cell, collections::BTreeSet};

use lsty_core::{errs::Source, keys::Action};

use super::{Hint, Press, Row, Side, claims, dim};
use crate::visual::ENDED;

/// The step byte that presses `gv`. No seed held it, so the seeds keep
/// their keys.
pub(super) const GV: u8 = 0xB2;

/// How many selections the list has ended.
fn ended() -> usize {
    ENDED.with(Cell::get)
}

/// For each task of a selection, the lines of the todo file it may be on:
/// one, more when another program left it with twins, none when it is gone.
type Tasks = Vec<BTreeSet<usize>>;

/// A selection the list ended, by the lines of the todo file it held.
pub(super) struct Remembered {
    /// Which selection of the list it is ([`ended`]).
    ended: usize,
    /// How many rows it held.
    len: usize,
    /// Where its tasks stand in the file `list`.
    pub(super) tasks: Tasks,
    /// The todo file before each own write that took one of those lines
    /// out, which its undo gives back byte for byte, and the tasks in it.
    pub(super) out: BTreeSet<(Vec<u8>, Tasks)>,
    /// The todo file as the list last read it. What other programs wrote
    /// between two readings, the list never saw.
    list: Vec<u8>,
}

impl Remembered {
    /// The selection of the rows `rows` of the todo file `todo` and of the
    /// done file, not yet ended.
    fn of(rows: &[Row], todo: &[u8]) -> Self {
        Self {
            ended: 0,
            len: rows.len(),
            tasks: todo_lines(rows).map(|line| [line].into()).collect(),
            out: BTreeSet::new(),
            list: todo.into(),
        }
    }

    /// Follows a reading of the todo file `now` that another program made:
    /// a task is told by its text, and one that is gone stays gone.
    fn read(&mut self, now: &[u8]) {
        if self.list == now {
            return;
        }
        let was = std::mem::replace(&mut self.list, now.into());
        let [was, is] = [&was, now].map(claims::lines);
        for on in &mut self.tasks {
            let same = |j: &usize| on.iter().any(|&i| was[i] == is[*j]);
            *on = (0..is.len()).filter(same).collect();
        }
        self.out.clear();
    }

    /// Follows the person's own write, which made the todo file `now`,
    /// putting each line at `moved`.
    fn follow(&mut self, moved: &[Option<usize>], now: &[u8]) {
        if self.list == now {
            return;
        }
        let was = std::mem::replace(&mut self.list, now.into());
        let to = |&i: &usize| moved.get(i).copied().flatten();
        let out = self.tasks.iter().flatten().any(|i| to(i).is_none());
        let on = |on: &BTreeSet<_>| on.iter().filter_map(to).collect();
        let tasks = self.tasks.iter().map(on).collect();
        let was = (was, std::mem::replace(&mut self.tasks, tasks));
        for (_, back) in self.out.iter().filter(|(file, _)| file == now) {
            for (on, back) in self.tasks.iter_mut().zip(back) {
                on.extend(back);
            }
        }
        self.out.extend(out.then_some(was));
    }

    /// Whether the lines `shown` are those of its tasks, each on another.
    fn on(&self, shown: &[usize]) -> bool {
        let mut taken: Vec<_> = shown.iter().map(|&i| (i, None)).collect();
        shown.len() == self.tasks.len()
            && (0..shown.len()).all(|task| {
                self.place(task, &mut taken, &mut vec![false; shown.len()])
            })
    }

    /// Puts `task` on one of the lines it may be on, each `taken` by the
    /// task beside it, if any, which moves to another when it must.
    fn place(
        &self,
        task: usize,
        taken: &mut [(usize, Option<usize>)],
        tried: &mut [bool],
    ) -> bool {
        (0..taken.len()).any(|i| {
            let (line, other) = taken[i];
            if tried[i] || !self.tasks[task].contains(&line) {
                return false;
            }
            tried[i] = true;
            let free = other.is_none_or(|t| self.place(t, taken, tried));
            if free {
                taken[i].1 = Some(task);
            }
            free
        })
    }

    /// Takes the lines of the rows `rows` a lit `gv` would select as those
    /// of its tasks, if they can be: twins are alike until a write tells
    /// them apart, so which of them the list holds is the list's to say.
    fn settle(&mut self, rows: &[Row]) {
        let shown: Vec<_> = todo_lines(rows).collect();
        if self.on(&shown) {
            self.tasks = shown.into_iter().map(|i| [i].into()).collect();
        }
    }

    /// Checks the rows `rows` a lit `gv` selected.
    fn held(&self, rows: &[Row], name: &str) {
        assert_eq!(rows.len(), self.len, "gv: another count: {name}");
        let (shown, held): (Vec<_>, _) =
            (todo_lines(rows).collect(), &self.tasks);
        let on = self.on(&shown);
        assert!(on, "gv: {shown:?}, not the tasks on {held:?}: {name}");
    }
}

/// The lines of the todo file the rows `rows` show.
fn todo_lines(rows: &[Row]) -> impl Iterator<Item = usize> {
    let todo = rows.iter().filter(|r| r.source == Source::Todo);
    todo.map(|r| r.nr.index())
}

/// How many selections the list had ended before a key, the selection
/// then, if the list had read the files, and the todo file on disk.
type Made = (usize, Option<Remembered>, Vec<u8>);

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
    /// `todo` on disk. The selection remembered follows what the list read
    /// since the key before.
    pub(super) fn made(&mut self, todo: &[u8]) -> Made {
        let (m, list) = (&self.model, self.model.snap.todo().to_bytes());
        // A selection ended outside a checked key is not followed.
        self.last = self.last.take().filter(|last| last.ended == ended());
        if let Some(last) = &mut self.last {
            last.read(&list);
            if let Ok((a, b)) = m.last_visual_rows() {
                last.settle(&m.rows[a.min(b)..=a.max(b)]);
            }
        }
        let rows = m.selected_rows().map(|(a, b)| &m.rows[a..=b]);
        let made = Remembered::of(rows.unwrap_or_default(), todo);
        (ended(), (list == todo).then_some(made), todo.into())
    }

    /// Takes the selection the key `press` ended, or the one remembered,
    /// and follows it through the key: if the list `read` the files, what
    /// another program left before it, then the key's own write. Then
    /// checks the rows a lit `gv` selected.
    pub(super) fn remember(
        &mut self,
        (before, selected, disk): Made,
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
        if read {
            last.read(&disk);
            last.follow(press.moved[0], &press.files[1][0]);
        }
        let gv = |(a, answer)| a == Action::ReselectVisual && !dim(answer);
        let rows = self.model.selected_rows();
        if let Some((a, b)) = rows.filter(|_| asked.is_some_and(gv)) {
            last.held(&self.model.rows[a..=b], press.name);
        }
    }
}

//! The line of the files a name in a message stands for.

use lsty_core::{errs::TaskWords, ops::Pass, todotxt::Line};

use super::{
    At, Files, Name, Of, Press, Rows, Side, Spot,
    claims::{archived, in_state},
    found_by,
};

/// The line a name in a message stands for: the line of the row it is the
/// place of in `rows`, or the one a task no row shows is named by (`line N`,
/// `done:N`); none for a place that is no row.
pub(super) fn line_of(name: &Name, rows: &Rows) -> Option<(usize, usize)> {
    match name.row() {
        Some(row) => rows.get(&row).copied(),
        None => name.line(),
    }
}

/// The line of a task no row of a list shows (`shown`, its lines): the line
/// it is named by (`line N`, `done:N`), or the one of `files` that holds its
/// `id:` (`with_id`). Any other name fails, and so does a line a row shows,
/// whose task is named by the row.
pub(super) fn unshown(
    n: &Name,
    shown: &[(usize, usize)],
    files: &Files,
    name: &str,
) -> (usize, usize) {
    let at = if let Name::Id(id) = n {
        with_id(files, id, name)
    } else {
        n.line()
    };
    let at = at.unwrap_or_else(|| panic!("no line holds {n:?}: {name}"));
    assert!(!shown.contains(&at), "{n:?} is a row: {name}");
    at
}

/// The line of `files` that holds the task `id`, as the list names it:
/// `found_by`, where an id on two lines of the first file with it fails.
pub(super) fn with_id(
    files: &Files,
    id: &str,
    name: &str,
) -> Option<(usize, usize)> {
    found_by(files, id)
        .unwrap_or_else(|()| panic!("id:{id} is on two lines: {name}"))
}

/// The line `(file, at)` of `files`, when it has one.
pub(super) fn line_at(
    files: &Files,
    (file, at): (usize, usize),
) -> Option<&[u8]> {
    files.get(file)?.split(|b| *b == b'\n').nth(at)
}

/// Whether the line `at` of `files`, if there is one, is a done task:
/// marked `x`, or any line of done.txt.
pub(super) fn done_of(files: &Files, at: Spot) -> Option<bool> {
    line_at(files, at).map(|l| at.0 == 1 || Line::parse(l).is_done())
}

impl Side {
    /// The lines on disk of `rows`: a row of the list before the key (`was`)
    /// is followed there ([`Side::follow`]), a row of the list now is one.
    pub(super) fn on_disk(&self, rows: &[Spot], was: bool) -> Vec<Spot> {
        if !was {
            return rows.to_vec();
        }
        rows.iter().flat_map(|&r| self.follow(r)).collect()
    }

    /// The tasks a message says deleted, each a row (the fuzz deletes no
    /// other) whose line before the key (on disk, where the list read it,
    /// followed as another writer moved it) is no line after it, or one left
    /// empty in its place (`preserve`); never a line the list cannot follow,
    /// whose delete the list refuses (`the list changed`).
    pub(super) fn deleted(
        &self,
        press: &Press<'_>,
        files: [&Files; 2],
    ) -> Vec<Name> {
        let deleted: Vec<_> = press.said.named(Of::Deleted).cloned().collect();
        let kept = deleted.iter().find(|n| !self.gone(press, files, n));
        assert!(
            kept.is_none(),
            "{kept:?} said deleted, kept: {}",
            press.name
        );
        deleted
    }

    /// Whether the line of the task `n` before the key is gone after it, as
    /// [`Self::deleted`] reads it.
    fn gone(
        &self,
        press: &Press<'_>,
        [before, wrote]: [&Files; 2],
        n: &Name,
    ) -> bool {
        let (_, at) = self.stood(press, before, n);
        let on = self.follow(at);
        let none = |&(f, l): &Spot| match press.moved[f].get(l) {
            Some(Some(to)) => line_at(wrote, (f, *to)) == Some(b""),
            Some(None) => true,
            None => false,
        };
        !on.is_empty() && on.iter().all(none)
    }
}

/// Whether the task of `line` is done as `(state, text)` says: named by
/// `text` as core names it, by the line before the key (`was`; for an undo,
/// which puts the line back, `line`), and (but for an undo) in `state`, as it
/// was not before the key, with the words it had.
pub(super) fn done_held(
    (state, text): (Pass, &TaskWords),
    [line, was]: [&Line; 2],
    undo: bool,
) -> bool {
    let named = if undo { line } else { was };
    let done = |l: &Line| in_state(state, l, false, "");
    TaskWords::of(named) == *text
        && (undo || done(line) && !done(was) && line.text() == was.text())
}

/// Whether the key archived a done line in `state` for the task `task`,
/// named by `text` as core names it, by the line before the key; the
/// archived line is held to the state and to those words.
pub(super) fn archived_held(
    press: &Press<'_>,
    task: &Name,
    (state, text): (Pass, &TaskWords),
) -> bool {
    let was = press.named(task, At::Before, press.was);
    let was = Line::parse(was.unwrap_or_default());
    let held = |l: &Line| done_held((state, text), [l, &was], false);
    archived(press, held) > 0
}

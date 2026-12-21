//! Whether an undo or a redo names every claim its own write changed, as
//! the files it read and left hold them (`claimed.rs` in the list).

use lsty_core::{errs::lossy, todotxt::Line};

use super::{
    Files, Press, Spot,
    claims::lines,
    line_at,
    said::{Kind, Link, Message, Note},
};

/// What a line holds of a claim: who holds it (`started:` and its first
/// `owner:`, done or not), whether the line is open (a done line, or any
/// line of the done file, never is) and whether it is started.
#[derive(Default)]
struct Side {
    holder: Option<String>,
    open: bool,
    started: bool,
}

impl Side {
    /// The line `(file, at)` of `files`; none is no line.
    fn at(files: &Files, (file, at): Spot) -> Self {
        let Some(line) = line_at(files, (file, at)) else {
            return Self::default();
        };
        let line = Line::parse(line);
        let tags = line.tags();
        Self {
            holder: tags.owner.filter(|_| tags.underway).map(lossy),
            open: file == 0 && !line.is_done(),
            started: tags.underway,
        }
    }

    /// The holder of an open line.
    fn open_holder(&self) -> Option<&str> {
        self.holder.as_deref().filter(|_| self.open)
    }
}

/// A note of a claim: which, whose, and whether `now yours` follows it;
/// a stop's `(was claimed by X)` stands for a `was` note, with or
/// without `now yours`.
type Told = (Note, String, Option<bool>);

/// The notes of a claim `body` says, and each stop that says whose claim
/// it was, as [`Told`].
fn said(body: &Message) -> Vec<Told> {
    let mut said = Vec::new();
    let mut clauses = body.clauses.iter().peekable();
    while let Some(c) = clauses.next() {
        if let Kind::Claim { how, holder } = &c.kind {
            let yours = clauses.next_if(|c| matches!(c.kind, Kind::Yours));
            said.push((*how, holder.clone(), Some(yours.is_some())));
        } else if let Kind::Waits(_, Link::Stopped(Some(holder))) = &c.kind {
            said.push((Note::Was, holder.clone(), None));
        }
    }
    said
}

/// What the line `was` read and the line `now` left say: `was` when an
/// open line held a claim the line left does not, `is` when an open line
/// left holds one the line read did not.
fn changed(was: &Side, now: &Side, out: &mut Vec<Told>) {
    let (had, has) = (was.open_holder(), now.open_holder());
    if let Some(x) = had.filter(|&x| now.holder.as_deref() != Some(x)) {
        let yours = now.open && now.started && now.holder.is_none();
        out.push((Note::Was, x.to_owned(), Some(yours)));
    }
    if let Some(y) = has.filter(|&y| was.holder.as_deref() != Some(y)) {
        out.push((Note::Is, y.to_owned(), Some(false)));
    }
}

/// An undo or a redo says a note of each claim its own write changed and
/// no other ([`changed`]): each line of the todo file read against the line
/// it is after the write, one taken out whole (blanked) or moved to the
/// done file against none (a done line is never open), and one the step
/// moved back from the done file against its done line. A line brought in
/// whole says none. A line two pairs give, whose done lines differ in their
/// claim, may say it or not.
pub(super) fn claims_told(press: &Press<'_>, body: &Message) {
    if !press.history() {
        return;
    }
    // a write refused left the files as read: whatever its step paired
    let (must, mut may) = if press.files[0] == press.files[1] {
        (Vec::new(), Vec::new())
    } else {
        changes(press)
    };
    let mut said = said(body);
    let name = press.name;
    for told in must {
        let i = said.iter().position(|s| meets(s, &told));
        let i = i.unwrap_or_else(|| panic!("{told:?} not said: {name}"));
        said.swap_remove(i);
    }
    for s in said.iter().filter(|s| s.2.is_some()) {
        let i = may.iter().position(|told| meets(s, told));
        let i = i.unwrap_or_else(|| panic!("{s:?} not changed: {name}"));
        may.swap_remove(i);
    }
}

/// The notes the write of `press` must say, and those it may
/// ([`claims_told`]).
fn changes(press: &Press<'_>) -> (Vec<Told>, Vec<Told>) {
    let [read, left] = press.files;
    let mut must = Vec::new();
    // a blank line written over is a line brought in whole
    let read_lines = lines(&read[0]).into_iter().enumerate();
    for (at, _) in read_lines.filter(|(_, line)| !line.is_empty()) {
        let to = press.forth((0, at));
        let now = to.map_or_else(Side::default, |to| Side::at(left, to));
        changed(&Side::at(read, (0, at)), &now, &mut must);
    }
    let mut may = Vec::new();
    // a line written over a blank or made: from the done file, or brought
    // in whole
    for at in 0..lines(&left[0]).len() {
        let was = press.back((0, at)).and_then(|at| line_at(read, at));
        if was.is_none_or(<[u8]>::is_empty) {
            let (told, sure) = from_done(press, at);
            if sure { &mut must } else { &mut may }.extend(told);
        }
    }
    (must, may)
}

/// The notes of the line `at` of the todo file left, read against each
/// done line the step moved into it, and whether every such line gives the
/// same. A done line is never open, so each gives the one `is` note of the
/// line left or none.
fn from_done(press: &Press<'_>, at: usize) -> (Vec<Told>, bool) {
    let now = Side::at(press.files[1], (0, at));
    let mut sides = press.sent((0, at)).map(|done| {
        let mut told = Vec::new();
        let was = Side::at(&[Vec::new(), done.to_vec()], (1, 0));
        changed(&was, &now, &mut told);
        told
    });
    let mut told = sides.next().unwrap_or_default();
    let mut sure = true;
    for other in sides {
        if other != told {
            sure = false;
            told.extend(other);
        }
    }
    (told, sure)
}

/// Whether the note `said` is the note `told`.
fn meets(said: &Told, told: &Told) -> bool {
    said.0 == told.0
        && said.1 == told.1
        && said.2.is_none_or(|y| Some(y) == told.2)
}

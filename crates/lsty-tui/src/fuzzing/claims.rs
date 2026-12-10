//! The notes of a claim a message says, read against the lines the write
//! touched.

use std::iter::Peekable;

use lsty_core::{
    clip::Pasteboard,
    errs::lossy,
    keys::Action,
    ops::Pass,
    todotxt::{Kind as Token, Line, TokenView, is_claim_key},
};

use super::{
    Files, Press, Rows, but_tags, line_at, line_named, line_of,
    said::{
        Back, Clause, Count, Echo, Kind, Link, Message, Name, Note, Of, PASSES,
    },
    with_id,
};
use crate::{
    messages::name_of,
    model::Model,
    press::{Command, repeats_over},
};

/// What a line holds of a claim, as the core reads it: whether it is done,
/// has `started:`, and who its first `owner:` names, if anyone. A deleted
/// task holds none.
#[derive(Default)]
pub(super) struct Held {
    done: bool,
    started: bool,
    owner: Option<String>,
}

impl Held {
    pub(super) fn of(line: &[u8]) -> Self {
        let line = Line::parse(line);
        let tags = line.tags();
        Self {
            done: line.is_done(),
            started: tags.underway,
            owner: tags.owner.map(|o| String::from_utf8_lossy(o).into_owned()),
        }
    }

    /// The line `(file, at)` of `files`.
    pub(super) fn at(files: &Files, (file, at): (usize, usize)) -> Self {
        let line = files[file].split(|b| *b == b'\n').nth(at);
        Self::of(line.unwrap_or_default())
    }

    /// The line as it is once reopened.
    pub(super) fn reopened(self) -> Self {
        Self {
            done: false,
            ..self
        }
    }

    /// Whether the line holds the claim of `holder`: `started:` and the
    /// holder as its first `owner:`.
    fn held_by(&self, holder: &str) -> bool {
        self.started && self.owner.as_deref() == Some(holder)
    }

    /// Whether the line is the person's own start: open, with `started:`
    /// and no owner.
    fn yours(&self) -> bool {
        self.started && self.owner.is_none() && !self.done
    }
}

/// A note of a claim in a message: the task it names, the owner, and
/// whether the product names the task by its row before the key.
pub(super) struct Claim<'a> {
    pub(super) holder: &'a str,
    pub(super) row: Option<usize>,
    /// The line of the task before the key and after it, in the files read
    /// and the files written; the same line for a row of the list shown now.
    pub(super) before: Option<(usize, usize)>,
    pub(super) after: Option<(usize, usize)>,
    pub(super) note: Note,
    /// The note is followed by `now yours`.
    pub(super) yours: bool,
    /// The key deleted or cut the task, and so wrote its note by the row it
    /// had in the list it read: the list shown before a plain key or a
    /// redo, which runs the key again. An undo names it as the earlier key
    /// did, so it is not this.
    pub(super) gone: bool,
    /// The body says the task left its line, as a key or as an undo or redo.
    pub(super) left: bool,
}

impl<'a> Claim<'a> {
    pub(super) fn of(
        press: &Press<'_>,
        (now, files): (&Rows, (&Files, &Files)),
        body: &Message,
        (name, note, holder): (&Name, Note, &'a str),
    ) -> Self {
        let row = name.row();
        // A count in place of `N deleted` leaves the notes.
        let deleted = body.named(Of::Deleted).any(|n| n == name);
        let left = row.is_some()
            && (deleted || body.named(Of::Archived).any(|n| n == name));
        let gone = press.way != Some(Action::Undo)
            && (press.cut || deleted)
            && row.is_some();
        // A task named by its `id:` is where each file set holds it.
        let by_id = |files| match name {
            Name::Id(id) => with_id(files, id, press.name),
            Name::Row(_) | Name::Line(_) | Name::Done(_) => line_of(name, now),
        };
        Self {
            holder,
            row,
            before: by_id(files.0),
            after: by_id(files.1),
            note,
            yours: false,
            gone,
            left,
        }
    }

    /// Whether the note is true of a line, as it stood before the write and
    /// as it stands after (a deleted task holds none): `is` when the line
    /// after holds the claim, `was` when the line before did and the line
    /// after does not, taken over when the line before did and the line
    /// after has `started:` and another owner first. `now yours` follows a
    /// `was` exactly when the line after is the person's own start.
    pub(super) fn true_of(&self, before: &Held, after: &Held) -> bool {
        let (was, now) =
            (before.held_by(self.holder), after.held_by(self.holder));
        let other = after.started
            && after.owner.as_deref().is_some_and(|o| o != self.holder);
        let said = match self.note {
            Note::Is => now,
            Note::Was => was && !now,
            Note::TakenOver => was && other,
        };
        let yours = matches!(self.note, Note::Was) && after.yours();
        said && self.yours == yours
    }
}

/// A dependent stopped is its line before without its claim tags, and the
/// clause names the owner of that line when it was started, none when it
/// was not.
pub(super) fn claim_cut(holder: Option<&str>, now: &[u8], was: &[u8]) -> bool {
    let held = Held::of(was);
    let claim =
        |t: &TokenView<'_>| t.kind == Token::Tag && is_claim_key(t.key);
    now.split(|b| *b == b' ').collect::<Vec<_>>() == but_tags(was, claim)
        && held.owner.filter(|_| held.started).as_deref() == holder
}

/// What a reopened task says of its claim, by the line after the write:
/// back to its first owner, or the person's own start, when it is open and
/// started; nothing when it is not.
pub(super) fn back_to(after: &Held) -> Option<Back> {
    let open = after.started && !after.done;
    let owner = after.owner.clone();
    let back = owner.map_or(Back::YoursAgain, Back::To);
    open.then_some(back)
}

/// A clause `N reopened` (or `N reopened as M`) and the clauses that follow
/// it for the same task: whose claim it is back to, and a stop.
pub(super) struct Reopen<'a> {
    /// The place of the task now.
    pub(super) now: &'a Name,
    /// The place of the task before the key, when a clause then stopped it.
    pub(super) stopped: Option<&'a Name>,
    pub(super) back: Option<&'a Back>,
}

impl<'a> Reopen<'a> {
    /// Reads the clause `clause`, and takes the clause after it that says
    /// whose claim the task is back to from `rest`.
    pub(super) fn of(
        clause: &'a Clause,
        rest: &mut Peekable<impl Iterator<Item = &'a Clause>>,
    ) -> Option<Self> {
        let (from, now) = match (&clause.kind, &clause.name) {
            (Kind::Reopened, Some(task)) => (task, task),
            (Kind::Moved(m), _) if m.via.reopens() => (&m.from, &m.to),
            _ => return None,
        };
        let back = rest.next_if(|c| matches!(c.kind, Kind::Back(_)));
        let back = match back.map(|c| &c.kind) {
            Some(Kind::Back(back)) => Some(back),
            _ => None,
        };
        let stop = match rest.peek() {
            Some(Clause {
                kind: Kind::Waits(w),
                name: Some(task),
                ..
            }) if w.link == Link::Stopped && task == now => Some(from),
            _ => None,
        };
        Some(Self {
            now,
            stopped: stop,
            back,
        })
    }
}

/// The count `action` runs with: the one typed, or for `.` what the action it
/// repeats runs over.
pub(super) fn count(model: &Model, action: Option<Action>) -> usize {
    let again = model
        .again
        .as_ref()
        .filter(|_| action == Some(Action::Repeat));
    let typed = model.typed_count();
    again.map_or(typed, |a| repeats_over(a, typed))
}

/// How a message names the one done task the key acts on, as the list shows
/// it, over the rows of the `count` the key runs with.
pub(super) fn closed(model: &Model, count: usize) -> Option<String> {
    let [row] = model.rows_of(count) else {
        return None;
    };
    let line = model.snap.line(model.snap.at(row.source, row.nr)?);
    line.is_done().then(|| name_of(line))
}

/// Each clause that echoes a line holds of it: an edit, the line as
/// written; an echo, what [`echo_held`] reads. The line is the one its task
/// has after the key, or for an undo, which put back the lines before the
/// key it undoes, the one its row stands on after it. A line that left the
/// list is found by its words among the done lines (a line another writer
/// moved is not where the list showed it): one the key archived among
/// those of done.txt after the key, one more than before, a closed task a
/// key refused among those before.
pub(super) fn echoes_held(press: &Press<'_>, files: [&Files; 2], now: &Rows) {
    let undo = press.way == Some(Action::Undo);
    for c in &press.said.clauses {
        // The line of the task and the line at its place on the other side
        // of the key, and whether it is a line of done.txt.
        let lines = |task, after| {
            let at = line_named(task, now, files[after], press.name);
            let lines = [after, 1 - after]
                .map(|f| line_at(files[f], at).unwrap_or_default());
            (lines, at.0 == 1)
        };
        let held = match (&c.name, &c.kind) {
            (Some(task), Kind::Edited(line)) => {
                lines(task, usize::from(!undo)).0[0] == line.as_bytes()
            }
            (Some(_), Kind::Echo(Echo::Done { state, text, .. }))
                if c.kind.turned() && !undo =>
            {
                let held = |l: &Line| {
                    lossy(&l.text()) == *text && in_state(*state, l, false, "")
                };
                archived(files, held) > 0
            }
            (Some(task), Kind::Echo(echo)) => {
                let (lines, kept) = lines(task, 1);
                let [line, was] = lines.map(Line::parse);
                echo_held(echo, [&line, &was], undo, kept)
            }
            (None, Kind::Closed(words)) => {
                press.closed.as_ref() == Some(words)
            }
            _ => continue,
        };
        assert!(held, "unknown clause {c:?}: {}", press.name);
    }
}

/// Whether `line`, the line of a task, holds what `echo` says of it, and
/// `was`, the line at its place on the other side of the key, held it
/// already when the echo says so, and did not when it says the key did
/// it (or, for a new priority, the priority it had). For an `undo`,
/// `line` is the line it put back, which holds the words of a task done
/// and nothing else the key wrote. `done_file`: both are lines of done.txt.
fn echo_held(
    echo: &Echo,
    [line, was]: [&Line; 2],
    undo: bool,
    done_file: bool,
) -> bool {
    let kept = |holds: &dyn Fn(&Line) -> bool, already: bool| {
        holds(line) && holds(was) == already
    };
    let tagged =
        |l: &Line, tag: &str| l.tokens().any(|t| t.text == tag.as_bytes());
    match echo {
        Echo::Done { state, text, .. } => {
            let held = in_state(*state, line, false, "");
            lossy(&line.text()) == *text && (undo || held)
        }
        _ if undo => true,
        Echo::Underway(on) => {
            let underway =
                |l: &Line| in_state(Pass::Underway, l, done_file, "");
            kept(&|l| underway(l) == *on, false)
        }
        Echo::Passed { why, due } => {
            let due = due.as_deref().unwrap_or_default();
            kept(&|l| in_state(*why, l, done_file, due), true)
        }
        Echo::Tag { tag, has, already } => {
            kept(&|l| tagged(l, tag) == *has, *already)
        }
        Echo::Priority { to, already } => {
            kept(&|l| l.priority() == *to, *already)
        }
        Echo::Prioritized { from, to } => {
            line.priority() == Some(*to) && was.priority() == *from
        }
    }
}

/// Each count a message says is the number it counts. A yank counts the
/// lines it put on the clipboard (`board`); a paste the lines it added, one
/// a task, but a task it moved adds one only when it was cut. For a key
/// that is no undo or redo (those say again what their key said), see
/// [`tasks_held`].
pub(super) fn counts_held(
    press: &Press<'_>,
    files: [&Files; 2],
    runs: Option<Command>,
    board: &impl Pasteboard,
) {
    let undo = press.way == Some(Action::Undo);
    let lines = |f: &Files| f.iter().map(|t| non_empty(t)).sum::<usize>();
    let [then, now] = [undo, !undo].map(|f| lines(files[usize::from(f)]));
    for (c, n, count) in counts(press) {
        let held = match count {
            Count::Yanked => n == non_empty(&board.read().unwrap_or_default()),
            Count::Pasted { moved } => {
                (then + n - moved..=then + n).contains(&now)
            }
            Count::Did(_)
            | Count::Changed(_)
            | Count::Moved
            | Count::Passed(_) => true,
        };
        assert!(held, "the count {c:?} is wrong: {}", press.name);
    }
    if press.way.is_none() {
        tasks_held(press, files, runs);
    }
}

/// A key counts the lines it acted on: each count of what it did is of a
/// line it changed into the state its command (`runs`) leaves (or left
/// empty, archived to done.txt in that state), from another; each count of
/// tasks it passed over is of a reason its command gives ([`PASSES`]), and
/// of a line it left as it was in that state; a prompt's counts of the
/// lines it changed or left unchanged are exact. All its counts of tasks
/// together are at most those lines, and with the tasks it names one by one
/// cover them all (a name can also be a note on a counted task).
fn tasks_held(press: &Press<'_>, files: [&Files; 2], runs: Option<Command>) {
    let today = press.today.to_string();
    // Each seen line before and after the key, and whether it is of done.txt.
    let mut lines: Vec<_> = press
        .seen
        .iter()
        .filter_map(|&at| {
            let [was, line] = files.map(|f| line_at(f, at));
            Some((was?, line?, at.0 == 1))
        })
        .collect();
    let kept = lines.iter().filter(|(was, line, _)| was == line).count();
    drop_unarchived(&mut lines, files, runs);
    let changed = [kept, press.seen.len() - kept];
    let mut tasks = 0;
    for (c, n, count) in counts(press) {
        let held = match count {
            Count::Did(_) | Count::Passed(_) => {
                in_count(count, runs, &lines, &today).is_some_and(|m| n <= m)
            }
            Count::Changed(c) => n == changed[usize::from(*c)],
            Count::Moved | Count::Pasted { .. } | Count::Yanked => true,
        };
        tasks += if count.of_tasks() { n } else { 0 };
        assert!(held, "the count {c:?} is wrong: {}", press.name);
    }
    let names: Vec<_> = press
        .said
        .clauses
        .iter()
        .filter_map(|c| c.name.as_ref())
        .collect();
    let first = |(i, n): &(usize, &&Name)| !names[..*i].contains(n);
    let apart = names.iter().enumerate().filter(first).count();
    let seen = press.seen.len();
    let all = tasks == 0 || (tasks <= seen && seen <= tasks + apart);
    assert!(all, "{tasks} tasks counted: {}", press.name);
}

/// Drops the lines the key emptied beyond the done lines it wrote in the
/// state its command (`runs`) leaves with their words: one pool over all
/// the emptied lines, taken in seen order.
fn drop_unarchived(
    lines: &mut Vec<Seen<'_>>,
    files: [&Files; 2],
    runs: Option<Command>,
) {
    let emptied = |(was, line, _): &Seen<'_>| line.is_empty() && was != line;
    let words: Vec<_> = (lines.iter().filter(|l| emptied(l)))
        .map(|(was, ..)| Line::parse(was).text())
        .collect();
    let state = runs.and_then(|r| PASSES.iter().find(|(_, cs)| cs[0] == r));
    let held = |l: &Line, state| {
        words.contains(&l.text()) && in_state(state, l, false, "")
    };
    let mut spare = state.map_or(0, |&(s, _)| archived(files, |l| held(l, s)));
    lines.retain(|l| {
        !emptied(l) || spare.checked_sub(1).inspect(|s| spare = *s).is_some()
    });
}

/// The counts a message says, each with its clause and number.
fn counts<'a>(
    press: &'a Press<'_>,
) -> impl Iterator<Item = (&'a Clause, usize, &'a Count)> {
    press.said.clauses.iter().filter_map(|c| {
        let Kind::Count(n, count) = &c.kind else {
            return None;
        };
        Some((c, *n, count))
    })
}

/// A line seen before and after a key, and whether it is of done.txt.
type Seen<'a> = (&'a [u8], &'a [u8], bool);

/// How many of `lines` are of what `count`, of `Did` or `Passed`, says,
/// when the command `runs` says it ([`PASSES`]): lines changed into the
/// state the command leaves, or left as they were in the reason it gives.
fn in_count(
    count: &Count,
    runs: Option<Command>,
    lines: &[Seen<'_>],
    today: &str,
) -> Option<usize> {
    let r = runs?;
    let (row, already) = match *count {
        Count::Did(c) => {
            (PASSES.iter().find(|(_, cs)| cs[0] == c && c == r), false)
        }
        Count::Passed(why) => (
            PASSES.iter().find(|(p, cs)| *p == why && cs.contains(&r)),
            true,
        ),
        Count::Changed(_)
        | Count::Moved
        | Count::Pasted { .. }
        | Count::Yanked => (None, false),
    };
    let (state, _) = row?;
    let held = lines.iter().filter(|l| is_in(*state, already, l, today));
    Some(held.count())
}

/// Whether `line` is in `state` after the key, left as it was (`already`)
/// in it, or changed into it from another; a line done is empty if
/// archived.
fn is_in(
    state: Pass,
    already: bool,
    &(was, line, d): &Seen<'_>,
    today: &str,
) -> bool {
    let is = |l| in_state(state, &Line::parse(l), d, today);
    let left = match line {
        [] => matches!(state, Pass::AlreadyDone | Pass::AlreadyWontdo),
        _ => is(line),
    };
    (was == line) == already && is(was) == already && left
}

/// Whether `line` is in the state `why` names, as the core reads it: a
/// line is done when marked or a line of done.txt (`done_file`), won't do
/// when done with `wontdo:`, underway when started and not done, already
/// due when open and due on `due`.
fn in_state(why: Pass, line: &Line, done_file: bool, due: &str) -> bool {
    let done = line.is_done() || done_file;
    let tags = line.tags();
    match why {
        Pass::AlreadyDone => done && !line.has_wontdo(),
        Pass::AlreadyWontdo => done && line.has_wontdo(),
        Pass::Underway => tags.underway && !done,
        Pass::NotUnderway => !tags.underway || done,
        Pass::AlreadyDue => !done && tags.due == Some(due),
    }
}

/// The done lines of `files`.
fn done_lines(files: &[Vec<u8>]) -> impl Iterator<Item = Line> {
    let lines = files.iter().flat_map(|f| f.split(|b| *b == b'\n'));
    lines.map(Line::parse).filter(Line::is_done)
}

/// How many more done lines of done.txt hold `held` after the key than
/// before: what the key archived.
fn archived(files: [&Files; 2], held: impl Fn(&Line) -> bool) -> usize {
    let [then, now] = files.map(|f| done_lines(&f[1..]).filter(&held).count());
    now.saturating_sub(then)
}

/// The lines of `text` that are not empty.
fn non_empty(text: &[u8]) -> usize {
    text.split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .count()
}

#[cfg(test)]
#[path = "claims_tests.rs"]
mod tests;

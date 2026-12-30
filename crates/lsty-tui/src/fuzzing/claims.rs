//! The notes of a claim a message says, read against the lines the write
//! touched.

use std::iter::{Peekable, repeat_n};

use lsty_core::{
    clip::Pasteboard,
    errs::{Id, Nr, Role, Shown, Source, TaskWords, lossy},
    keys::Action,
    lineid,
    links::link_in,
    ops::{FileRecord, Pass},
    todotxt::{Kind as Token, Line, TokenView, one_line, trim},
};

use super::{
    At, Files, Press, Rows, Spot, archived, archived_held, checked_alone,
    clip::{Clip, Moved},
    done_held, done_of,
    finished::{Seen, seen_lines},
    hinted::hint_held,
    line_at, line_of, own,
    pressed::Shift,
    said::{
        Back, By, Clause, Count, Echo, Is, Kind, Link, Message, Name, Note,
        Of, Over, PASSES, Said, Shut, Unkept, Unwritten, Via, left_by,
    },
    waits::holders,
    with_id,
};
use crate::{
    history::Way,
    messages::words_of,
    model::Model,
    press::{Command, repeats_over},
    rows::Row,
    test_util::Board,
};

mod refound;

use refound::{blocking, found_after, refind, refound, say};

/// What a line holds of a claim, as the core reads it: whether it is done,
/// has `started:`, and who its first `owner:` names, if anyone. A deleted
/// task holds none.
#[derive(Default)]
pub(super) struct Held {
    done: bool,
    started: bool,
    pub(super) owner: Option<String>,
}

impl Held {
    pub(super) fn of(line: &[u8]) -> Self {
        let line = Line::parse(line);
        let tags = line.tags();
        Self {
            done: line.is_done(),
            started: tags.underway,
            owner: tags.owner.map(lossy),
        }
    }

    /// The line `(file, at)` of `files`.
    pub(super) fn at(files: &Files, at: Spot) -> Self {
        let done = done_of(files, at) == Some(true);
        let held = Self::of(line_at(files, at).unwrap_or_default());
        Self { done, ..held }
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
    /// The name is the line the task was moved to from the other file, which
    /// the key wrote: no line it read.
    pub(super) sent: Option<Vec<Held>>,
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
        let gone = press.aim != Some(Action::Undo)
            && (press.aim == Some(Action::Delete) || deleted)
            && row.is_some();
        let took = press.took(name);
        let after = Self::stands(press, now, name);
        let sent = after.and_then(|to| archived::sent_from(press, to));
        // no task is on a blank line, but a row may be what is left of one
        let task = |at| row.is_some() || line_at(files.1, at) != Some(b"");
        let kept = after.filter(|&at| sent.is_none() && task(at));
        Self {
            holder,
            row,
            before: took.or_else(|| kept.and_then(|at| press.back(at))),
            after,
            note,
            yours: false,
            gone,
            sent,
        }
    }

    /// The line after the key that `name` stands for: none for a task the
    /// key took out ([`Press::took`]), whose line may be another's now.
    fn stands(press: &Press<'_>, now: &Rows, name: &Name) -> Option<Spot> {
        if press.took(name).is_some() {
            return None;
        }
        match name {
            Name::Id(id) => with_id(press.files[1], id, press.name),
            Name::Row(_) | Name::Line(_) | Name::Done(_) | Name::Words(_) => {
                line_of(name, now)
            }
        }
    }

    /// Whether the note is true of a line, as it stood before the write and
    /// as it stands after (a deleted task holds none): `is` when the line
    /// after holds the claim and the line before did not, `was` when the
    /// line before did and the line after does not. `now yours` follows a
    /// `was` exactly when the line after is the person's own start.
    pub(super) fn true_of(&self, [before, after]: [&Held; 2]) -> bool {
        let (was, now) =
            (before.held_by(self.holder), after.held_by(self.holder));
        let said = match self.note {
            Note::Is => now && !was,
            Note::Was => was && !now,
        };
        let yours = matches!(self.note, Note::Was) && after.yours();
        said && self.yours == yours
    }

    /// Whether the note is true of the line of its task before the key and
    /// after it; a task the key deleted holds no line after.
    pub(super) fn held(
        &self,
        press: &Press<'_>,
        (before, after): (&Files, &Files),
    ) -> bool {
        let held = |l| Held::at(before, l);
        if self.gone {
            let was = self.row.and_then(|n| press.was.get(&n));
            let then = |&at| Held::at(press.listed, at);
            return was.is_some_and(|at| {
                self.true_of([&then(at), &Held::default()])
            });
        }
        let later = self
            .after
            .map_or_else(Held::default, |at| Held::at(after, at));
        let holds = |at| self.true_of([&held(at), &later]);
        match self.before {
            Some(at) => holds(at),
            None => {
                (self.sent.iter().flatten()).any(|h| self.true_of([h, &later]))
            }
        }
    }
}

/// What a reopened task says of its claim, by the line after the write:
/// back to its first owner, or the person's own start, when it is open and
/// started; nothing when it is not.
pub(super) fn back_to(after: &Held) -> Option<Back> {
    let open = after.started && !after.done;
    open.then(|| after.owner.clone().map_or(Back::YoursAgain, Back::To))
}

/// A clause `N reopened` (or `N reopened as M`) and the clause that follows
/// it for the same task: whose claim it is back to.
pub(super) struct Reopen<'a> {
    /// The place of the task now.
    pub(super) now: &'a Name,
    pub(super) back: Option<&'a Back>,
}

impl<'a> Reopen<'a> {
    /// Reads the clause `clause`, and takes the clause after it that says
    /// whose claim the task is back to from `rest`.
    pub(super) fn of(
        clause: &'a Clause,
        rest: &mut Peekable<impl Iterator<Item = &'a Clause>>,
    ) -> Option<Self> {
        let now = match (&clause.kind, &clause.name) {
            (Kind::Reopened, Some(task)) => task,
            (Kind::Moved(m), _) if m.via == Via::Reopened => &m.to,
            _ => return None,
        };
        let back = rest.next_if(|c| matches!(c.kind, Kind::Back(_)));
        let back = match back.map(|c| &c.kind) {
            Some(Kind::Back(back)) => Some(back),
            _ => None,
        };
        Some(Self { now, back })
    }
}

/// The count `action` runs with: the one typed, one for an action that
/// does not read it (a move acts on the cursor task), or for `.` what the
/// action it repeats runs over.
pub(super) fn count(model: &Model, action: Option<Action>) -> usize {
    let typed = model.typed_count();
    match (action, &model.again) {
        (Some(Action::Repeat), Some(a)) => repeats_over(a, typed),
        (Some(a), _) if !a.counts_tasks() => 1,
        _ => typed,
    }
}

/// How a message names the one done task of `rows`, as the list shows it:
/// by its place on a row of the todo file, else (archived) by its words.
fn closed(model: &Model, rows: &[Row]) -> Option<Shown> {
    let [row] = rows else {
        return None;
    };
    let line = model.snap.line(model.snap.at(row.source, row.nr)?);
    if !line.is_done() && row.source == Source::Todo {
        return None;
    }
    let lines = (row.source == Source::Todo).then(|| model.lines());
    let place = lines.and_then(|l| l.get(&row.place()).copied());
    Some(place.map_or_else(|| Shown::Words(words_of(line)), Shown::Row))
}

/// The rows `action` acts on, those of the [`count`] it runs with: how a
/// message names the one done task among them ([`closed`]), and the lines
/// the rule of the key reads.
pub(super) fn over(
    model: &Model,
    action: Option<Action>,
) -> (Option<Shown>, Vec<Spot>) {
    let rows = model.rows_of(count(model, action));
    let lines = rows.iter().map(|r| super::line(r.place())).collect();
    (closed(model, rows), lines)
}

/// A key that says a refusal writes nothing; the undo word, run or
/// refused, is the way of the key's own step.
fn left_alone(press: &Press<'_>) {
    let name = press.name;
    let refusal = press.said.clauses.iter().find(|c| c.kind.refuses());
    let left = refusal.is_none() || press.files[0] == press.files[1];
    assert!(left, "a refusal wrote: {refusal:?}: {name}");
    let (way, step) = (press.said.way, press.way().map(Way::said));
    assert!(way.is_none() || way == step, "{way:?} of {step:?}: {name}");
}

/// Each clause that echoes a line holds of it: an edit, the line as
/// written; an echo, what [`echo_held`] reads; a next occurrence, an open
/// line of its words; a refusal, the lines it is over (`over`) as it
/// says. The line is the one its task has after the key, or for an undo,
/// which put back the lines before the key it undoes, the one its row
/// stands on after it. A line that left the list is found by its words
/// among the done lines (a line another writer moved is not where the list
/// showed it): one the key archived among those of done.txt after the key,
/// one more than before, a closed task a key refused among those before.
/// One named by its words is the line of the field left open
/// ([`Press::draft`]), else one of the clipboard (`board`): only a refused
/// commit of a new task or a refused paste names a line it would have added.
pub(super) fn echoes_held(press: &Press<'_>, now: &Rows, board: &Board) {
    let board = board.read().unwrap_or_default();
    let added = press.draft.map_or(&board[..], |(_, l)| l.as_bytes());
    let (files, undo) = (press.files, press.aim == Some(Action::Undo));
    left_alone(press);
    for c in &press.said.clauses {
        assert!(hint_held(c, press, now), "hint: {c:?}: {}", press.name);
        // The line of the task after the key and as it was before it, and
        // whether it is a line of done.txt.
        let lines = |task| {
            let (wrote, at) = press.spot(task, At::After, now);
            let was = press.back(at).and_then(|at| line_at(files[0], at));
            let line = line_at(wrote, at).unwrap_or_default();
            ([line, was.unwrap_or_default()], at.0 == 1)
        };
        let held = match (&c.name, &c.kind) {
            (Some(Name::Words(words)), Kind::Echo(echo)) => {
                let lines = added.split(|b| *b == b'\n').map(Line::parse);
                let held = |l: Line| echo_held(echo, [&l, &l], false, false);
                lines.filter(|l| *words == words_of(l)).any(held)
            }
            // An undo or redo that takes a `dep:` off, on an id that finds no
            // single task, says the waiting line as it leaves it.
            (Some(task), Kind::Edited(line)) => {
                lines(task).0.contains(&line.as_slice())
            }
            (Some(task), Kind::Echo(Echo::Done { state, text, .. }))
                if c.kind.turned() && !undo =>
            {
                archived_held(press, task, (*state, text))
            }
            (Some(task), Kind::Echo(echo)) => {
                let (lines, kept) = lines(task);
                let [line, was] = lines.map(Line::parse);
                echo_held(echo, [&line, &was], undo, kept)
            }
            // The archived line's words are held by the done clause before.
            (Some(_), Kind::Series(_, Some(_))) => {
                let held = |l: &Line| c.kind.recurs(l, b"");
                archived(press, held) > 0
            }
            (Some(task), Kind::Added { id, text }) => {
                let line = press.named(task, own(&c.kind, undo), now);
                let line = Line::parse(line.unwrap_or_default());
                // a line the fuzz adds holds an id only of a line the
                // clipboard holds that no line of todo.txt does (`retyped`),
                // which then finds it
                let id = id.as_deref().map(str::as_bytes);
                TaskWords::of(&line) == *text && line.tags().id == id
            }
            (Some(task), Kind::NextAdded(..) | Kind::Series(..)) => {
                let ([line, was], _) = lines(task);
                c.kind.recurs(&Line::parse(line), was)
            }
            (Some(task), Kind::Is(fixed)) => {
                let ([line, _], done_file) = lines(task);
                is_held(*fixed, &Line::parse(line), done_file)
            }
            (None, Kind::Unselectable(c)) => press.ranged == Some(c),
            (_, kind) => {
                let Some(held) = left_held(c, press, now) else {
                    assert!(kind.by() != By::Echo, "{c:?}: {}", press.name);
                    continue;
                };
                held
            }
        };
        assert!(held, "not held: {c:?}: {}", press.name);
    }
}

/// Whether a clause that says why the key left the files as they were (a
/// move already there, of a line it acts on, a stamp it would change, a
/// task it would empty), why it refused the lines it is over (a dim key),
/// or what of a typed text finds no task or stays on its line, holds of
/// them, a refusal only over files the key left as they were: none for a
/// clause of another kind.
fn left_held(c: &Clause, press: &Press<'_>, now: &Rows) -> Option<bool> {
    let files = press.files;
    let at = |task| press.spot(task, At::After, now).1;
    let line = |task| {
        let line = press.named(task, At::After, now);
        Line::parse(line.unwrap_or_default())
    };
    Some(match (&c.name, &c.kind) {
        // each task of the block the move would have moved
        (task, Kind::Unwritten(Unwritten::AlreadyThere)) => {
            let seen = |task| press.seen.contains(&at(task));
            press.moves() && task.as_ref().is_some_and(seen)
        }
        // a key that edits the words, and a change to the tokens before a
        // word that would make it one
        (Some(task), Kind::Unwritten(Unwritten::StampByText)) => {
            let line = line(task);
            press.edits_words()
                && line.tokens().any(|t| stamp_like(line.head(), t.text))
        }
        // what the keys take off (claim, `dep:`, done tags) are tags
        (Some(task), Kind::Emptied) => {
            line(task).tokens().all(|t| t.kind == Token::Tag)
        }
        (None, Kind::Over(over)) => over_held(*over, press),
        (None, Kind::Closed(name, shut)) => {
            closed_now(press, now).as_ref() == Some(name)
                && shut_held(*shut, press)
        }
        (None, Kind::NoTask(typed)) => match typed.strip_prefix("id:") {
            Some(id) => holders(files[1], id.as_bytes()).is_empty(),
            None => typed.parse().is_ok_and(|n| !now.contains_key(&n)),
        },
        (None, Kind::Unkept(task, bad, why)) => {
            unkept_held(&line(task), bad, *why)
        }
        (_, Kind::Unmade) => {
            panic!("no check holds {c:?}: {}", press.name)
        }
        _ => return None,
    })
}

/// [`Press::closed`], by the rows left where the key let go of the sticky
/// tasks, its own among them or not.
fn closed_now(press: &Press<'_>, now: &Rows) -> Option<Shown> {
    let closed = press.closed.clone()?;
    let stays = now.len() == press.was.len();
    let (&[at], Shown::Row(_), false) = (press.over, &closed, stays) else {
        return Some(closed);
    };
    let row = now.iter().find(|(_, shown)| **shown == at);
    let line = Line::parse(line_at(press.listed, at).unwrap_or_default());
    let words = || Shown::Words(words_of(&line));
    Some(row.map_or_else(words, |(row, _)| Shown::Row(*row)))
}

/// Whether the one line the rule of a refused key read (of the files the
/// list read) is as `said` says: done in todo.txt, or of done.txt, and then
/// with no `id:` or with one lsty may not write.
pub(super) fn shut_held(said: Shut, press: &Press<'_>) -> bool {
    let &[at] = press.over else {
        return false;
    };
    let line = Line::parse(line_at(press.listed, at).unwrap_or_default());
    (at.0 == 1) == (said != Shut::Done)
        && match said {
            Shut::Done => line.is_done(),
            Shut::Archived => true,
            Shut::NoId => line.tags().id.is_none(),
            Shut::IdFindsNone => {
                line.tags().id.is_some_and(|id| Id::new(id).is_none())
            }
        }
}

/// Whether `line` holds each value `bad` a note says was not kept, as `why`
/// says: each a `due:` or `t:` with no date, or (`Valid`) that or a `rec:`
/// with no recurrence, and then one at least. A day lsty reads is written
/// as its date, so a value the line holds as typed is no date when it is no
/// `YYYY-MM-DD`: the files cannot tell a day it would read from one it
/// would not.
fn unkept_held(line: &Line, bad: &[Vec<u8>], why: Unkept) -> bool {
    let tokens: Option<Vec<_>> = (bad.iter())
        .map(|b| line.tokens().find(|t| t.text == b.as_slice()))
        .collect();
    let rec = |t: &TokenView<'_>| {
        t.is_tag(b"rec") && Line::parse(t.text).tags().rec.is_none()
    };
    let date = |t: &TokenView<'_>| {
        let tags = Line::parse(t.text);
        let tags = tags.tags();
        let (due, at) = (t.is_tag(b"due"), t.is_tag(b"t"));
        due && tags.due.is_none() || at && tags.threshold.is_none()
    };
    tokens.is_some_and(|tokens| {
        tokens.iter().all(|t| rec(t) || date(t))
            && tokens.iter().any(rec) == (why == Unkept::Valid)
    })
}

/// Whether the word `word` reads as a stamp right after `head`, the stamps
/// of its line: `x`, a date or a priority.
fn stamp_like(head: &[u8], word: &[u8]) -> bool {
    let head = Line::parse([head, word, b" z"].concat());
    head.tokens().next().map(|h| h.text) == Some(b"z")
}

/// Whether the lines the rule of a refused key read (`over`, of the files
/// the list read), of which there is one or more, are as `said` says: one
/// of them, or each.
fn over_held(said: Over, press: &Press<'_>) -> bool {
    let mut over = press.over.iter().map(|&at| {
        let line = line_at(press.listed, at).unwrap_or_default();
        (Line::parse(line), at.0 == 1)
    });
    let done = |(l, archived): &(Line, bool)| l.is_done() || *archived;
    let today = press.today.to_string();
    let due = |l: &Line| l.tags().due == Some(today.as_str());
    let links = |l: &Line| l.tokens().any(|t| link_in(&t).is_some());
    let held = match said {
        Over::SomeDone => over.any(|(l, archived)| l.is_done() && !archived),
        Over::SomeArchived => over.any(|(_, archived)| archived),
        Over::AllDone => over.all(|o| done(&o)),
        Over::DueToday => over.all(|o| due(&o.0) || done(&o)),
        Over::NoLink => !over.any(|(l, _)| links(&l)),
    };
    held && !press.over.is_empty()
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
    match echo {
        Echo::Done { state, text, .. } => {
            done_held((*state, text), [line, was], undo)
        }
        _ if undo => true,
        Echo::Underway(on, by) => {
            let by = by.as_deref().map(str::as_bytes);
            let underway = |l: &Line| {
                (in_state(Pass::Underway, l, done_file, ""), l.tags().owner)
                    == (*on, by)
            };
            kept(&underway, false)
        }
        Echo::Passed { why, due } => {
            let due = passed_due(*why, due.as_deref());
            due.is_some_and(|d| {
                kept(&|l| in_state(*why, l, done_file, d), true)
            })
        }
        Echo::Tag { tag, has, already } => {
            tag.held(*has, *already, [line, was])
        }
        Echo::First(firsts) => firsts.iter().all(|f| {
            let mut keyed = line.tokens().filter(|t| t.is_tag(&f.tag.key));
            keyed.next().is_some_and(|t| t.text == f.tag.text)
                && keyed.any(|t| f.was.as_ref().is_none_or(|w| t.text == *w))
        }),
        Echo::Deprioritized { already } => {
            kept(&|l| l.priority().is_none(), *already)
        }
        Echo::NoDue { already } => kept(&|l| l.tags().due.is_none(), *already),
        Echo::Prioritized(from, to) => {
            line.priority() == Some(*to) && was.priority() == *from
        }
    }
}

/// How many of the lines `own` of the clipboard a paste moves ([`moves`]):
/// of those a refused undo or redo put there, any that may be of either file.
fn moved_by(
    files: &Files,
    own: Option<&[u8]>,
    clip: &Clip,
) -> std::ops::RangeInclusive<usize> {
    if !clip.dropped {
        let n = moves(files, own, &clip.had);
        return n..=n;
    }
    let all = |n| vec![n; own.map_or(0, <[u8]>::len)];
    moves(files, own, &all(0))..=moves(files, own, &all(usize::MAX))
}

/// Each count a message says is the number it counts. A yank counts the
/// lines it put on the clipboard (`board`); a paste the lines it added, one
/// a task; of those the lines of what the list last copied whose task the
/// files did not hold, against the todo file it was copied from (`clip`,
/// [`moves`]); and when the clipboard holds another
/// program's text, not what the list last copied, the lines it joined into
/// one task when more than one ([`joined_from`]). An undo or a redo says
/// again what its key moved and joined, whatever the clipboard holds since.
/// For a key that is no undo or redo (those say again what their key said),
/// see [`tasks_held`].
pub(super) fn counts_held(press: &Press<'_>, board: &Board, clip: &Clip) {
    let files = press.files;
    let undo = press.aim == Some(Action::Undo);
    let lines = |f: &Files| f.iter().map(|t| non_empty(t)).sum::<usize>();
    let [then, now] = [undo, !undo].map(|f| lines(files[usize::from(f)]));
    let text = board.read().unwrap_or_default();
    let from = joined_from(&text);
    let foreign = board.written().last() != Some(&text);
    let joins = if foreign && from > 1 { from } else { 0 };
    for (c, n, count) in counts(press) {
        let held = match count {
            Count::Yanked => n == non_empty(&text),
            Count::Pasted { moved, joined } => {
                let own = (!foreign).then_some(text.as_slice());
                now == then + n
                    && (press.history()
                        || *joined == joins
                            && moved_by(files[0], own, clip).contains(moved))
            }
            Count::Did(_)
            | Count::Changed(_)
            | Count::Moved
            | Count::Passed(_) => true,
        };
        assert!(held, "the count {c:?} is wrong: {}", press.name);
    }
    if !press.history() {
        tasks_held(press, files);
    }
}

/// How many seen tasks the prompt counts unchanged and changed: those that
/// kept their text where the key moved their line to, or as a copy done.txt
/// gained (`summarize`), less those passed over, which keep theirs too, and
/// the rest; a spot with no line is of no task, changed.
fn changed(press: &Press<'_>, files: [&Files; 2]) -> [usize; 2] {
    let now = |&(f, l): &Spot| match press.moved.get(f).and_then(|m| m.get(l))
    {
        Some(to) => to.and_then(|to| line_at(files[1], (f, to))),
        None => line_at(files[1], (f, l)),
    };
    let copies = |f: &Files, line| twins(&f[1], |l| Some(l) == line);
    let done = |was| copies(files[1], was) > copies(files[0], was);
    let kept = (press.seen.iter()).filter(|at| {
        let was = line_at(files[0], **at);
        was.is_some() && (was == now(at) || done(was))
    });
    let passed = counts(press).filter(|c| matches!(c.2, Count::Passed(_)));
    let [kept, all] = [kept.count(), press.seen.len()];
    [kept.saturating_sub(passed.map(|c| c.1).sum()), all - kept]
}

/// A key counts the lines it acted on: each count of what it did is of a
/// line it changed into the state its command (`press.runs`) leaves (or left
/// empty, archived to done.txt in that state), from another; each count of
/// tasks it passed over is of a reason its command gives ([`PASSES`]), and
/// of a line it left as it was in that state; a prompt's counts of the
/// lines it changed or left unchanged are exact, each line read where the
/// key moved it (`prompt.rs` `summarize`: a task that kept its text moved,
/// and changed nothing), the lines it passed over in neither; a move that
/// wrote counts every line it acted on, twins alike, as the rows tell them
/// and never the text. All its counts of tasks together are at most those
/// lines, and with the tasks it names one by one cover them all, a copy a move
/// went over and its task as one (a name can also be a note on a counted
/// task).
fn tasks_held(press: &Press<'_>, files: [&Files; 2]) {
    let (today, runs) = (press.today.to_string(), press.runs);
    let mut lines = seen_lines(press);
    // a copy that is the task of another seen line is no task more
    let there = |at: &&Spot| line_at(files[0], **at).is_some();
    let copies = press.seen.iter().filter(there).count() - lines.len();
    drop_unarchived(&mut lines, press, runs);
    let changed = changed(press, files);
    let mut tasks = 0;
    for (c, n, count) in counts(press) {
        let held = match count {
            Count::Did(_) | Count::Passed(_) => {
                in_count(count, runs, &lines, &today) == Some(n)
            }
            Count::Changed(c) => n == changed[usize::from(*c)],
            Count::Moved => n == press.seen.len() && moved(files),
            Count::Pasted { .. } | Count::Yanked => true,
        };
        tasks += if count.of_tasks() { n } else { 0 };
        assert!(held, "the count {c:?} is wrong: {}", press.name);
    }
    let clauses = press.said.clauses.iter();
    let names: Vec<_> = clauses.filter_map(|c| c.name.as_ref()).collect();
    let first = |(i, n): &(usize, &&Name)| !names[..*i].contains(n);
    let apart = names.iter().enumerate().filter(first).count();
    let seen = press.seen.len() - copies;
    let all = tasks == 0 || (tasks <= seen && seen <= tasks + apart);
    assert!(all, "{tasks} tasks counted: {}", press.name);
}

/// What each step of the undo and redo stacks counted when its key ran,
/// checked then, which an undo or a redo of it says again, and the files
/// before that key, which it gives back while it is held to them; and the
/// files the last key followed left.
#[derive(Default)]
pub(super) struct Steps([Vec<Step>; 2], Option<Files>);

/// What a step counted, the files it gives back and those it left, and
/// whether it is held to give them back whole ([`Steps::push`]).
type Step = (Counted, [Files; 2], bool);

/// A clause as an undo or a redo says it again: what it says past the
/// tasks it names ([`Kind::key`]), the words of the task it names, if it
/// names one, and of each task it links: the `id:` of each a `dep:` was
/// given or taken for or a stop waits for, where it found that task alone,
/// that a retold clause finds again ([`refind`]); and the line of the task
/// (of a stop's note, the stopped line) in the files its key left, until
/// [`refound()`] follows it or a retold note drops it. The tasks it links
/// are in the order of their lines, those of them no row shows apart too
/// (`hidden`; not of a stop, which `waits_on` reads), in the order said.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Head {
    kind: Kind,
    role: Role,
    task: Option<Vec<u8>>,
    at: Option<Spot>,
    linked: Vec<Vec<u8>>,
    hidden: Vec<Vec<u8>>,
}

/// What a message counts: what a key did by count, and each other count
/// as said: what a paste wrote, tasks a prompt changed or moved, tasks
/// passed over; with the tasks it names by their lines, each once
/// (`lines`, see [`lines_named`]), the state it says each task it counts
/// or names is left in (`left`), and each clause it says, but a count
/// ([`Head`]), apart from its notes ([`leads`]); and, of a step, the
/// files its key left (`files`).
#[derive(Debug, Default)]
struct Counted {
    files: Files,
    wrote: Vec<(usize, Count)>,
    tasks: usize,
    lines: usize,
    left: Vec<Option<Pass>>,
    heads: [Vec<Head>; 2],
}

impl Counted {
    fn of(said: &Message, heads: [Vec<Head>; 2]) -> Self {
        let mut counted = Self {
            lines: lines_named(said),
            heads,
            ..Self::default()
        };
        for c in &said.clauses {
            if c.name.is_some() && !c.noted() {
                counted.left.push(c.kind.left());
            }
            let Kind::Count(n, count) = &c.kind else {
                continue;
            };
            if let Count::Did(command) = count {
                counted.tasks += n;
                counted.left.extend(repeat_n(left_by(*command), *n));
            } else {
                counted.wrote.push((*n, count.clone()));
            }
        }
        counted
    }

    /// What a step keeps of what its key counted: each task's line and its
    /// notes, never a count of tasks passed nor a note of the role
    /// [`Role::Note`], one of a task passed over too (`said_again` in
    /// actions.rs), but in a step of notes alone: a put back, which says
    /// its notice as its line (`put_back` in history.rs).
    fn kept(mut self) -> Self {
        let lines = !self.wrote.is_empty()
            || self.heads[0].iter().any(|h| h.role != Role::Note);
        self.wrote.retain(|(_, c)| !matches!(c, Count::Passed(_)));
        self.heads[0].retain(|h| !lines || h.role != Role::Note);
        self
    }

    /// Whether, when the key counted what it did, this leaves its tasks in
    /// the states the key did, each as many times: a clause of this that
    /// says none (`None`) matches nothing.
    fn leaves(&self, step: &Self) -> bool {
        let (mut said, mut key) = (self.left.clone(), step.left.clone());
        key.retain(Option::is_some);
        said.sort_unstable();
        key.sort_unstable();
        step.tasks == 0 || said == key
    }

    /// Whether an undo or a redo that said this says the key of `step`
    /// again, each part as the key said it ([`Kind::key`] turns an undo's):
    /// each count; each clause, in order, but when the key counted what it
    /// did, the tasks it names by their lines, which count as many and say
    /// each task left in the state the key's count did; and its notes
    /// ([`Self::notes_retell`]).
    fn retells(&self, step: &Self, press: &Press<'_>) -> bool {
        let (redo, files) = (press.aim == Some(Action::Redo), press.files);
        let counted = step.tasks > 0;
        let lines = usize::from(counted) * self.lines;
        let tasks = self.tasks + lines == step.tasks;
        let left = self.leaves(step);
        let unnamed = |h: &Head| !counted || h.task.is_none();
        let found = |h: &Head| found_after(h, files[1]);
        // the files the step's key left are those an undo of it finds and a
        // redo leaves, but for what another writer changed since
        let after = |(file, at): Spot| {
            let [old, new] = [&step.files, files[usize::from(redo)]]
                .map(|f| self::lines(&f[file]));
            let at = (file, lineid::follow(&old, &new, at)?);
            if redo { Some(at) } else { press.forth(at) }
        };
        let said = refound(&self.heads[0], press, Some).into_iter();
        let key = refound(&step.heads[0], press, after).into_iter();
        let said =
            say(said.filter(unnamed), key.filter(found).filter(unnamed));
        let notes = self.notes_retell(step, redo.then_some(lines), files[1]);
        self.wrote == step.wrote && tasks && left && said && notes
    }

    /// Whether the notes of an undo or a redo (with the tasks it names by
    /// their lines when `step` counted, `named`) say those of `step` again:
    /// a redo's are the step's, but that of a counted key it may say where
    /// it archived each task it names by its line, which the count did not;
    /// an undo says none but of claims, which [`heads_of`] leaves out. Whose
    /// claim a reopened task is back to is its own, said as the files hold
    /// it after (`claims_held`), never the step's again. A stop is said
    /// again whatever its ids find in the files it `wrote`, naming what its
    /// line as the step left it waits for there ([`blocking`]), never the
    /// step's names.
    fn notes_retell(
        &self,
        step: &Self,
        named: Option<usize>,
        wrote: &Files,
    ) -> bool {
        let claimed = |h: &&Head| matches!(h.kind, Kind::Back(_));
        let Some(lines) = named else {
            return self.heads[1].is_empty();
        };
        let notes = self.heads[1].iter().filter(|h| !claimed(h));
        let archived = |h: &&Head| {
            step.tasks > 0 && matches!(h.kind, Kind::Names(Of::ArchivedTo, _))
        };
        let (wheres, told): (Vec<_>, Vec<_>) = notes.partition(archived);
        let key = step.heads[1].iter().filter(|h| !claimed(h));
        let key = key.filter(|h| found_after(h, wrote));
        let again = |h: &Head| {
            let mut h = Head {
                at: None,
                ..h.clone()
            };
            refind(&mut h, wrote);
            h
        };
        let open = |h: &Head| {
            let mut h = h.clone();
            blocking(&mut h, (&step.files, wrote));
            again(&h)
        };
        say(told.into_iter().map(again), key.map(open))
            && wheres.len() <= lines
    }
}

/// The tasks an undo or a redo names by their lines, each once: a key that
/// counted tasks may name each again by its own line (a count of one comes
/// back as a name), but not by a note ([`Clause::noted`]).
fn lines_named(said: &Message) -> usize {
    let lines = said.clauses.iter().filter(|c| !c.noted());
    let mut names: Vec<&Name> = Vec::new();
    for name in lines.filter_map(|c| c.name.as_ref()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.len()
}

/// The clauses `press` says ([`Head`]), as an undo or a redo says them
/// again: the first task of a clause, by its words in the list its row is
/// of (one no row shows, by its line of the files before the key or after
/// it; an edit's, by its line before the edit), and the tasks it links or
/// unblocked or relinked, by their words now; apart, its notes, which an
/// undo drops, and a claim note may name after its task is gone
/// (`claims_held` and `history_named` read the task, `waits_on` the one a
/// stop waits for). The row a task moved or was reopened to names none:
/// the task itself; nor does a task it left as it was, which a step does
/// not keep (`said_again` in actions.rs). A move finished names its task by
/// its id, which another writer's lines above it do not change.
pub(super) fn heads(press: &Press<'_>, now: &Rows) -> [Vec<Head>; 2] {
    let undo = press.aim == Some(Action::Undo);
    let words = |n: &Name, of: Option<&Clause>, by_id: bool| {
        let at = of.map_or(At::After, |c| own(&c.kind, undo));
        // a finished move names its line now (`name_finished`), a row's
        // too, by its id
        let (files, at) = if of.and_then(|c| c.kind.finished()).is_some() {
            (press.files[1], n.line().unwrap_or_default())
        } else {
            press.spot(n, at, now)
        };
        // an edit's task by its line as the edit found it, which an undo
        // puts back
        let edited = of.is_some_and(|c| matches!(c.kind, Kind::Edited(_)));
        let line = if edited && !undo {
            let was = press.back(at);
            was.and_then(|was| line_at(press.files[0], was))
        } else {
            line_at(files, at)
        };
        let line = Line::parse(line.unwrap_or_default());
        // a task linked by an id others share was named by its line alone,
        // which no id finds again; a move finished keeps its id
        let alone = |id: &&[u8]| of.is_some() || holders(files, id).len() == 1;
        let id = line.tags().id.filter(|_| by_id).filter(alone);
        let words = id.map_or_else(|| line.text(), |id| [b"id:", id].concat());
        (words, at)
    };
    heads_of(&press.said, undo, words)
}

/// Whether the clause `c` is a note on the line `lead`, the last one before
/// it (`said_again` in actions.rs): a clause an undo drops and a redo says
/// again ([`Role::Redone`]) after a line, a move finished only on its id
/// (from `words`). A stop is one with no line before it too: a redo may say
/// the line that stopped it no more. Any other is a line, the first of its
/// task.
fn leads<'a>(
    c: &'a Clause,
    lead: &mut Option<&'a Clause>,
    mut words: impl FnMut(&Name, Option<&Clause>, bool) -> (Vec<u8>, Spot),
) -> bool {
    let mut id = |c: &Clause| {
        let n = c.kind.finished().or(c.name.as_ref()).filter(|_| kept(c));
        let (w, _) = words(n?, Some(c), true);
        Some(w.strip_prefix(b"id:").map(<[u8]>::to_vec).unwrap_or(w))
    };
    let on = |l: &'a Clause| {
        c.kind.finished().is_none() || id(l).is_none_or(|of| id(c) == Some(of))
    };
    let stop = matches!(c.kind, Kind::Waits(_, Link::Stopped(_)));
    let note = c.role == Role::Redone && lead.map_or(stop, on);
    if !note {
        *lead = Some(c);
    }
    note
}

/// Whether a clause is a head: what an undo or a redo says again and what
/// it must not, never a count, which `wrote` checks, nor what an undo or a
/// redo says as its own write finds it.
fn kept(c: &Clause) -> bool {
    c.role != Role::Renewed && !matches!(c.kind, Kind::Count(..))
}

/// The clauses of `said`, an undo's (`undo`) or not, as [`heads`] keeps
/// them, the words and the line of each task from `words`, given the
/// clause whose first task it is, if it is one.
pub(super) fn heads_of(
    said: &Message,
    undo: bool,
    mut words: impl FnMut(&Name, Option<&Clause>, bool) -> (Vec<u8>, Spot),
) -> [Vec<Head>; 2] {
    let mut heads = [Vec::new(), Vec::new()];
    let mut lead = None;
    for c in &said.clauses {
        // a claim is said as the files hold it on each side
        // (`claims_told`), never as a step said it, wherever its task is
        if matches!(c.kind, Kind::Claim { .. } | Kind::Yours) {
            continue;
        }
        let note = leads(c, &mut lead, &mut words);
        if !kept(c) {
            continue;
        }
        // a note names a task its step names already, maybe gone since; a
        // move finished names its own, which an undo or a redo names where
        // it is then
        let name = c.name.as_ref().filter(|_| !note);
        let finished = c.kind.finished();
        let task = finished
            .or(name)
            .map(|n| words(n, Some(c), finished.is_some()));
        let (task, mut at) = task.unzip();
        // a stop, always a note, keeps its own line, whose `dep:`s say what
        // it waits for
        if matches!(c.kind, Kind::Waits(_, Link::Stopped(_))) {
            at = c.name.as_ref().map(|n| words(n, Some(c), false).1);
        }
        let by_id = matches!(c.kind, Kind::Waits(..));
        let linked = c.kind.linked().iter();
        let linked = linked.map(|n| (n.row(), words(n, None, by_id)));
        let mut linked: Vec<_> = linked.collect();
        let no_row = linked.iter().filter(|(row, _)| !by_id && row.is_none());
        let hidden = no_row.map(|(_, (words, _))| words.clone()).collect();
        linked.sort_by_key(|(_, (_, at))| *at);
        let linked = linked.into_iter().map(|(_, (words, _))| words).collect();
        let role = c.role;
        heads[usize::from(note)].push(Head {
            kind: c.kind.key(undo),
            role,
            task,
            at,
            linked,
            hidden,
        });
    }
    heads
}

/// What a press did to the stacks.
#[derive(Clone, Copy)]
enum Went {
    /// It put a step on the undo stack and emptied the redo stack.
    Put,
    /// An undo or a redo took the step on top of stack `from`, which went
    /// on the other one, or (`dropped`) was refused and went: what its key
    /// did stays in the files, over the steps left beneath it.
    Took { from: usize, dropped: bool },
    /// It left them.
    Left,
}

impl Steps {
    /// Checks the stacks through `press`, which named `heads` (read only
    /// for an undo or a redo that says a step again: one refused may name a
    /// task no file holds), their lengths now `stacks`: a key that put a
    /// step on the undo stack empties the redo stack; an undo or a redo
    /// takes the step on top of its stack and says it again
    /// ([`Counted::retells`]), or leaves it there when refused for an id
    /// now on another line. A step held to the files `before` its key
    /// ([`Steps::push`]), which this key found as the one before it left
    /// them, gives them back byte for byte, or is refused for a loop: it
    /// wrote nothing and staged those very files, in which
    /// [`cycle_in`](super::waits::cycle_in) looks for the loop, as for any
    /// other key.
    pub(super) fn held(
        &self,
        press: &Press<'_>,
        (stacks, files): ([usize; 2], [&Files; 2]),
        heads: impl FnOnce() -> [Vec<Head>; 2],
    ) {
        let [before, wrote] = files;
        let lens = self.0.each_ref().map(Vec::len);
        let from = usize::from(press.aim == Some(Action::Redo));
        let stale = self.1.as_ref().is_some_and(|last| last != before);
        let top = self.0[from].last().filter(|_| press.history());
        let top =
            top.map(|(step, [back, _], kept)| (step, back, *kept && !stale));
        let looped = |c: &Clause| matches!(c.kind, Kind::Cycle(_));
        let refused = before == wrote && press.said.clauses.iter().any(looped);
        assert!(
            top.is_none_or(|(_, back, kept)| {
                !kept || back == wrote || refused && press.staged == Some(back)
            }),
            "not given back: {}",
            press.name
        );
        let back = top.map(|(_, back, _)| back);
        let refused = refused_for(press, back, stacks[from] == lens[from]);
        assert!(refused, "refused for an id: {}", press.name);
        let over = top.filter(|(_, _, kept)| !kept).and(back);
        let unshared = |back| none_made_shared(back, before, wrote);
        let kept = match self.went(press.way(), stacks) {
            Went::Put => [lens[0] + 1, 0],
            Went::Took { from, dropped } => {
                if let Some((step, ..)) = top.filter(|_| !dropped) {
                    let said = Counted::of(&press.said, heads());
                    let held = said.retells(step, press);
                    assert!(held, "{said:?} not of {step:?}: {}", press.name);
                    let linked = over.is_none_or(unshared);
                    assert!(linked, "an id made shared: {}", press.name);
                }
                let mut kept = lens;
                kept[from] -= 1;
                kept[1 - from] += usize::from(!dropped);
                kept
            }
            Went::Left => lens,
        };
        assert_eq!(kept, stacks, "the stacks went otherwise: {}", press.name);
    }

    /// Follows the stacks through `press`, as [`Steps::held`] checks them:
    /// a key that put a step on the undo stack keeps what it counted there
    /// (`heads`, read only then) with the files `before` it; an undo or a
    /// redo moves the step on top of its stack to the other one, which
    /// gives back the files before it. No step is held to its files any more
    /// once a key found them otherwise than the one before it left them, nor
    /// is one beneath a step that was refused and dropped: what that one's
    /// key did stays, so an undo or a redo beneath it gives the files back
    /// but for that. The other stack's steps still give theirs back whole.
    pub(super) fn push(
        &mut self,
        press: &Press<'_>,
        (stacks, [before, wrote]): ([usize; 2], [&Files; 2]),
        heads: impl FnOnce() -> [Vec<Head>; 2],
    ) {
        let went = self.went(press.way(), stacks);
        if self
            .1
            .replace(wrote.clone())
            .is_some_and(|last| last != *before)
        {
            self.0.iter_mut().flatten().for_each(|s| s.2 = false);
        }
        match went {
            Went::Put => {
                let said = Counted::of(&press.said, heads());
                let files = wrote.clone();
                let said = Counted {
                    files,
                    ..said.kept()
                };
                let sides = [before, wrote].map(Files::clone);
                self.0[0].push((said, sides, true));
                self.0[1].clear();
            }
            Went::Took { from, dropped } => {
                let (step, ..) = self.0[from].pop().unwrap_or_default();
                if dropped {
                    self.0[from].iter_mut().for_each(|s| s.2 = false);
                } else {
                    let sides = [before, wrote].map(Files::clone);
                    self.0[1 - from].push((step, sides, true));
                }
            }
            Went::Left => {}
        }
    }

    /// The files the step that the press of `way` was refused for and
    /// dropped would have given back, and those it left, if it did.
    pub(super) fn dropped(
        &self,
        way: Option<Way>,
        stacks: [usize; 2],
    ) -> Option<&[Files; 2]> {
        let Went::Took {
            from,
            dropped: true,
        } = self.went(way, stacks)
        else {
            return None;
        };
        self.0[from].last().map(|(_, sides, _)| sides)
    }

    /// What a press of `way` (none for a key that is no undo or redo) did
    /// to the stacks, their lengths now `stacks`.
    fn went(&self, way: Option<Way>, stacks: [usize; 2]) -> Went {
        let from = usize::from(way == Some(Way::Redo));
        match way {
            None if stacks[0] > self.0[0].len() => Went::Put,
            Some(_) if stacks[from] < self.0[from].len() => {
                let dropped = stacks[1 - from] == self.0[1 - from].len();
                Went::Took { from, dropped }
            }
            _ => Went::Left,
        }
    }

    /// The stack whose last step is the one the press of `way` put, took
    /// or moved, its lengths now `n`: the undo stack for a step put,
    /// the one an undo or a redo moved the step to; none for a press that
    /// left the stacks or whose step was dropped. Gap: no seed tells a
    /// `None` here for a dropped step from the other stack's top, which
    /// the bytes of `moved` also refuse.
    pub(super) fn at(&self, way: Option<Way>, n: [usize; 2]) -> Option<usize> {
        match self.went(way, n) {
            Went::Put => Some(0),
            Went::Took { from, dropped } => (!dropped).then_some(1 - from),
            Went::Left => None,
        }
    }
}

/// Whether an undo or a redo that wrote `wrote` over files another writer
/// changed since its step (`now`) made no id shared the step left on one
/// line at most: each id more lines hold in `wrote` than in `now`, on two
/// or more there, is on two or more in the files the step gives back
/// (`back`). A `dep:` given back is never one.
fn none_made_shared(back: &Files, now: &Files, wrote: &Files) -> bool {
    let lines = wrote.iter().flat_map(|f| f.split(|b| *b == b'\n'));
    let ids: Vec<Line> = lines.map(Line::parse).collect();
    let mut ids = ids.iter().filter_map(|l| l.tags().id);
    ids.all(|id| {
        let n = held(wrote, id);
        n <= held(now, id) || n < 2 || held(back, id) >= 2
    })
}

/// Whether an undo or a redo that wrote nothing and said so was refused
/// as the rule allows: one that says an id is now on other lines gives
/// back files (`back`) where one line held it, as `none_made_shared`
/// counts them; with another line holding it now, that line would share
/// it. Its step then `stays` on its stack.
fn refused_for(press: &Press<'_>, back: Option<&Files>, stays: bool) -> bool {
    let said = press.said.clauses.iter().filter(|_| press.history());
    let mut ids = said.filter_map(|c| {
        let Kind::NowOn(id, _) = &c.kind else {
            return None;
        };
        Some(id.as_bytes())
    });
    ids.all(|id| stays && back.is_some_and(|b| held(b, id) == 1))
}

/// How many lines of the files `f` hold the id `id` as their own.
fn held(f: &Files, id: &[u8]) -> usize {
    let lines = f.iter().flat_map(|f| f.split(|b| *b == b'\n'));
    lines
        .filter(|l| Line::parse(l).tags().id == Some(id))
        .count()
}

/// Whether the line `at` (a file and a line) of `before` is not as it was
/// in `after`: `moved`, the press's map of that pair of files, puts it on
/// no line, or on one with other words; none is a line that was not there.
/// A press that wrote nothing touched none, at a place of a list that has
/// not read the files too.
pub(super) fn touched(
    moved: [&Moved; 2],
    before: &Files,
    after: &Files,
    at: Option<Spot>,
) -> bool {
    let kept = |(file, at): Spot| {
        let to = moved[file].get(at).copied().flatten();
        to.is_some_and(|to| {
            line_at(after, (file, to)) == line_at(before, (file, at))
        })
    };
    before != after && !at.is_some_and(kept)
}

/// How many lines of `file` are `same`.
pub(super) fn twins(file: &[u8], same: impl Fn(&[u8]) -> bool) -> usize {
    file.split(|b| *b == b'\n').filter(|l| same(l)).count()
}

/// Whether a clause of a message holds of the task it names: `already`
/// and `kept` leave its line as it was (`moved` false), and `changed since`
/// names a line another writer changed (`outside`, see
/// [`super::clip::Links::changed_since`]).
pub(super) const fn said_held(said: Said, moved: bool, outside: bool) -> bool {
    match said {
        Said::Already | Said::Kept => !moved,
        Said::Left => outside,
        Said::Changed => true,
    }
}

/// A clause that names a task no row shows, by its line (`line N`) or its
/// id on the clause's own side of the key ([`own`]), says of the line
/// before the key what [`said_held`] reads. Not by its id: the id a clause
/// that says it left its task as it was speaks of (a twin's), which its own
/// check reads.
/// A clause its own arm checks alone ([`checked_alone`]) is not read here.
pub(super) fn said_of_lines(
    press: &Press<'_>,
    (now, before, after): (&Rows, &Files, &Files),
    clip: &Clip,
    body: &Message,
) {
    for c in body.clauses.iter().filter(|c| !checked_alone(&c.kind)) {
        let said = c.kind.said();
        let unshown = |n: &&Name| match n {
            Name::Line(_) | Name::Done(_) => true,
            Name::Id(_) => said != Said::Already,
            Name::Row(_) | Name::Words(_) => false,
        };
        let Some(n) = c.name.as_ref().filter(unshown) else {
            continue;
        };
        let own = own(&c.kind, press.aim == Some(Action::Undo));
        // a clause that names its task before the key says it changed it,
        // which any line holds
        let read = press.back(press.spot(n, own, now).1);
        let outside = clip
            .of(c.of.as_deref())
            .any(|l| read.is_some_and(|at| l.changed_since(at)));
        let moved = touched(press.moved, before, after, read);
        let held = said_held(said, moved, outside);
        assert!(held, "{:?} said {said:?}: {}", c.name, press.name);
    }
}

/// Where each line of the todo file and of the done file `read` is in
/// `wrote`: as its record of the step the press made, undid or redid
/// (`recs`, [`moved`]) pairs them, so the line a key acted on keeps its
/// place, never its twin's, or the copy it wrote over; for a write the list
/// did not record, as [`rows_kept`] says.
///
/// [`moved`]: super::pressed::moved
pub(super) fn rows_moved(
    recs: [Option<&FileRecord>; 2],
    (read, wrote): (&Files, &Files),
) -> Shift {
    [0, 1].map(|f| {
        let kept = || rows_kept((&read[f], &wrote[f]));
        let wrote = |rec: &FileRecord| {
            let to = rec.pre_to_post().into_iter();
            to.map(|to| to.map(Nr::index)).collect()
        };
        recs[f].map_or_else(kept, wrote)
    })
}

/// Where each line of the text `read` of a file is in `wrote`, for a write
/// the list did not record: in place when the number of lines stays, as a
/// line diff pairs them when not.
pub(super) fn rows_kept((read, wrote): (&[u8], &[u8])) -> Vec<Option<usize>> {
    let [read, wrote] = [read, wrote].map(lines);
    if read.len() == wrote.len() {
        (0..read.len()).map(Some).collect()
    } else {
        lineid::remap(&read, &wrote)
    }
}

/// The lines of `text`, without the empty one after a last newline.
pub(super) fn lines(text: &[u8]) -> Vec<&[u8]> {
    let mut lines: Vec<_> = text.split(|b| *b == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// Whether the key wrote the lines of the todo file in another order, each
/// as it was.
fn moved(files: [&Files; 2]) -> bool {
    let [mut was, mut now] =
        files.map(|f| f[0].split(|b| *b == b'\n').collect::<Vec<_>>());
    let wrote = was != now;
    was.sort_unstable();
    now.sort_unstable();
    wrote && was == now
}

/// Drops the lines the key emptied beyond the done lines it wrote in the
/// state its command (`runs`) leaves with their plain words (`text`, which
/// a task of only tags has none of, before the key and after): one pool over
/// all the emptied lines, taken in seen order. The words a message names
/// them by are held against the line before the key ([`done_held`]).
fn drop_unarchived(
    lines: &mut Vec<Seen<'_>>,
    press: &Press<'_>,
    runs: Option<Command>,
) {
    let emptied = |(was, line, _): &Seen<'_>| line.is_empty() && was != line;
    let words: Vec<_> = (lines.iter().filter(|l| emptied(l)))
        .map(|(was, ..)| Line::parse(was).text())
        .collect();
    let state = runs.and_then(left_by);
    let held = |l: &Line, state| {
        words.contains(&l.text()) && in_state(state, l, false, "")
    };
    let mut spare = state.map_or(0, |s| archived(press, |l| held(l, s)));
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
            assert!(c.kind.by() != By::Count, "{c:?}");
            return None;
        };
        Some((c, *n, count))
    })
}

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
    let (state, already) = match *count {
        Count::Did(c) => (left_by(c).filter(|_| c == r), false),
        Count::Passed(why) => {
            let gives =
                PASSES.iter().any(|(p, cs)| *p == why && cs.contains(&r));
            (gives.then_some(why), true)
        }
        Count::Changed(_)
        | Count::Moved
        | Count::Pasted { .. }
        | Count::Yanked => (None, false),
    };
    let state = state?;
    let held = lines.iter().filter(|l| is_in(state, already, l, today));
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

/// Whether `line` (of done.txt when `done_file`) is in the state `is`, as
/// the core reads it: done when marked or of done.txt.
fn is_held(is: Is, line: &Line, done_file: bool) -> bool {
    match is {
        Is::Done => line.is_done() && !done_file,
        Is::Archived => done_file,
    }
}

/// The due a pass `why` is in the state of: the one it says, only for
/// `already due` (core `due.rs` `set_due`), and none said for any other
/// (which no due tag holds, as `already due` needs one).
fn passed_due(why: Pass, due: Option<&str>) -> Option<&str> {
    due.map_or(Some(""), |d| (why == Pass::AlreadyDue).then_some(d))
}

/// Whether `line` is in the state `why` names, as the core reads it:
/// already done (or won't do, with `wontdo:`) when marked, archived when an
/// unmarked line of done.txt (`done_file`); underway when started, unmarked
/// and not of done.txt, and already due when unmarked, not of done.txt and
/// due on `due`.
pub(super) fn in_state(
    why: Pass,
    line: &Line,
    done_file: bool,
    due: &str,
) -> bool {
    let done = line.is_done() || done_file;
    let tags = line.tags();
    match why {
        Pass::AlreadyDone | Pass::AlreadyWontdo => {
            line.is_done() && line.has_wontdo() == (why == Pass::AlreadyWontdo)
        }
        Pass::Archived => done_file && !line.is_done(),
        Pass::Underway => tags.underway && !done,
        Pass::NotUnderway => !tags.underway || done,
        Pass::AlreadyDue => !done && tags.due == Some(due),
    }
}

/// Whether the command `runs` passes over `line` (of done.txt when
/// `done_file`): it is already in a state the command gives ([`PASSES`]).
pub(super) fn passed_over(
    runs: Command,
    line: &Line,
    done_file: bool,
    today: &str,
) -> bool {
    PASSES.iter().any(|&(p, cs)| {
        cs.contains(&runs) && in_state(p, line, done_file, today)
    })
}

/// How many done lines of done.txt that hold `held` the key archived.
pub(super) fn archived(
    press: &Press<'_>,
    held: impl Fn(&Line) -> bool,
) -> usize {
    let lines = press.landed(1).map(|(_, l)| Line::parse(l));
    lines.filter(|l| l.is_done() && held(l)).count()
}

/// The lines of the clipboard `text` a paste joins into one task: one past
/// each line break of it trimmed ([`one_line`]).
fn joined_from(text: &[u8]) -> usize {
    1 + one_line(&lossy(trim(text))).1
}

/// How many lines of what the list last copied (`own`) a paste moves into
/// `files`: those with an `id:` no line of either file holds, of twins the
/// first; of those with none and one text, as many as the todo lines it
/// was copied from (`had`, line by line) exceed those `files` hold, the
/// first: none of a line of the done file, whose `had` is 0.
fn moves(files: &Files, own: Option<&[u8]>, had: &[usize]) -> usize {
    let parsed = |f: &[u8]| lines(f).into_iter().map(Line::parse).collect();
    let [todo, done]: [Vec<_>; 2] = files.each_ref().map(|f| parsed(f));
    let mut taken: Vec<Line> = Vec::new();
    let own: Vec<Line> = parsed(own.unwrap_or_default());
    for (line, had) in own.into_iter().zip(had) {
        let of =
            |f: &[Line]| f.iter().filter(|l| l.raw() == line.raw()).count();
        let held = if let Some(id) = line.tags().id {
            (todo.iter().chain(&done).chain(&taken))
                .any(|l| l.tags().id == Some(id))
        } else {
            of(&taken) >= had.saturating_sub(of(&todo))
        };
        if !held {
            taken.push(line);
        }
    }
    taken.len()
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

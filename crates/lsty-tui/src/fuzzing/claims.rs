//! The notes of a claim a message says, read against the lines the write
//! touched.

use std::{
    cmp::Ordering,
    iter::{Peekable, repeat_n},
    sync::Arc,
};

use lsty_core::{
    clip::Pasteboard,
    errs::{Role, Shown, Source, lossy},
    keys::Action,
    lineid,
    ops::Pass,
    todotxt::{Kind as Token, Line, TokenView, is_claim_key, one_line, trim},
};

use super::{
    At, Files, Press, Rows, Spot, but_deps, but_tags, line_at, line_named,
    line_of, own,
    said::{
        Back, Clause, Count, Echo, Kind, Link, Message, Name, Note, Of,
        PASSES, Said, Via, left_by,
    },
    waits::holders,
    with_id,
};
use crate::{
    history::{History, Way},
    messages::name_of,
    model::Model,
    press::{Command, repeats_over},
    test_util::Board,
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
            owner: tags.owner.map(lossy),
        }
    }

    /// The line `(file, at)` of `files`.
    pub(super) fn at(files: &Files, (file, at): (usize, usize)) -> Self {
        let line = files[file].split(|b| *b == b'\n').nth(at);
        Self::of(line.unwrap_or_default())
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
        let gone = press.aim != Some(Action::Undo)
            && (press.aim == Some(Action::Delete) || deleted)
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
    /// after holds the claim (and, said by an undo or a redo, `retold`, the
    /// line before did not), `was` when the line before did and the line
    /// after does not. `now yours` follows a
    /// `was` exactly when the line after is the person's own start.
    pub(super) fn true_of(
        &self,
        [before, after]: [&Held; 2],
        retold: bool,
    ) -> bool {
        let (was, now) =
            (before.held_by(self.holder), after.held_by(self.holder));
        let said = match self.note {
            Note::Is => now && !(retold && was),
            Note::Was => was && !now,
        };
        let yours = matches!(self.note, Note::Was) && after.yours();
        said && self.yours == yours
    }
}

/// A dependent stopped is its line before without its claim tags, and the
/// clause names the owner of that line. Only a started line is stopped, so
/// its owner is always the one who held it.
pub(super) fn claim_cut(holder: Option<&str>, now: &[u8], was: &[u8]) -> bool {
    let claim =
        |t: &TokenView<'_>| t.kind == Token::Tag && is_claim_key(t.key);
    now.split(|b| *b == b' ').collect::<Vec<_>>() == but_tags(was, claim)
        && Held::of(was).owner.as_deref() == holder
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

/// How a message names the one done task `action` acts on, as the list
/// shows it, over the rows of the [`count`] it runs with: by its place on a
/// row of the todo file, else (archived) by its words.
pub(super) fn closed(model: &Model, action: Option<Action>) -> Option<Shown> {
    let [row] = model.rows_of(count(model, action)) else {
        return None;
    };
    let line = model.snap.line(model.snap.at(row.source, row.nr)?);
    if !line.is_done() {
        return None;
    }
    let lines = (row.source == Source::Todo).then(|| model.lines());
    let place = lines.and_then(|l| l.get(&row.place()).copied());
    Some(place.map_or_else(|| Shown::Words(name_of(line)), Shown::Row))
}

/// Each clause that echoes a line holds of it: an edit, the line as
/// written; an echo, what [`echo_held`] reads; a next occurrence, an open
/// line of its words. The line is the one its task has after the key, or
/// for an undo, which put back the lines before the key it undoes, the one
/// its row stands on after it. A line that left the
/// list is found by its words among the done lines (a line another writer
/// moved is not where the list showed it): one the key archived among
/// those of done.txt after the key, one more than before, a closed task a
/// key refused among those before.
pub(super) fn echoes_held(press: &Press<'_>, now: &Rows) {
    let (files, undo) = (press.files, press.aim == Some(Action::Undo));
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
            // An undo or redo that takes a `dep:` off, on an id that finds no
            // single task, says the waiting line as it leaves it.
            (Some(task), Kind::Edited(line)) => {
                lines(task, usize::from(!undo)).0.contains(&line.as_slice())
            }
            (Some(_), Kind::Echo(Echo::Done { state, text, .. }))
                if c.kind.turned() && !undo =>
            {
                let held = |l: &Line| {
                    lossy(&l.text()) == *text && in_state(*state, l, false, "")
                };
                archived(files, &press.said, held) > 0
            }
            (Some(task), Kind::Echo(echo)) => {
                let (lines, kept) = lines(task, 1);
                let [line, was] = lines.map(Line::parse);
                echo_held(echo, [&line, &was], undo, kept)
            }
            (Some(_), Kind::Series(_, true)) => {
                archived(files, &press.said, |l| c.kind.recurs(l)) > 0
            }
            (Some(task), Kind::NextAdded(_) | Kind::Series(..)) => {
                c.kind.recurs(&Line::parse(lines(task, 1).0[0]))
            }
            (None, Kind::Closed(name)) => press.closed.as_ref() == Some(name),
            (None, Kind::Unselectable) => press.ranged,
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
            kept(&|l| tag.on(l) == *has, *already)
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

/// Each count a message says is the number it counts. A yank counts the
/// lines it put on the clipboard (`board`); a paste the lines it added, one
/// a task, but a task it moved adds one only when it was cut, and when the
/// clipboard holds another program's text, not what the list last copied,
/// the lines it joined into one task when more than one
/// ([`joined_from`]), which an undo or a redo says again whatever the
/// clipboard holds since. For a key that is no undo or redo (those say
/// again what their key said), see [`tasks_held`].
pub(super) fn counts_held(press: &Press<'_>, board: &Board) {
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
                (then + n - moved..=then + n).contains(&now)
                    && (*joined == joins || press.history())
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

/// A key counts the lines it acted on: each count of what it did is of a
/// line it changed into the state its command (`press.runs`) leaves (or left
/// empty, archived to done.txt in that state), from another; each count of
/// tasks it passed over is of a reason its command gives ([`PASSES`]), and
/// of a line it left as it was in that state; a prompt's counts of the
/// lines it changed or left unchanged are exact; a move that wrote counts
/// every line it acted on, twins alike, as the rows tell them and never
/// the text. All its counts of tasks together are at most those lines, and
/// with the tasks it names one by one cover them all (a name can also be a
/// note on a counted task).
fn tasks_held(press: &Press<'_>, files: [&Files; 2]) {
    let (today, runs) = (press.today.to_string(), press.runs);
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
    drop_unarchived(&mut lines, (files, &press.said), runs);
    let changed = [kept, press.seen.len() - kept];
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

/// What each step of the undo and redo stacks counted when its key ran,
/// checked then, which an undo or a redo of it says again, and the files
/// before that key, which it gives back while no other writer changed
/// them since; and the files the last key followed left.
#[derive(Default)]
pub(super) struct Steps([Vec<Step>; 2], Option<Files>);

/// What a step counted, the files it gives back, and whether no other
/// writer changed them since.
type Step = (Counted, Files, bool);

/// A clause as an undo or a redo says it again: what it says past the
/// tasks it names ([`Kind::key`]), the words of the task it names, if it
/// names one, and of each task it links: the `id:` of each a `dep:` was
/// given or taken for, that a retold `dep:` finds again ([`refound`]).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Head {
    kind: Kind,
    role: Role,
    task: Option<Vec<u8>>,
    linked: Vec<Vec<u8>>,
}

/// What a message counts: what a key did by count, and each other count
/// as said: what a paste wrote, tasks a prompt changed or moved, tasks
/// passed over; with the tasks it names by their lines, each once
/// (`lines`, see [`lines_named`]), the state it says each task it counts
/// or names is left in (`left`), and each clause it says, but a count
/// ([`Head`]), apart from its notes ([`leads`]).
#[derive(Debug, Default)]
struct Counted {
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
            if c.name.is_some() && c.role != Role::Redone {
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
    fn retells(&self, step: &Self, redo: bool, files: [&Files; 2]) -> bool {
        let counted = step.tasks > 0;
        let lines = usize::from(counted) * self.lines;
        let tasks = self.tasks + lines == step.tasks;
        let left = self.leaves(step);
        let unnamed = |h: &&Head| !counted || h.task.is_none();
        let found = |h: &&Head| found_after(h, files[1]);
        let [said, key] =
            [self, step].map(|c| refound(&c.heads[0], redo, files));
        let key = key.iter().filter(found).filter(unnamed);
        let said = said.iter().filter(unnamed).eq(key);
        let notes = self.notes_retell(step, redo.then_some(lines), found);
        self.wrote == step.wrote && tasks && left && said && notes
    }

    /// Whether the notes of an undo or a redo (with the tasks it names by
    /// their lines when `step` counted, `named`) say those of `step` again:
    /// a redo's are the step's, but that of a counted key it may say where
    /// it archived each task it names by its line, which the count did not;
    /// of an undo's only `now yours`. A redo's note of a claim, and whose
    /// claim a reopened task is back to, is its own, said as the files hold
    /// it after (`claims_held`), never the step's again.
    fn notes_retell(
        &self,
        step: &Self,
        named: Option<usize>,
        found: impl Fn(&&Head) -> bool,
    ) -> bool {
        let claimed = |h: &&Head| {
            matches!(h.kind, Kind::Claim { .. } | Kind::Yours | Kind::Back(_))
        };
        let Some(lines) = named else {
            return self.heads[1].iter().all(|h| h.kind == Kind::Yours);
        };
        let notes = self.heads[1].iter().filter(|h| !claimed(h));
        let archived = |h: &&Head| {
            step.tasks > 0 && matches!(h.kind, Kind::Names(Of::ArchivedTo, _))
        };
        let (wheres, told): (Vec<_>, Vec<_>) = notes.partition(archived);
        let key = step.heads[1].iter().filter(|h| !claimed(h)).filter(found);
        told.into_iter().eq(key) && wheres.len() <= lines
    }
}

/// Whether `h`, if a move finished, is said again by an undo or a redo that
/// left `files`: while its id finds one task there (`refound` in retell.rs).
fn found_after(h: &Head, files: &Files) -> bool {
    let id = h.task.as_deref().and_then(|t| t.strip_prefix(b"id:"));
    h.kind.finished().is_none()
        || id.is_some_and(|id| holders(files, id).len() == 1)
}

/// The tasks an undo or a redo names by their lines, each once: a key that
/// counted tasks may name each again by its own line (a count of one comes
/// back as a name), but not by a note an undo drops and a redo says again
/// on a task already named or counted ([`Role::Redone`]).
fn lines_named(said: &Message) -> usize {
    let lines = said.clauses.iter().filter(|c| c.role != Role::Redone);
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
pub(super) fn heads(
    press: &Press<'_>,
    now: &Rows,
    [before, after]: [&Files; 2],
) -> [Vec<Head>; 2] {
    let undo = press.aim == Some(Action::Undo);
    let no_rows = Rows::new();
    // A row before the key is one of the list it read; a line, of the file.
    let words = |n: &Name, of: Option<&Clause>, by_id: bool| {
        let at = of.map_or(At::After, |c| own(c, undo));
        let (rows, files) = match (at, n.row()) {
            (At::Before, Some(_)) => (press.was, press.listed),
            (At::Before, None) => (&no_rows, before),
            (At::After | At::Placed, _) => (now, after),
        };
        // a finished move names its line now (`name_finished`), a row's
        // too, by its id; an id it names stays, on no line or on several
        let at = match (of.and_then(|c| c.kind.finished()), n) {
            (Some(_), Name::Id(id)) => {
                return [b"id:", id.as_bytes()].concat();
            }
            (Some(_), _) => n.line().unwrap_or_default(),
            (None, _) => line_named(n, rows, files, press.name),
        };
        // an edit's task by its line as the edit found it, which an undo
        // puts back: the edit keeps its place
        let edited = of.is_some_and(|c| matches!(c.kind, Kind::Edited(_)));
        let files = if edited && !undo { before } else { files };
        let line = Line::parse(line_at(files, at).unwrap_or_default());
        let id = line.tags().id.filter(|_| by_id);
        id.map_or_else(|| line.text(), |id| [b"id:", id].concat())
    };
    heads_of(&press.said, undo, words)
}

/// The clauses `heads` of a step or of its undo or redo (`redo`) from the
/// files `before` it to those it `wrote`, as the undo or redo says them
/// again: a task a `dep:` was given or taken for by its words on the one
/// line its id finds in the files that hold the `dep:`, none when it finds
/// no single line, and a clause left naming none is not said, but one that
/// took its `dep:` off says the waiting line as it leaves it. One that
/// gives the `dep:` back says after it `no task id:b` for each id that
/// finds no line (what it says of an id on several lines no step keeps).
fn refound(heads: &[Head], redo: bool, files: [&Files; 2]) -> Vec<Head> {
    let refind = |h: &Head| {
        let mut kept = h.clone();
        let kept = relinked(&mut kept, redo, files).then_some(kept);
        kept.into_iter().chain(no_tasks(h, redo, files[1]))
    };
    heads.iter().flat_map(refind).collect()
}

/// Whether the clause `h` is said again, with the tasks it names refound
/// (see [`refound`]).
fn relinked(h: &mut Head, redo: bool, [before, wrote]: [&Files; 2]) -> bool {
    let Kind::Waits(_, Link::Waits { waits, had }) = h.kind else {
        return true;
    };
    let files = if waits == redo { wrote } else { before };
    let found = |id: &[u8]| match holders(files, id)[..] {
        [one] => Some(Line::parse(line_at(files, one)?).text()),
        _ => None,
    };
    let linked = std::mem::take(&mut h.linked).into_iter();
    h.linked = linked
        .filter_map(|l| {
            l.strip_prefix(b"id:")
                .map_or_else(|| Some(l.clone()), found)
        })
        .collect();
    if waits == had || !h.linked.is_empty() {
        return true;
    }
    let left = (waits != redo).then(|| waiting(h.task.as_deref(), wrote));
    left.flatten()
        .map(|line| h.kind = Kind::Edited(line))
        .is_some()
}

/// What the clause `h` that gives a `dep:` back says after it, as the
/// files it `wrote` hold its ids: `no task id:b` for each that finds no
/// line.
fn no_tasks(h: &Head, redo: bool, wrote: &Files) -> Vec<Head> {
    let gives = matches!(h.kind, Kind::Waits(_, Link::Waits { waits, had })
        if waits == redo && waits != had);
    let lost = |l: &&Vec<u8>| {
        let id = l.strip_prefix(b"id:");
        gives && id.is_some_and(|id| holders(wrote, id).is_empty())
    };
    let no_task = |id: &Vec<u8>| Head {
        kind: Kind::NoTask(lossy(id)),
        role: Role::Note,
        task: None,
        linked: Vec::new(),
    };
    h.linked.iter().filter(lost).map(no_task).collect()
}

/// The line of `wrote` with the words `task`: the line that stopped
/// waiting.
fn waiting(task: Option<&[u8]>, wrote: &Files) -> Option<Vec<u8>> {
    wrote.iter().find_map(|f| {
        f.split(|b| *b == b'\n')
            .find(|l| Some(Line::parse(*l).text().as_slice()) == task)
            .map(<[u8]>::to_vec)
    })
}

/// Whether the clause `c` is a note on the line `lead`, the last one before
/// it (`said_again` in actions.rs): a clause an undo drops and a redo says
/// again ([`Role::Redone`]) after a line, a claim only on that line's task
/// (where a move went, else the first task it names), a move finished only
/// on its id (from `words`). Any other is a line, the first of its task.
fn leads<'a>(
    c: &'a Clause,
    lead: &mut Option<&'a Clause>,
    mut words: impl FnMut(&Name, Option<&Clause>, bool) -> Vec<u8>,
) -> bool {
    let task = |c: &'a Clause| {
        let moved = if let Kind::Moved(m) = &c.kind {
            m.named()
        } else {
            None
        };
        moved.or(c.name.as_ref())
    };
    let mut id = |c: &Clause| {
        let n = c.kind.finished().or(c.name.as_ref()).filter(|_| kept(c));
        let w = words(n?, Some(c), true);
        Some(w.strip_prefix(b"id:").map(<[u8]>::to_vec).unwrap_or(w))
    };
    let on = |l: &'a Clause| {
        if c.kind.finished().is_some() {
            return id(l).is_none_or(|of| id(c) == Some(of));
        }
        let claim = matches!(c.kind, Kind::Claim { .. });
        !claim || task(l).is_none_or(|of| task(c) == Some(of))
    };
    let note = c.role == Role::Redone && lead.is_some_and(on);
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
/// them, the words of each task from `words`, given the clause whose first
/// task it is, if it is one.
pub(super) fn heads_of(
    said: &Message,
    undo: bool,
    mut words: impl FnMut(&Name, Option<&Clause>, bool) -> Vec<u8>,
) -> [Vec<Head>; 2] {
    let mut heads = [Vec::new(), Vec::new()];
    let mut lead = None;
    for c in &said.clauses {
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
        let by_id = matches!(c.kind, Kind::Waits(_, Link::Waits { .. }));
        let linked = c.kind.linked().iter();
        let linked = linked.map(|n| words(n, None, by_id)).collect();
        let mut kind = c.kind.key(undo);
        if let Kind::Claim { how, .. } = &mut kind
            && !note
        {
            *how = Note::Is; // as the line holds it then: `claims_held`
        }
        let role = c.role;
        heads[usize::from(note)].push(Head {
            kind,
            role,
            task,
            linked,
        });
    }
    heads
}

impl Steps {
    /// Follows the stacks through `press`, which named `heads` (read only
    /// for a press that writes a step or takes one), their lengths now
    /// `stacks`: a key that put a step on the undo stack keeps what it
    /// counted there and empties the redo stack; an undo or a redo
    /// takes the step on top of its stack and says it again
    /// ([`Counted::retells`]), or leaves it there when refused for an id
    /// now on another line. Each step keeps the files `before` the key,
    /// which its undo or redo writes back while no other writer changed
    /// them since: while each key found them as the one before it left them.
    pub(super) fn follow(
        &mut self,
        press: &Press<'_>,
        (stacks, [before, wrote]): ([usize; 2], [&Files; 2]),
        heads: impl FnOnce() -> [Vec<Head>; 2],
    ) {
        let said = || Counted::of(&press.said, heads());
        let from = usize::from(press.aim == Some(Action::Redo));
        if self
            .1
            .replace(wrote.clone())
            .is_some_and(|last| last != *before)
        {
            self.0
                .iter_mut()
                .flatten()
                .for_each(|(_, _, kept)| *kept = false);
        }
        let top = self.0[from].last().filter(|_| press.history());
        assert!(
            top.is_none_or(|(_, back, kept)| !kept || back == wrote),
            "not given back: {}",
            press.name
        );
        let back = top.map(|s| s.1.clone());
        let stays = stacks[from] == self.0[from].len();
        let refused = refused_for(press, back.as_ref(), stays);
        assert!(refused, "refused for an id: {}", press.name);
        let over = top.filter(|(_, _, kept)| !kept).and_then(|_| back.clone());
        if !press.history() && stacks[0] > self.0[0].len() {
            self.0[0].push((said().kept(), before.clone(), true));
            self.0[1].clear();
        } else if press.history() && stacks[from] < self.0[from].len() {
            let said = said();
            let step = self.take(from, stacks, before);
            let files = [before, wrote];
            let held = step.is_none_or(|s| said.retells(s, from == 1, files));
            assert!(held, "{said:?} not of {step:?}: {}", press.name);
            let linked = over
                .filter(|_| step.is_some())
                .is_none_or(|back| none_made_shared(&back, before, wrote));
            assert!(linked, "an id made shared: {}", press.name);
        }
        let kept = self.0.each_ref().map(Vec::len);
        assert_eq!(kept, stacks, "the stacks went otherwise: {}", press.name);
    }

    /// Takes the step on top of stack `from` and puts it on the other one,
    /// which gives back the files `before` it; drops it when the stacks say
    /// the undo or redo was refused as its lines changed.
    fn take(
        &mut self,
        from: usize,
        stacks: [usize; 2],
        before: &Files,
    ) -> Option<&Counted> {
        let to = 1 - from;
        let (step, ..) = self.0[from].pop().unwrap_or_default();
        if stacks[to] == self.0[to].len() {
            return None;
        }
        self.0[to].push((step, before.clone(), true));
        self.0[to].last().map(|(step, ..)| step)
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

/// Whether the line `at` (a file and a line) is not as it was: another text
/// there, or a twin of it added or taken out elsewhere.
pub(super) fn touched(
    before: &Files,
    after: &Files,
    (file, at): (usize, usize),
) -> bool {
    let line = |text: &Files| {
        let this = line_at(text, (file, at));
        let twins = twins(&text[file], |l| Some(l) == this);
        (this.map(<[u8]>::to_vec), twins)
    };
    line(before) != line(after)
}

/// How many lines of `file` are `same`.
fn twins(file: &[u8], same: impl Fn(&[u8]) -> bool) -> usize {
    file.split(|b| *b == b'\n').filter(|l| same(l)).count()
}

/// Whether a clause of a message holds of the task it names: `already`
/// leaves its line as it was (`moved` false), and `changed since` names a
/// line another writer changed (`outside`, see [`Links::changed_since`]).
pub(super) const fn said_held(said: Said, moved: bool, outside: bool) -> bool {
    match said {
        Said::Already => !moved,
        Said::Left => outside,
        Said::Changed => true,
    }
}

/// A clause that names a task no row shows, by its line as it stands now
/// (`line N`), says of it what [`said_held`] reads.
pub(super) fn said_of_lines(
    press: &Press<'_>,
    (before, after): (&Files, &Files),
    clip: &Clip,
    body: &Message,
) {
    for c in &body.clauses {
        let Some(at) = c.name.as_ref().and_then(Name::line) else {
            continue;
        };
        let read = press.back(at);
        let outside = clip
            .of(c.of.as_deref())
            .any(|l| read.is_some_and(|at| l.changed_since(at)));
        let said = c.kind.said();
        let held = said_held(said, touched(before, after, at), outside);
        assert!(held, "{:?} said {said:?}: {}", c.name, press.name);
    }
}

/// The dependents the lines of the clipboard hold, as the list keeps them:
/// how many times the clipboard was written, and the lines that hold some.
#[derive(Clone, Default)]
pub(super) struct Clip {
    copies: usize,
    links: Vec<Links>,
}

impl Clip {
    /// Follows the dependents over a write behind the list, to `read`
    /// ([`Links::behind`]).
    pub(super) fn behind(&mut self, read: &Files) {
        for links in &mut self.links {
            links.behind(read);
        }
    }

    /// The lines of the clipboard whose id is `id`: the one whose
    /// dependent a message says was not restored.
    pub(super) fn of(&self, id: Option<&str>) -> impl Iterator<Item = &Links> {
        let id = id.map(str::as_bytes);
        self.links
            .iter()
            .filter(move |l| Some(l.id.as_slice()) == id)
    }
}

/// A line of the clipboard, its id, each dependent the write that unlinked
/// it left, since; the lengths of the undo and redo stacks and the files
/// the last key left.
#[derive(Clone)]
pub(super) struct Links {
    line: Vec<u8>,
    id: Vec<u8>,
    since: Vec<Since>,
    stacks: [usize; 2],
    seen: Files,
}

/// Where each line of a todo file is after a write, if it is anywhere.
pub(super) type Moved = [Option<usize>];

/// A dependent's row of the todo file, none once gone, and its line.
type Stood = (Option<usize>, Vec<u8>);

/// A dependent since the write that unlinked it: its line as that write
/// left it; its row of the todo file (none once gone) and its line at each
/// depth of the undo stack, as the list's own keys moved and changed it,
/// which an undo or a redo gives back; and whether a write behind the list
/// moved it, which the list never writes on again.
#[derive(Clone)]
struct Since {
    left: Vec<u8>,
    at: Vec<Stood>,
    lost: bool,
}

impl Links {
    /// Whether the line `at`, of the files the list last read, is a
    /// dependent not as the write that unlinked it left it: one the list's
    /// keys changed, or a write behind the list moved or changed.
    pub(super) fn changed_since(&self, at: Spot) -> bool {
        self.since.iter().any(|s| {
            let (row, line) = s.at(self.stacks[0]);
            row.map(|r| (0, r)) == Some(at) && (*line != s.left || s.lost)
        })
    }

    /// Follows the dependents over a write behind the list, from the files
    /// the last key left to `read`: one that puts a dependent's line on
    /// another number of lines moves it, which the list never writes on
    /// again, and its row at each depth as a line diff pairs them; one that
    /// kept the number of lines changed those it changed in place.
    fn behind(&mut self, read: &Files) {
        let moved = rows_kept((&self.seen, read));
        let depth = self.stacks[0];
        for since in &mut self.since {
            let like = |f: &Files| twins(&f[0], |t| t == since.line(depth));
            since.lost |= like(&self.seen) != like(read);
            since.moved(&moved, (&self.seen, read), depth);
        }
        self.seen.clone_from(read);
    }

    /// Follows the dependents over a key that wrote `wrote` over `read`,
    /// putting its lines where `moved` says, and left the undo and redo
    /// stacks `stacks` long: an undo or a redo (`way`) gives each its line
    /// at that depth ([`Since::stepped`]). One the list refused as its
    /// lines changed popped its step and wrote nothing, the stacks shorter
    /// by it (one refused for an id left them as they were): the dependent's
    /// line after the step goes, that of an undo at the depth now, that of
    /// a redo one deeper.
    fn follow(
        &mut self,
        moved: &Moved,
        (read, wrote): (&Files, &Files),
        (stacks, way): ([usize; 2], Option<Way>),
    ) {
        self.behind(read);
        let refused =
            way.is_some() && stacks[0] + stacks[1] < self.stacks.iter().sum();
        let gone = stacks[0] + usize::from(way == Some(Way::Redo));
        let step = [self.stacks[0], stacks[0]];
        for since in &mut self.since {
            if way.is_none() {
                since.grow(moved, (read, wrote), step);
            } else if !refused {
                since.stepped(moved, wrote, step);
            } else if gone < since.at.len() {
                since.at.remove(gone);
            }
        }
        self.stacks = stacks;
        self.seen.clone_from(wrote);
    }
}

impl Since {
    /// Its row and line with the undo stack `depth` deep.
    fn at(&self, depth: usize) -> &Stood {
        &self.at[depth.min(self.at.len() - 1)]
    }

    /// Puts its row at each depth where `moved` says, and gives it, with
    /// the undo stack `depth` deep, the line a write of the second of
    /// `files` over the first changed there.
    fn moved(&mut self, moved: &Moved, files: (&Files, &Files), depth: usize) {
        let now = rewritten(moved, files, self.at(depth).0);
        for (row, _) in &mut self.at {
            *row = row.and_then(|r| at(moved, r));
        }
        let last = self.at.len() - 1;
        if let Some(now) = now {
            self.at[depth.min(last)].1 = now;
        }
    }

    /// Follows the dependent over an undo or a redo that wrote `wrote`, the
    /// undo stack `was` deep and then `now`: it keeps its line at that
    /// depth. Where its row there no longer holds it, the row is where
    /// `moved` puts the one it stood on.
    fn stepped(
        &mut self,
        moved: &Moved,
        wrote: &Files,
        [was, now]: [usize; 2],
    ) {
        let to = self.at(was).0.and_then(|r| at(moved, r));
        let last = self.at.len() - 1;
        let (row, line) = &mut self.at[now.min(last)];
        if row.and_then(|r| line_at(wrote, (0, r))) != Some(&line[..]) {
            *row = to;
        }
    }

    /// Its line with the undo stack `depth` deep.
    fn line(&self, depth: usize) -> &[u8] {
        &self.at(depth).1
    }

    /// Follows the dependent over a key that wrote the second of `files`
    /// over the first, putting its lines where `moved` says, the undo stack
    /// `was` deep and then `now`: its row goes where `moved` puts it, and
    /// its line is what the key changed it to, whatever row it acted on. A
    /// new step empties the redo stack.
    fn grow(
        &mut self,
        moved: &Moved,
        files: (&Files, &Files),
        [was, now]: [usize; 2],
    ) {
        let (row, line) = self.at(was).clone();
        let written = rewritten(moved, files, row);
        let to = row.and_then(|r| at(moved, r));
        let grown = (to, written.unwrap_or_else(|| line.clone()));
        if now > was {
            self.at.resize(now, (row, line));
            self.at.push(grown);
        } else if let Some(l) = self.at.get_mut(now) {
            *l = grown;
        }
    }
}

/// Where each line of the todo file `read` is in `wrote`: as the record of
/// the top step of either stack of `hist` pairs them (the step the key
/// pushed, or the one an undo or a redo moved, which the stack keeps
/// facing the way it went), so the line a key acted on keeps its place,
/// never its twin's; or, for a write the list did not record, as
/// [`rows_kept`] says.
pub(super) fn rows_moved(
    hist: &History,
    (read, wrote): (&Files, &Files),
) -> Vec<Option<usize>> {
    let [r, w] = [read, wrote].map(|f| lines(&f[0]));
    let is = |a: &[Arc<[u8]>], b: &[&[u8]]| {
        a.iter().map(|l| &**l).eq(b.iter().copied())
    };
    let tops = hist.undo.last().into_iter().chain(hist.redo.last());
    let recs = tops.flat_map(|step| &step.rec.files);
    for rec in recs.filter(|r| r.source == Source::Todo) {
        if is(rec.pre(), &r) && is(rec.post(), &w) {
            return rec.pre_to_post();
        }
    }
    rows_kept((read, wrote))
}

/// Where each line of the todo file `read` is in `wrote`, for a write the
/// list did not record: in place when the number of lines stays, as a line
/// diff pairs them when not.
pub(super) fn rows_kept(
    (read, wrote): (&Files, &Files),
) -> Vec<Option<usize>> {
    let [read, wrote] = [read, wrote].map(|f| lines(&f[0]));
    if read.len() == wrote.len() {
        (0..read.len()).map(Some).collect()
    } else {
        lineid::remap(&read, &wrote)
    }
}

/// The row `moved` puts the row `r` on, if any.
fn at(moved: &Moved, r: usize) -> Option<usize> {
    moved.get(r).copied().flatten()
}

/// The line a write from `read` to `wrote` left of the one on `row`, where
/// `moved` puts it, when the write changed it. One it left alone is not
/// taken: an undo before it may have left it wrong.
fn rewritten(
    moved: &Moved,
    (read, wrote): (&Files, &Files),
    row: Option<usize>,
) -> Option<Vec<u8>> {
    let was = line_at(read, (0, row?));
    let now = line_at(wrote, (0, at(moved, row?)?));
    now.filter(|_| now != was).map(<[u8]>::to_vec)
}

/// The lines of `text`, without the empty one after a last newline.
pub(super) fn lines(text: &[u8]) -> Vec<&[u8]> {
    let mut lines: Vec<_> = text.split(|b| *b == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// Takes `line` out of `rest`, when it is there.
fn take(rest: &mut Vec<&[u8]>, line: &[u8]) -> bool {
    let at = rest.iter().position(|l| *l == line);
    at.map(|at| rest.swap_remove(at)).is_some()
}

/// How a write from `a` to `b` moved the line `line` with an id and the
/// `dep:` tags on that id together: `Less` when it took out both, `Greater`
/// when it put back both.
fn linked(a: &Files, b: &Files, line: &[u8], id: &[u8]) -> Option<Ordering> {
    let deps =
        |f: &Files| twins(&f[0], |l| Line::parse(l).tags().deps.contains(&id));
    let way = twins(&b[0], |l| l == line).cmp(&twins(&a[0], |l| l == line));
    (way == deps(b).cmp(&deps(a))).then_some(way)
}

/// The dependents of `id` a write from `before` to `wrote` unlinked: each
/// line that lost its `dep:` on `id` and nothing but `dep:` tags on the row
/// `moved` puts its row on, that row and the line as left.
fn unlinked(
    moved: &Moved,
    (before, wrote): (&Files, &Files),
    id: &[u8],
) -> Vec<(usize, Vec<u8>)> {
    let [b, w] = [before, wrote].map(|f| lines(&f[0]));
    let waits = |l: &[u8]| Line::parse(l).tags().deps.contains(&id);
    let left = |(r, was): (usize, &&[u8])| {
        let row = at(moved, r)?;
        let now = w[row];
        let ours = waits(was) && !waits(now) && but_deps(was) == but_deps(now);
        ours.then(|| (row, now.to_vec()))
    };
    b.iter().enumerate().filter_map(left).collect()
}

/// The dependents the lines of the clipboard (`board`, written `copies`
/// times) hold after a key that wrote `wrote` over `before`, as the list
/// keeps them. A new clipboard, or a paste that wrote (`pasted`), holds
/// none. A write that puts a line of it back with a `dep:` on its id lets
/// go of that line's; one that takes a line out with a `dep:` on its id
/// gives the dependents it unlinked to that line, when it holds none,
/// the undo and redo stacks then `stacks` long, the lines where `moved`
/// put them.
fn clip_after(
    clip: Clip,
    (pasted, stacks, moved): (bool, [usize; 2], &Moved),
    (before, wrote): (&Files, &Files),
    (board, copies): (&[u8], usize),
) -> Clip {
    let mut links = if pasted || clip.copies != copies {
        Vec::new()
    } else {
        clip.links
    };
    let back = |l: &Links| linked(before, wrote, &l.line, &l.id);
    links.retain(|l| back(l) != Some(Ordering::Greater));
    for line in board.split(|b| *b == b'\n') {
        let Some(id) = Line::parse(line).tags().id.map(<[u8]>::to_vec) else {
            continue;
        };
        let out = linked(before, wrote, line, &id) == Some(Ordering::Less);
        let free = links.iter().all(|l| l.line != line);
        let pairs =
            (out && free).then(|| unlinked(moved, (before, wrote), &id));
        if let Some(pairs) = pairs.filter(|p| !p.is_empty()) {
            let since = |(row, left): (usize, Vec<u8>)| Since {
                at: vec![(Some(row), left.clone()); stacks[0] + 1],
                left,
                lost: false,
            };
            links.push(Links {
                line: line.to_vec(),
                id,
                since: pairs.into_iter().map(since).collect(),
                stacks,
                seen: wrote.clone(),
            });
        }
    }
    Clip { copies, links }
}

/// The ids of the dependents a paste over `before` did not put back and
/// its message (`said`) does not say so of: each the lines of the clipboard
/// hold (`clip`) whose row in `before` holds it other than as the write
/// that unlinked it left it needs a clause on its id. No row holds it as it
/// was while the clipboard keeps it: a write that puts its `dep:` back
/// with the line lets go of it, and none puts the `dep:` back alone, as a
/// `dep:` on an id no task has is refused. A line whose id the file holds
/// again is pasted as a new task, which relinks nothing.
fn unrestored<'c>(
    clip: &'c Clip,
    said: &Message,
    before: &Files,
) -> Vec<&'c [u8]> {
    let kept = |l: &Links, s: &Since| {
        let line = s.at(l.stacks[0]).0.and_then(|r| line_at(before, (0, r)));
        line.is_some_and(|line| line == s.left)
    };
    let mut missing: Vec<&[u8]> = (clip.links.iter())
        .filter(|l| {
            let is = |t: &[u8]| Line::parse(t).tags().id == Some(&l.id[..]);
            twins(&before[0], is) == 0
        })
        .flat_map(|l| {
            let lost = l.since.iter().filter(|s| !kept(l, s));
            lost.map(|_| l.id.as_slice())
        })
        .collect();
    for c in &said.clauses {
        if let Kind::Unrestored(id) | Kind::Closes(id) = &c.kind {
            take(&mut missing, id.as_bytes());
        }
    }
    missing
}

/// Checks that a paste says each dependent the clipboard holds that it did
/// not put back, and follows what the clipboard holds over the key, which
/// left the undo and redo stacks `stacks` long and its lines where
/// `press.moved` says.
pub(super) fn clip_held(
    mut clip: Clip,
    press: &Press<'_>,
    (before, wrote): (&Files, &Files),
    (board, stacks): (&Board, [usize; 2]),
) -> Clip {
    let paste = [Action::PasteBelow, Action::PasteAbove];
    let pasted =
        press.aim.is_some_and(|a| paste.contains(&a)) && wrote != before;
    let missing = unrestored(&clip, &press.said, before);
    assert!(
        !pasted || missing.is_empty(),
        "not restored: {}",
        press.name
    );
    for links in &mut clip.links {
        links.follow(press.moved, (before, wrote), (stacks, press.way()));
    }
    let text = board.read().unwrap_or_default();
    let board = (&text[..], board.copies());
    clip_after(clip, (pasted, stacks, press.moved), (before, wrote), board)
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
/// state its command (`runs`) leaves with their words: one pool over all
/// the emptied lines, taken in seen order.
fn drop_unarchived(
    lines: &mut Vec<Seen<'_>>,
    (files, said): ([&Files; 2], &Message),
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
    let mut spare = state.map_or(0, |s| archived(files, said, |l| held(l, s)));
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

/// Whether `line` is in the state `why` names, as the core reads it:
/// already done (or won't do, with `wontdo:`) when marked, archived when an
/// unmarked line of done.txt (`done_file`); underway when started, unmarked
/// and not of done.txt, and already due when unmarked, not of done.txt and
/// due on `due`.
fn in_state(why: Pass, line: &Line, done_file: bool, due: &str) -> bool {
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

/// The done lines of `files`.
fn done_lines(files: &[Vec<u8>]) -> impl Iterator<Item = Line> {
    let lines = files.iter().flat_map(|f| f.split(|b| *b == b'\n'));
    lines.map(Line::parse).filter(Line::is_done)
}

/// How many done lines of done.txt that hold `held` the key archived: those
/// more after it than before, and each copy an interrupted move left that
/// finishing it (as `said` tells) wrote over.
fn archived(
    files: [&Files; 2],
    said: &Message,
    held: impl Fn(&Line) -> bool,
) -> usize {
    let [then, now] = files;
    let ids = said.finished(now);
    let finished = |l: &Line| {
        let id = l.tags().id.map(lossy);
        ids.iter().any(|f| Some(f) == id.as_ref())
    };
    let count = |f: &Files, over: bool| {
        let lines = done_lines(&f[1..]);
        lines.filter(|l| held(l) && finished(l) == over).count()
    };
    count(now, false).saturating_sub(count(then, false)) + count(now, true)
}

/// The lines of the clipboard `text` a paste joins into one task: one past
/// each line break of it trimmed ([`one_line`]).
fn joined_from(text: &[u8]) -> usize {
    1 + one_line(&String::from_utf8_lossy(trim(text))).1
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

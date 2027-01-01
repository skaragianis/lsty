//! A press of a key over the list and what its hint said.

use std::sync::Arc;
#[cfg(test)]
use std::{cell::RefCell, collections::BTreeSet};

use lsty_core::{
    dates::Date,
    errs::{Shown, Source},
    keys::Action,
    ops::FileRecord,
    todotxt::Line,
};

#[cfg(test)]
use super::said::ClauseKind;
use super::{
    At, Files, Message, Rows, Spot, archived,
    claims::{lines, rows_moved, touched},
    clip::Moved,
    finished::name_finished,
    line_at,
    lines::{unshown, with_id},
    said::{Clause, Kind, Name, Said},
};
use crate::{
    history::{History, Way},
    line::LineKind,
    messages::words_of,
    model::Model,
    press::Command,
};

/// A press and what it said.
pub(super) struct Press<'a> {
    pub(super) said: Message,
    /// The places of the rows before the key.
    pub(super) was: &'a Rows,
    /// The files as the list before the key read them.
    pub(super) listed: &'a Files,
    /// How a message names the done task the key acts on, as the list
    /// showed it before the key.
    pub(super) closed: Option<Shown>,
    /// The lines the rule of the key reads, of the list before it: those
    /// of the rows of its count, the cursor's for a key that reads none.
    pub(super) over: &'a [(usize, usize)],
    /// The lines the key acts on, of the list before it (`was`).
    pub(super) rows: &'a [(usize, usize)],
    /// The lines on disk the key acts on: `rows`, followed to where another
    /// writer moved them while the list has not read it.
    pub(super) seen: &'a [(usize, usize)],
    /// What the key does; for `.`, what it repeats.
    pub(super) aim: Option<Action>,
    /// The command the key runs, if it runs one.
    pub(super) runs: Option<Command>,
    /// Whether the key was typed into the `:` line.
    pub(super) colon: bool,
    /// The command a `:` line the key ran over the range of the selection
    /// names ([`super::Side::ranged`]).
    pub(super) ranged: Option<&'a str>,
    /// The day the key ran on.
    pub(super) today: Date,
    pub(super) name: &'a str,
    /// The files whose lines a message names, before and after the key; the
    /// list shown, on both sides, when it has not read them (the key wrote
    /// nothing). `kept_lines`, `named` and `moved` read the files on disk.
    pub(super) files: [&'a Files; 2],
    /// Where each line of the todo file, and of the done file, before the
    /// key is after it.
    pub(super) moved: [&'a Moved; 2],
    /// The todo lines the press's step moved to the done file or back, with
    /// their done lines: none for a press that made no step.
    pub(super) pairs: &'a [Pair],
    /// The lines after the key that its step wrote over with the bytes they
    /// held, as finishing an interrupted move can.
    pub(super) onto: &'a [Spot],
    /// Whether the key committed a text write: a field, or a prompt on
    /// tasks ([`typed`]).
    pub(super) typed: bool,
    /// The new task whose commit the key refused: the place of its field,
    /// still open, and the line typed in it.
    pub(super) draft: Option<(usize, &'a str)>,
    /// The files the write of the key staged when it refused, as the core
    /// handed them out: none when it did not refuse.
    pub(super) staged: Option<&'a Files>,
    /// Whether a do moves the task to done.txt.
    pub(super) archives: bool,
}

/// Each kind of clause a check read and the class of the key that said it.
#[cfg(test)]
pub(crate) type Kinds = BTreeSet<(ClauseKind, &'static str)>;

#[cfg(test)]
thread_local! {
    /// The kinds the checks read, while a test collects them
    /// ([`Press::seen`]).
    pub(crate) static SEEN: RefCell<Option<Kinds>> =
        const { RefCell::new(None) };
}

/// The place and the line of the new task whose commit (`typed`) wrote
/// nothing over the first files and left its field open.
pub(super) fn draft(
    model: &Model,
    typed: bool,
    [before, wrote]: [&Files; 2],
) -> Option<(usize, String)> {
    let refused = typed && before == wrote && model.new_field();
    let open = model.edit.as_ref().filter(|_| refused)?;
    Some((model.field_at() + 1, open.field.text().to_owned()))
}

impl<'a> Press<'a> {
    /// Adds each kind of clause the press said to [`SEEN`], with the class of
    /// its key ([`Press::class`]).
    #[cfg(test)]
    pub(super) fn seen(&self) {
        let class = self.class();
        SEEN.with_borrow_mut(|seen| {
            let Some(seen) = seen else { return };
            for c in &self.said.clauses {
                seen.insert((c.kind.sort(), class));
            }
        });
    }

    /// The class of the key: `undo`, `redo`, `write` when it changed the
    /// files, else `refused`.
    #[cfg(test)]
    pub(super) fn class(&self) -> &'static str {
        match self.way() {
            Some(Way::Undo) => "undo",
            Some(Way::Redo) => "redo",
            None if self.files[0] != self.files[1] => "write",
            None => "refused",
        }
    }

    /// Names the tasks the message names by where the key left them by what
    /// the checks read: [`name_finished`], [`Press::name_draft`].
    pub(super) fn name_tasks(&mut self, now: &Rows) {
        name_finished(self, now);
        self.name_draft();
    }

    /// Names the task of the open field ([`Press::draft`]), which no list
    /// shows as a row, by its words, as one a refused paste would have added
    /// is: the message names it by the place the field stands in. Only an
    /// echo and a loop do: any other clause names a row. A command it hints
    /// ([`Clause::each_typed`]) is typed once the field is closed, so names
    /// each row below by the place it then has, which is read here as the row
    /// the list still shows it at.
    pub(super) fn name_draft(&mut self) {
        let Some((place, line)) = self.draft else {
            return;
        };
        let drawn = |n: &mut Name| {
            if let Name::Row(at) = n {
                *at += usize::from(*at >= place);
            }
        };
        for c in &mut self.said.clauses {
            c.each_typed(drawn);
        }
        let words = Name::Words(words_of(&Line::parse(line.as_bytes())));
        let of_draft =
            |c: &&mut Clause| matches!(c.kind, Kind::Echo(_) | Kind::Cycle(_));
        let clauses = self.said.clauses.iter_mut().filter(of_draft);
        let named = clauses.flat_map(|c| {
            let path = if let Kind::Cycle(cycle) = &mut c.kind {
                &mut cycle.path[..]
            } else {
                &mut []
            };
            c.name.iter_mut().chain(path)
        });
        for n in named.filter(|n| n.row() == Some(place)) {
            n.clone_from(&words);
        }
    }

    /// Whether the key is an undo or a redo.
    pub(super) const fn history(&self) -> bool {
        self.way().is_some()
    }

    /// The way an undo or a redo goes; none for another key.
    pub(super) const fn way(&self) -> Option<Way> {
        way_of(self.aim)
    }

    /// The files and the line of them that the name `n` stands for, on its
    /// clause's own side `at` of the key ([`super::places::own`]): before
    /// it a row is one of the list the key read, a line or an id one of the
    /// files on disk; after it each is of the list `now` and its files.
    pub(super) fn spot(
        &self,
        n: &Name,
        at: At,
        now: &Rows,
    ) -> (&'a Files, Spot) {
        let none = Rows::new();
        let (rows, files) = match (at, n.row()) {
            (At::Before, Some(_)) => (self.was, self.listed),
            (At::Before, None) => (&none, self.files[0]),
            (At::After | At::Placed, _) => (now, self.files[1]),
        };
        (files, line_named(n, rows, files, self.name))
    }

    /// The text of the line [`Self::spot`] finds, when there is one.
    pub(super) fn named(
        &self,
        n: &Name,
        at: At,
        now: &Rows,
    ) -> Option<&'a [u8]> {
        let (files, at) = self.spot(n, at, now);
        line_at(files, at)
    }

    /// The files a refusal of the key is read against: those its write
    /// staged when it refused, for a text write ([`typed`]), else the files
    /// after it. A text write's refusal that handed out none, or files of
    /// other line counts, fails.
    pub(super) fn would(&self) -> &Files {
        let files = self.files[1];
        if !self.typed {
            return files;
        }
        let key = self.name;
        let staged =
            self.staged.unwrap_or_else(|| panic!("no staging: {key}"));
        let counts = |f: &Files| f.each_ref().map(|f| lines(f).len());
        assert_eq!(counts(staged), counts(files), "staged lines: {key}");
        staged
    }

    /// The line after the key that is `at` before it, followed as its file
    /// moved: none when the key took it out.
    pub(super) fn forth(&self, (file, at): Spot) -> Option<Spot> {
        let to = self.moved[file].get(at).copied().flatten();
        to.map(|to| (file, to))
    }

    /// The text of the line `at` before the key as the key left it: empty
    /// when it took the line out. One that wrote nothing left each as it was
    /// (see [`Self::back`]).
    pub(super) fn left(&self, at: Spot) -> &'a [u8] {
        let wrote = self.files[0] != self.files[1];
        let to = if wrote { self.forth(at) } else { Some(at) };
        to.and_then(|to| line_at(self.files[1], to))
            .unwrap_or_default()
    }

    /// The line before the key of the task a note of a claim names `n`, when
    /// the key took the task out: a task that left is named by the place it
    /// had. None for a row, for a task the step sent to the other file, or for
    /// a line it moved a task to from there, which is named by that line.
    pub(super) fn took(&self, n: &Name) -> Option<Spot> {
        let id = |files, id| with_id(files, id, self.name);
        let at = if let Name::Id(i) = n {
            let gone = id(self.files[1], i).is_none();
            gone.then(|| id(self.files[0], i)).flatten()
        } else {
            n.line().filter(|&at| self.sent(at).next().is_none())
        };
        let sent = |at| archived::sent(self, self.files[0], at);
        at.filter(|&at| self.left(at).is_empty() && !sent(at))
    }

    /// The line before the key that is `at` after it, followed as its file
    /// moved: none when the key made it. One that wrote nothing leaves each
    /// line its place, of a list that has not read the files too, which
    /// [`Self::moved`] is not of.
    pub(super) fn back(&self, (file, at): Spot) -> Option<Spot> {
        if self.files[0] == self.files[1] {
            return Some((file, at));
        }
        let was = self.moved[file].iter().position(|&to| to == Some(at));
        was.map(|was| (file, was))
    }

    /// Whether the line `at` of `after` is not a line of `before` as it was
    /// (see [`touched`]): the pair the press's map is of.
    pub(super) fn rewrote(
        &self,
        (before, after): (&Files, &Files),
        at: Spot,
    ) -> bool {
        touched(self.moved, before, after, self.back(at))
    }

    /// Whether the key wrote the line `at` of the files after it, with the
    /// bytes it held too ([`Self::onto`]).
    pub(super) fn wrote_on(&self, at: Spot) -> bool {
        self.rewrote((self.files[0], self.files[1]), at)
            || self.onto.contains(&at)
    }

    /// The lines of the other file the line `at` after the key may have come
    /// from, as the step paired them: none for a line the key did not write
    /// on, or moved from no other file. Two pairs give one line's bytes only
    /// when the lines are the same bytes: no file tells them apart.
    pub(super) fn sent(&self, at: Spot) -> impl Iterator<Item = &'a [u8]> {
        let line = line_at(self.files[1], at).filter(|_| self.wrote_on(at));
        self.pairs.iter().filter_map(move |p| {
            let halves = [&p.todo[..], &p.done[..]];
            (Some(halves[at.0]) == line).then_some(halves[1 - at.0])
        })
    }

    /// The lines of `file` after the key that its step moved there, with
    /// their text.
    pub(super) fn landed(
        &self,
        file: usize,
    ) -> impl Iterator<Item = (Spot, &'a [u8])> {
        let lines = lines(&self.files[1][file]).into_iter().enumerate();
        let lines = lines.map(move |(at, l)| ((file, at), l));
        lines.filter(|(at, _)| self.sent(*at).next().is_some())
    }

    /// Those of [`Self::landed`] that went over a copy an interrupted move
    /// left, each with the line of that copy before the key.
    pub(super) fn joined(
        &self,
        file: usize,
    ) -> impl Iterator<Item = (Spot, Spot)> {
        let lines = self.landed(file);
        lines.filter_map(|(at, _)| Some((at, self.back(at)?)))
    }

    /// Whether the line `at` after the key is a copy an interrupted move
    /// left in the done file, which the key moved its task onto (see
    /// [`Self::joined`]): a name of the list before it (`was`) is of no line
    /// after it.
    pub(super) fn onto_copy(&self, at: Spot, was: bool) -> bool {
        at.0 == 1 && !was && self.joined(at.0).any(|(to, _)| to == at)
    }

    /// Whether the key did to the row `n` what a clause of `body` says of
    /// it (`said`): its line, on `rows`, changed (`moved`), or a paste left
    /// it (`changed since`). `named` checks the line of a task that moved
    /// from a row to another; one that stayed on its row changed its words,
    /// or stands on another line of its file.
    pub(super) fn did(
        &self,
        body: &Message,
        (n, said): (usize, Said),
        (rows, moved): (&[Spot], bool),
    ) -> bool {
        let row = Name::Row(n);
        let went = rows.iter().any(|&r| self.back(r) != Some(r));
        said == Said::Left
            || body.moves().any(|m| m.shifts(&row))
            || moved
            || went
    }

    /// Puts no todo line past the end of the file, for a check that reads a
    /// line by its row alone.
    pub(super) fn keep_rows(&mut self) {
        // a last line with no line break leaves no row when it goes
        let end = lines(&self.files[1][0]).len();
        if let [kept @ .., Some(to)] = self.moved[0]
            && *to >= end
        {
            self.moved[0] = kept;
        }
    }

    /// Whether the key moves a task up or down its file.
    pub(super) const fn moves(&self) -> bool {
        matches!(self.aim, Some(Action::MoveTaskDown | Action::MoveTaskUp))
    }

    /// Whether the key edits the words of a line, as a stamp can change by
    /// text (core `Tx::stamp_word_refusal` and `Tx::stamp_error`): a field
    /// or a prompt it commits, a `:` line, `gD`, and a `.` that repeats a
    /// prompt (`gt`, `gd`, `gT`).
    pub(super) const fn edits_words(&self) -> bool {
        matches!(
            self.aim,
            Some(
                Action::Commit
                    | Action::Accept
                    | Action::Execute
                    | Action::DueToday
                    | Action::AddTag
                    | Action::SetDue
                    | Action::RemoveTag
            )
        )
    }
}

/// The way the action `aim` goes, an undo or a redo; none for another.
pub(super) const fn way_of(aim: Option<Action>) -> Option<Way> {
    match aim {
        Some(Action::Undo) => Some(Way::Undo),
        Some(Action::Redo) => Some(Way::Redo),
        _ => None,
    }
}

/// Whether `action` commits a text write: a field's text, or an open
/// prompt on tasks.
pub(super) fn typed(model: &Model, action: Action) -> bool {
    match (action, &model.edit, &model.line) {
        (Action::Commit | Action::Accept, Some(_), _) => true,
        (Action::Execute, None, Some(l)) => {
            matches!(l.kind, LineKind::Tasks(_))
        }
        _ => false,
    }
}

/// The line of `files` that the name `n` in a message stands for, by the
/// list `rows` that shows them: the row it is the place of, where a place
/// that is no row fails, or the line of a task no row shows (`unshown`). A
/// check with a press asks [`Press::spot`].
pub(super) fn line_named(
    n: &Name,
    rows: &Rows,
    files: &Files,
    name: &str,
) -> Spot {
    if let Some(row) = n.row() {
        let at = rows.get(&row);
        return *at.unwrap_or_else(|| panic!("no row {row}: {name}"));
    }
    let shown: Vec<_> = rows.values().copied().collect();
    unshown(n, &shown, files, name)
}

/// Where each line of the todo file, and of the done file, is after a
/// write.
pub(super) type Shift = [Vec<Option<usize>>; 2];

/// A todo line and the done line it moved to or came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pair {
    pub(crate) todo: Box<[u8]>,
    pub(crate) done: Box<[u8]>,
}

#[cfg(test)]
impl Pair {
    pub(crate) fn of(todo: impl AsRef<[u8]>, done: impl AsRef<[u8]>) -> Self {
        Self {
            todo: todo.as_ref().into(),
            done: done.as_ref().into(),
        }
    }
}

/// The lines the records `recs` of the two files moved between them.
fn pairs(recs: [Option<&FileRecord>; 2]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for (file, rec) in recs.into_iter().enumerate() {
        let changes = rec.into_iter().flat_map(|rec| &rec.changes);
        for c in changes {
            let read = recs[1 - file].zip(c.from);
            let was = read.and_then(|(r, nr)| r.pre().get(nr.index()));
            let now = rec.zip(c.nr_after);
            let now = now.and_then(|(r, nr)| r.post().get(nr.index()));
            let Some((was, now)) = was.zip(now) else {
                continue;
            };
            let (todo, done) = if file == 0 { (now, was) } else { (was, now) };
            pairs.push(Pair {
                todo: (**todo).into(),
                done: (**done).into(),
            });
        }
    }
    pairs
}

/// Where each line of the files `read` is in `wrote` ([`rows_moved`]), the
/// lines the step of the press moved between them, and the lines it wrote
/// over with the bytes they held ([`Press::onto`]): the last step of
/// the stack `top` names ([`super::claims::Steps::at`]), each of its
/// records only if it is the write from `read` to `wrote`. The stack keeps
/// a step facing the way it went.
pub(super) fn moved(
    hist: &History,
    top: Option<usize>,
    (read, wrote): (&Files, &Files),
) -> (Shift, Vec<Pair>, Vec<Spot>) {
    let is = |a: &[Arc<[u8]>], b: &[u8]| a.iter().map(|l| &**l).eq(lines(b));
    let top = top.and_then(|n| [&hist.undo, &hist.redo][n].last());
    let recs = [Source::Todo, Source::Done].map(|source| {
        let f = usize::from(source == Source::Done);
        top?.rec.files.iter().find(|rec| {
            rec.source == source
                && is(rec.pre(), &read[f])
                && is(rec.post(), &wrote[f])
        })
    });
    let pairs = recs[0].map_or_else(Vec::new, |_| pairs(recs));
    let onto = [0, 1].into_iter().flat_map(|file| {
        let all = recs[file].into_iter().flat_map(|rec| &rec.changes);
        let over = all.filter(|c| c.over);
        over.filter_map(move |c| Some((file, c.nr_after?.index())))
    });
    let onto = onto.collect();
    (rows_moved(recs, (read, wrote)), pairs, onto)
}

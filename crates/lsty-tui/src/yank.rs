//! Yank and paste: the last yank, what a delete of a yanked line did to
//! its dependents, and the keys that put lines on the clipboard and
//! take them from it.

use std::collections::{HashMap, VecDeque};

use lsty_core::{
    errs::{self, Clause, Count, Notice, Nr, Source},
    keys::Action,
    list::{Snapshot, TaskId},
    ops::{self, Change, ChangeKind, PasteLine, Place, Relink, Seen},
    todotxt::{Line, trim},
};

use crate::{
    hints::dim,
    history::Again,
    insert::first_touched,
    messages::{Tone, notice},
    model::Model,
    msg::Cmd,
    press::decide,
    track::Moves,
};

/// A line of the last yank, and the dependents a delete of it unlinked.
#[derive(Clone, Debug)]
struct YankLine {
    raw: Vec<u8>,
    /// The dependents a delete unlinked, followed through later writes.
    links: Vec<Kept>,
}

/// A dependent a delete unlinked, as the delete found and left it. One
/// that something linked again is held with what did: the undo of the
/// delete, or the last paste that took it. A taken one is not pasted; an
/// undo or a redo of what took it gives it back or takes it again, as the
/// cut made it. Most are never held, and take no more room than the link.
#[derive(Clone, Debug)]
enum Kept {
    Free(Relink),
    Held(Box<Held>),
}

/// A kept dependent that something linked again.
#[derive(Clone, Debug)]
struct Held {
    link: Relink,
    /// The line as the last paste that took it wrote it.
    written: Option<Vec<u8>>,
    taken: bool,
}

impl Kept {
    /// Taken as `written`.
    fn took(link: &Relink, written: Option<Vec<u8>>) -> Self {
        let link = link.clone();
        Self::Held(Box::new(Held {
            link,
            written,
            taken: true,
        }))
    }

    fn link(&self) -> &Relink {
        match self {
            Self::Free(link) => link,
            Self::Held(held) => &held.link,
        }
    }

    fn taken(&self) -> bool {
        matches!(self, Self::Held(held) if held.taken)
    }

    /// Whether `text` is the dependent linked again: by the undo of the
    /// delete, or by the paste.
    fn linked(&self, text: &[u8]) -> bool {
        let written = match self {
            Self::Held(held) => held.written.as_deref(),
            Self::Free(_) => None,
        };
        written == Some(text) || text == self.link().before
    }

    /// Takes it when `c`, an undo or a redo of its line, links it again,
    /// and gives it back when `c` puts it back as the delete left it.
    fn rewind(&mut self, c: Option<&Change>) {
        let Some(c) = c else {
            return;
        };
        let [linked, left] = if self.taken() {
            [&c.before, &c.after]
        } else {
            [&c.after, &c.before]
        };
        if !self.linked(linked) || *left != self.link().after {
            return;
        }
        match self {
            Self::Held(held) => held.taken ^= true,
            Self::Free(link) => *self = Self::took(link, None),
        }
    }

    /// Whether it is still kept after `c`, a paste's write of its line,
    /// if any: one taken is; one the paste linked again is taken as
    /// written.
    fn pasted(&mut self, c: Option<&Change>) -> bool {
        let written = || c.map(|c| c.after.clone());
        match self {
            Self::Held(held) if !held.taken => {
                held.written = written();
                held.taken = held.written.is_some();
            }
            Self::Free(link) if c.is_some() => {
                *self = Self::took(link, written());
            }
            Self::Held(_) | Self::Free(_) => {}
        }
        self.taken()
    }
}

/// The last yank: the text put on the clipboard and its lines.
#[derive(Clone, Debug)]
pub(crate) struct Yank {
    text: Vec<u8>,
    lines: Vec<YankLine>,
}

impl Yank {
    /// The yank of the tasks `ids`, in the order given.
    fn of(snap: &Snapshot, ids: &[TaskId]) -> Self {
        let lines: Vec<YankLine> = ids
            .iter()
            .filter_map(|id| snap.task(*id))
            .map(|task| YankLine {
                raw: snap.line(task).raw().to_vec(),
                links: Vec::new(),
            })
            .collect();
        let raws: Vec<&[u8]> =
            lines.iter().map(|l| l.raw.as_slice()).collect();
        Self {
            text: raws.join(&b'\n'),
            lines,
        }
    }

    /// The lines as lines to paste, with the dependents nothing took.
    fn to_paste(&self) -> Vec<PasteLine> {
        self.lines
            .iter()
            .map(|line| {
                let free = line.links.iter().filter(|k| !k.taken());
                let mut relink = Vec::with_capacity(free.clone().count());
                relink.extend(free.map(|k| k.link().clone()));
                PasteLine::Own {
                    raw: line.raw.clone(),
                    relink,
                }
            })
            .collect()
    }

    /// Keeps with the blanked lines of `changes` that are in the yank
    /// and hold none the dependents that the changes unlinked. An undo or
    /// a redo (`rewound`) that puts a dependent back as linked takes it,
    /// and one that puts it back as the delete left it gives it back.
    fn keep(&mut self, changes: &[Change], rewound: bool) {
        if rewound {
            for kept in self.lines.iter_mut().flat_map(|l| &mut l.links) {
                kept.rewind(changed_at(changes, kept.link().nr));
            }
        }
        let unlinked = unlinked_by_id(changes);
        let mut queued = queued(changes, &unlinked);
        for line in self.lines.iter_mut().filter(|l| l.links.is_empty()) {
            let next = queued
                .get_mut(line.raw.as_slice())
                .and_then(VecDeque::pop_front);
            line.links = next.map_or_else(Vec::new, |links| {
                links.iter().cloned().map(Kept::Free).collect()
            });
        }
    }

    /// Takes the dependents that `changes`, a paste of the yank, linked
    /// again, as it wrote them; it lets go of those it left.
    fn took(&mut self, changes: &[Change]) {
        for line in &mut self.lines {
            line.links
                .retain_mut(|k| k.pasted(changed_at(changes, k.link().nr)));
        }
    }

    /// Follows the kept dependents to their lines in a new reading. What an
    /// outside edit moved or twinned is not written on any more.
    fn follow(&mut self, moves: &Moves<'_>) {
        let links = self.lines.iter_mut().flat_map(|l| &mut l.links);
        for link in links.map(|k| match k {
            Kept::Free(link) => link,
            Kept::Held(held) => &mut held.link,
        }) {
            let at = link.nr.map(|nr| crate::track::Place {
                source: Source::Todo,
                nr,
            });
            link.lost |= at.is_some_and(|at| moves.changed_outside(at));
            link.nr = at.and_then(|at| moves.remap.track(at)).map(|at| at.nr);
        }
    }
}

/// The changes `record` made to the todo file.
fn todo_changes(record: &ops::UndoRecord) -> &[Change] {
    let todo = record.files.iter().find(|f| f.source == Source::Todo);
    todo.map_or(&[], |f| &f.changes)
}

/// The change of `changes` that ends on the line `nr`.
fn changed_at(changes: &[Change], nr: Option<Nr>) -> Option<&Change> {
    let nr = nr?;
    changes.iter().find(|c| c.nr_after == Some(nr))
}

/// The unlinked dependents of lines, by the text the lines had.
type Queued<'a> = HashMap<&'a [u8], VecDeque<&'a Vec<Relink>>>;

/// The dependents that `changes` unlinked from each blanked or removed line,
/// by the text it had, in the order of the changes.
fn queued<'a>(
    changes: &'a [Change],
    unlinked: &'a HashMap<Vec<u8>, Vec<Relink>>,
) -> Queued<'a> {
    let gone = |c: &&Change| {
        matches!(c.kind, ChangeKind::Blanked | ChangeKind::Removed)
    };
    let mut queued = Queued::new();
    for change in changes.iter().filter(gone) {
        if let Some(links) =
            id_of(&change.before).and_then(|id| unlinked.get(&id))
        {
            queued
                .entry(change.before.as_slice())
                .or_default()
                .push_back(links);
        }
    }
    queued
}

/// The id of the line `raw`, when it has one.
fn id_of(raw: &[u8]) -> Option<Vec<u8>> {
    Line::parse(raw).tags().id.map(<[u8]>::to_vec)
}

/// The ids that `from` waits on and `to` does not.
fn lost_deps(from: &[u8], to: &[u8]) -> Vec<Vec<u8>> {
    let (from, to) = (Line::parse(from), Line::parse(to));
    let (had, still) = (from.tags().deps, to.tags().deps);
    had.into_iter()
        .filter(|d| !still.contains(d))
        .map(<[u8]>::to_vec)
        .collect()
}

/// For each id, the lines that the changes took `dep:` of it from.
fn unlinked_by_id(changes: &[Change]) -> HashMap<Vec<u8>, Vec<Relink>> {
    let mut by_id: HashMap<Vec<u8>, Vec<Relink>> = HashMap::new();
    for change in changes.iter().filter(|c| c.kind == ChangeKind::Changed) {
        for id in lost_deps(&change.before, &change.after) {
            by_id.entry(id).or_default().push(Relink {
                nr: change.nr_after,
                lost: false,
                before: change.before.clone(),
                after: change.after.clone(),
            });
        }
    }
    by_id
}

/// What a paste puts in.
struct Pasting {
    lines: Vec<PasteLine>,
    /// The lines are the last yank's.
    used: bool,
    /// The clipboard could not be read.
    fell: bool,
}

impl Model {
    /// `yank`: copies the tasks to the clipboard and keeps them as the
    /// last yank. In VISUAL mode the selection ends.
    pub(crate) fn yank(&mut self, count: usize) -> Vec<Cmd> {
        if self.refused(Action::Yank, count) {
            return Vec::new();
        }
        let ids = self.tasks_of(count);
        let yank = Yank::of(&self.snap, &ids);
        let (text, n) = (yank.text.clone(), yank.lines.len());
        self.ending(&ids, |m| {
            m.clip = Some(yank);
            m.message.say(Count::Yanked(n));
            true
        });
        self.copy_out(text)
    }

    /// Puts `text` on the clipboard: the terminal is asked to, and the
    /// programs that write it are run; a failure of those is noted.
    pub(crate) fn copy_out(&mut self, text: Vec<u8>) -> Vec<Cmd> {
        if let Err(e) = self.deps.clipboard.write(&text) {
            self.note(e.said().clone());
            self.message.tone = self.message.tone.max(Tone::Warning);
        }
        vec![Cmd::Copy(text)]
    }

    /// `delete`: yanks the tasks it deletes, once the delete is written.
    pub(crate) fn delete_tasks(&mut self, count: usize) -> Vec<Cmd> {
        if dim(decide(Action::Delete, self, &self.summary(count))) {
            self.act(Action::Delete, count);
            return Vec::new();
        }
        let yank = Yank::of(&self.snap, &self.tasks_of(count));
        let text = yank.text.clone();
        let was = self.clip.replace(yank);
        if self.act(Action::Delete, count) {
            return self.copy_out(text);
        }
        self.clip = was;
        Vec::new()
    }

    /// Keeps, with the lines of the last yank that a write blanked, the
    /// dependents that it unlinked; an undo or a redo (`rewound`) gives
    /// back or takes those it unlinks or links again.
    pub(crate) fn keep_links(
        &mut self,
        record: &ops::UndoRecord,
        rewound: bool,
    ) {
        if let Some(yank) = &mut self.clip {
            yank.keep(todo_changes(record), rewound);
        }
    }

    /// Follows the kept dependents to their lines in a new reading.
    pub(crate) fn remap_clip(&mut self, moves: &Moves<'_>) {
        if let Some(yank) = &mut self.clip {
            yank.follow(moves);
        }
    }

    /// `paste_below` and `paste_above`: puts the clipboard's lines next
    /// to the task under the cursor, in one write.
    pub(crate) fn paste_tasks(&mut self, action: Action) {
        let Some(source) = self.paste_source() else {
            let none = errs::Refusal::NothingToPaste.into();
            return self.warn(Clause::Fail(none));
        };
        let place = self.paste_place(action);
        let result =
            self.attempt(|env| ops::paste(env, &source.lines, &place));
        let (outcome, clock) = match result {
            Ok(done) => done,
            Err(e) => return self.fail(&e),
        };
        let first = first_touched(&outcome);
        self.adopt_then(outcome, clock, |m, record| {
            if let (true, Some(yank), Some(record)) =
                (source.used, &mut m.clip, record)
            {
                yank.took(todo_changes(record));
            }
        });
        self.again = Some(Again::Task { action, count: 0 });
        if source.fell {
            self.note(notice(Notice::Unreadable));
            self.message.tone = self.message.tone.max(Tone::Warning);
        }
        self.cursor_to(first);
    }

    /// Where the lines go: next to the task under the cursor, or about
    /// where it was, or at the end of the todo file when there is none to
    /// go next to. The task is only a position, so nothing it became can
    /// refuse a paste.
    fn paste_place(&self, action: Action) -> Place {
        let task = self.cursor_task();
        let Some(task) = task.filter(|t| t.source() != Source::Done) else {
            return Place::End;
        };
        Place::Beside {
            seen: Seen::of(&self.snap),
            at: task.nr().index(),
            below: action != Action::PasteAbove,
        }
    }

    /// What is pasted: the lines of the last yank, or the foreign text
    /// of the clipboard. `None` when there is nothing to paste.
    fn paste_source(&self) -> Option<Pasting> {
        let read = self.deps.clipboard.read().ok();
        let yanked = |fell| {
            self.clip.as_ref().map(|y| Pasting {
                lines: y.to_paste(),
                used: true,
                fell,
            })
        };
        let Some(text) = read else {
            return yanked(true);
        };
        if self.clip.as_ref().is_some_and(|y| y.text == text) {
            return yanked(false);
        }
        if trim(&text).is_empty() {
            return None;
        }
        Some(Pasting {
            lines: vec![PasteLine::Foreign(text)],
            used: false,
            fell: false,
        })
    }
}

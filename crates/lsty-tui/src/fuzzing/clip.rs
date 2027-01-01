//! The dependents the lines of the clipboard hold since the write that
//! unlinked them, and the clauses a paste says of those it did not put back.

use std::{cmp::Ordering, collections::BTreeSet};

use lsty_core::{
    clip::Pasteboard,
    errs::lossy,
    keys::Action,
    todotxt::{Line, TokenView, is_gap},
};

use super::{
    Files, Press, Rows, Side, Spot, but_deps,
    claims::{lines, rows_kept, twins},
    line_at,
    said::{By, Clause, Kind, Message},
    waits::{IdOn, left_off},
};
use crate::{history::Way, test_util::Board};

/// The step byte that types back, with `Go`, the first line of the
/// clipboard whose `id:` no line of the todo file holds: the person putting
/// back by hand what they cut. With none, it is the key of `KEYS` it picks.
/// No seed held it.
pub(super) const RETYPE: u8 = 0xE0;

/// The dependents the lines of the clipboard hold, as the list keeps them:
/// how many times the clipboard was written, and the lines that hold some;
/// and of each of its lines, the todo lines that were exactly it in the
/// reading the key that wrote it copied it from, 0 for a line of the done
/// file, which a paste counts its moves against (`claims::moves`);
/// and what each paste that stands gave a line, whatever the clipboard is.
#[derive(Clone, Default)]
pub(super) struct Clip {
    copies: usize,
    pub(super) links: Vec<Links>,
    pub(super) had: Vec<usize>,
    /// Whether it holds the lines of dropped steps: one may be of either
    /// file, so that a paste of it is a move or a copy.
    pub(super) dropped: bool,
    /// Another program's text is on it since the list last wrote it: a paste
    /// is given none of the list's own lines.
    pub(super) foreign: bool,
    /// Its lines that only a dropped step held, until a paste takes them;
    /// and whether no file had each again when a later step was dropped.
    lost: Vec<(Vec<u8>, bool)>,
    /// The lines only dropped steps held that no paste has looked for yet,
    /// and whether the next is surely to find each.
    owed: Vec<(Vec<u8>, bool)>,
    gave: Vec<Gave>,
    /// The undo and redo stacks after the last key.
    stacks: [usize; 2],
    /// The lines of the yanks before it that hold some, which a paste may
    /// put on it again for a dropped step.
    past: Vec<Links>,
}

/// Dependents a paste gave the line it put in with the id `id`: the paste
/// and the cut it took them from, each by the depth of the undo stack it
/// left, and the ids they were to wait for before.
#[derive(Clone)]
struct Gave {
    id: Vec<u8>,
    paste: usize,
    cut: usize,
    was: Vec<Vec<u8>>,
}

impl Clip {
    /// The lines whose dependents a paste is given: not taken.
    pub(super) fn usable(&self) -> impl DoubleEndedIterator<Item = &Links> {
        self.links.iter().filter(|l| !self.foreign && !l.taken())
    }

    /// Follows the lines only dropped steps held over `press`, which let go
    /// of one that held the lines `lost`: a new yank or a paste of them ends
    /// those before.
    pub(super) fn lose(
        &mut self,
        press: &Press<'_>,
        (files, board): ([&Files; 2], &Board),
        lost: &[(&[u8], bool)],
    ) {
        let yanked = self.copies != board.copies();
        let pasted = !self.foreign && pasted(press, files);
        if yanked || pasted {
            self.lost.clear();
        }
        if yanked {
            self.owed.clear();
        }
        if !lost.is_empty() {
            // an earlier one the files have again may be let go of
            for (l, sure) in self.lost.iter_mut().chain(&mut self.owed) {
                *sure &= !files[1].iter().any(|f| lines(f).contains(&&l[..]));
            }
        }
        self.owed
            .extend(lost.iter().map(|(l, sure)| (l.to_vec(), *sure)));
    }

    /// Follows `press`, a paste, over the lines owed, which it looks for
    /// before it pastes: checks what it then put on the clipboard (`board`),
    /// which holds each that is surely lost and, when the press wrote it,
    /// nothing but lines dropped steps held, with each of those it had that
    /// no paste took and no file had again. A line that goes takes its
    /// dependents along.
    pub(super) fn settle(&mut self, press: &Press<'_>, board: &Board) {
        if !pastes(press) || self.owed.is_empty() {
            return;
        }
        let name = press.name;
        let text = board.read().unwrap_or_default();
        let on = lines(&text);
        let sure = |all: &[(Vec<u8>, bool)]| {
            all.iter().all(|(l, sure)| !sure || on.contains(&&l[..]))
        };
        let kept = sure(&self.owed);
        assert!(kept, "the text of a dropped step is lost: {name}");
        let wrote = self.copies != board.copies();
        if wrote {
            let was = || self.lost.iter().chain(&self.owed);
            let ours = |l: &&[u8]| was().any(|(t, _)| t == l);
            assert!(on.iter().all(ours), "yanked a line not lost: {name}");
            let kept = sure(&self.lost);
            assert!(kept, "the text of an earlier step is lost: {name}");
            self.copies = board.copies();
            (self.had, self.dropped, self.foreign) = (Vec::new(), true, false);
        }
        let yanked = board.written().pop().unwrap_or_default();
        let held = lines(&yanked);
        self.lost.append(&mut self.owed);
        self.lost.retain_mut(|(l, sure)| {
            *sure = held.contains(&&l[..]);
            *sure
        });
        // it has only some lines of the last yanks
        self.past.append(&mut self.links);
        let yanked = |l: &mut Links| held.contains(&&l.line[..]);
        self.links = self.past.extract_if(.., yanked).collect();
    }

    /// The ids of the dependents a paste is given.
    fn ids(&self) -> BTreeSet<&[u8]> {
        self.usable().map(|l| &l.id[..]).collect()
    }

    /// The dependents of `id` a paste is given, each once ([`Since::who`]),
    /// as the last cut of it left it.
    fn dependents(&self, id: &[u8]) -> Vec<Dependent<'_>> {
        let mut each: Vec<Dependent<'_>> = Vec::new();
        let ours = self.usable().rev().filter(|l| l.id == id);
        for (links, since) in ours.flat_map(|l| l.free().map(move |s| (l, s)))
        {
            if each.iter().any(|d| d.since.who == since.who) {
                continue;
            }
            let doubt = each.iter().any(|d| d.since.maybe == Some(since.who));
            each.push(Dependent {
                links,
                since,
                doubt,
            });
        }
        each
    }

    /// Whether the line of `d` in `before` is as one of the cuts of it left
    /// it, or waits for the id again.
    fn keeps(&self, d: &Dependent<'_>, before: &Files) -> bool {
        let Dependent { links, since, .. } = d;
        let same = [Some(since.who), since.maybe];
        links.line_in(since, before).is_some_and(|line| {
            let cut =
                |s: &Since| same.contains(&Some(s.who)) && s.as_left(line);
            let left = |l: &Links| l.since.iter().any(cut);
            let waits = Line::parse(line).tags().deps.contains(&&links.id[..]);
            waits || self.links.iter().filter(|l| l.uncut()).any(left)
        })
    }

    /// Follows the dependents over a write behind the list, to `read`
    /// ([`Links::behind`]).
    pub(super) fn behind(&mut self, read: &Files) {
        for links in self.links.iter_mut().chain(&mut self.past) {
            links.behind(read);
        }
    }

    /// The lines of the clipboard a paste is given whose id is `id`: the
    /// one whose dependent a message says was not restored.
    pub(super) fn of(&self, id: Option<&str>) -> impl Iterator<Item = &Links> {
        let id = id.map(str::as_bytes);
        self.usable().filter(move |l| Some(l.id.as_slice()) == id)
    }
}

/// A dependent of an id a paste is given, and the line whose cut left it.
/// With `doubt` it may be one a later cut unlinked again: the list, which
/// may have lost it behind its back by then, may count it as another.
struct Dependent<'c> {
    links: &'c Links,
    since: &'c Since,
    doubt: bool,
}

/// A line of the clipboard, its id, each dependent the write that unlinked
/// it left, since; the lengths of the undo and redo stacks and the files
/// the last key left; and the steps that took the dependents, each by the
/// depth of the undo stack it left ([`Links::taken`]).
#[derive(Clone)]
pub(super) struct Links {
    line: Vec<u8>,
    id: Vec<u8>,
    /// The other ids the dependents have waited for: as the links of an
    /// earlier line, of which this one is the copy a paste, since undone,
    /// put in, and of the copies the pastes of this one put in.
    was: Vec<Vec<u8>>,
    pub(super) since: Vec<Since>,
    stacks: [usize; 2],
    seen: Files,
    /// The cut: of what the undo of a paste unlinked, the one that paste
    /// took them from.
    made: Option<usize>,
    /// The last paste given them.
    pasted: Option<usize>,
    /// The lowest depth a step holds where a dependent stood at.
    floor: usize,
}

/// Where each line of a todo file is after a write, if it is anywhere.
pub(super) type Moved = [Option<usize>];

/// The undo and redo stacks after a key, and whether it was an undo or a
/// redo.
type Stacks = ([usize; 2], Option<Way>);

/// A dependent's row of the todo file, none once gone, and its line.
type Stood = (Option<usize>, Vec<u8>);

/// A dependent since the write that unlinked it: its line as that write
/// left it; its row of the todo file (none once gone) and its line at each
/// depth of the undo stack, as the list's own keys moved and changed it,
/// which an undo or a redo gives back; what writes behind the list did to
/// it while it stood on a task line, and while a key of the list had its
/// line out, blank, which the undo or redo that gives it back forgets; and
/// the text and rank among the lines with that text of the line that key
/// took out; and which dependent it is (`who`), the same in each cut that
/// unlinked it from the id, and the one it may be too (`maybe`), which a
/// write behind the list may not have kept before the cut.
#[derive(Clone)]
pub(super) struct Since {
    pub(super) left: Vec<u8>,
    at: Vec<Stood>,
    kept: Flags,
    out: Flags,
    /// The steps that may have brought its line, out, back elsewhere, each
    /// by the depth it left ([`Turned::through`]), 0 once it never turns
    /// again.
    brought: Vec<usize>,
    rank: usize,
    text: Vec<u8>,
    who: usize,
    maybe: Option<usize>,
    /// The key after the cut that gave it its `dep:` back, by the depth it
    /// left.
    back: Option<usize>,
}

impl Since {
    /// Whether `line` is the line the write left, but for its `dep:` tags.
    fn as_left(&self, line: &[u8]) -> bool {
        line == self.left || but_deps(line) == but_deps(&self.left)
    }
}

/// What writes behind the list did to a dependent: whether one moved or
/// changed it, which the list never writes on again; whether one surely
/// took it out ([`took_only`]); and whether one may not have kept it: a
/// task off its row, its text on another number of lines, or the lines the
/// write kept, blank ones too, in another order, or a task where lines may
/// have slid ([`slid`]); a blank row, a write that did more than take lines
/// out.
#[derive(Clone, Copy, Default)]
struct Flags {
    lost: bool,
    gone: bool,
    unsure: bool,
}

impl Links {
    /// Tells which dependent each is, just cut: the one the last of the cuts
    /// before it (`older`) unlinked from the id on its row, else a new one.
    fn known(&mut self, older: &[Self]) {
        let depth = self.stacks[0];
        let held: usize = older.iter().map(|l| l.since.len()).sum();
        for (n, since) in self.since.iter_mut().enumerate() {
            let on = |s: &&Since| s.at(depth).0 == since.at(depth).0;
            let older = older.iter().rev().filter(|l| l.id == self.id);
            (since.who, since.maybe) =
                match older.flat_map(|l| &l.since).find(on) {
                    None => (held + n, None),
                    Some(s) if s.did(|f| f.unsure) => (held + n, Some(s.who)),
                    Some(s) => (s.who, s.maybe),
                };
        }
    }

    /// Whether no paste is given the dependents: the cut does not stand,
    /// or a paste that took them does.
    fn taken(&self) -> bool {
        !self.uncut() || self.since.iter().all(|s| self.on(s.back))
    }

    /// Whether the cut stands and no paste took it, whoever has the links.
    fn uncut(&self) -> bool {
        self.on(self.made) && !self.on(self.pasted)
    }

    /// Whether the step that left the undo stack `step` deep stands.
    fn on(&self, step: Option<usize>) -> bool {
        step.is_some_and(|d| self.stacks[0] >= d)
    }

    /// The dependents a paste is given, when it is given any: those no key
    /// gave the `dep:` back since the cut.
    pub(super) fn free(&self) -> impl Iterator<Item = &Since> {
        self.since.iter().filter(|s| !self.on(s.back))
    }

    /// The line of `files` the dependent `s` stands on, if any.
    fn line_in<'f>(&self, s: &Since, files: &'f Files) -> Option<&'f [u8]> {
        s.at(self.stacks[0]).0.and_then(|r| line_at(files, (0, r)))
    }

    /// Whether the dependent `s` stands on a task line of `files`.
    fn stands(&self, s: &Since, files: &Files) -> bool {
        self.line_in(s, files).is_some_and(|t| !blank(t))
    }

    /// Whether the line `at`, of the files the list last read, is a
    /// dependent not as the write that unlinked it left it: one the list's
    /// keys changed, or a write behind the list moved or changed.
    pub(super) fn changed_since(&self, at: Spot) -> bool {
        self.changed()
            .any(|(row, _)| row.map(|r| (0, r)) == Some(at))
    }

    /// Each dependent [`Links::changed_since`] reads, as it stands.
    pub(super) fn changed(&self) -> impl Iterator<Item = &Stood> {
        self.since.iter().filter_map(|s| {
            let stood = s.at(self.stacks[0]);
            let lost = s.did(|f| f.lost);
            (stood.1 != s.left || lost).then_some(stood)
        })
    }

    /// Follows the dependents over a write behind the list, from the files
    /// the last key left to `read`: its row at each depth as a line diff
    /// pairs them, or in place when the write kept the number of lines;
    /// and what the write did to each ([`Flags::behind`]).
    fn behind(&mut self, read: &Files) {
        if self.seen == *read {
            return;
        }
        let todo: [&[u8]; 2] = [&self.seen[0], &read[0]];
        // a task line that came, or one that moved past another
        let ordered = in_order(todo);
        let came = (0..2).any(|f| came(&self.seen[f], &read[f])) || !ordered;
        let took = (0..2).all(|f| took_only(&self.seen[f], &read[f]));
        let slid = slid(todo);
        let moved = rows_kept((&self.seen[0], &read[0]));
        let depth = self.stacks[0];
        for since in &mut self.since {
            let t = since.line(depth).to_vec();
            let task = !blank(&t);
            // a line out keeps no words a write behind the list gave its row
            if task {
                since.grow(&moved, (&self.seen, read), [depth; 2]);
            } else {
                since.moved(&moved);
            }
            let counts = [&self.seen, read].map(|f| twins(&f[0], |l| l == t));
            let row = since.at(depth).0;
            let off =
                row.is_some_and(|r| line_at(read, (0, r)) != Some(&t[..]));
            let (kept, flags) = if task {
                (ordered && counts[0] == counts[1] && !off, &mut since.kept)
            } else {
                (took, &mut since.out)
            };
            flags.unsure |= !kept || task && slid;
            flags.behind(task, (counts, off), [took, came]);
        }
        self.seen.clone_from(read);
    }

    /// Follows the dependents over a key that wrote `wrote` over `read`,
    /// putting its lines where `moved` says, and left the undo and redo
    /// stacks `stacks` long: an undo or a redo (`way`) gives each its line
    /// at that depth ([`Since::stepped`]), but an undo below the write that
    /// unlinked them, which moves them as any key does. One the list
    /// refused as its lines changed popped its step and wrote nothing, the
    /// stacks shorter by it (one refused for an id left them as they were):
    /// the dependent's line after the step goes, that of an undo at the
    /// depth now, that of a redo one deeper. A key that takes a dependent's
    /// line out starts what it keeps while out, and one that gives it back
    /// forgets that.
    pub(super) fn follow(
        &mut self,
        moved: &Moved,
        (read, wrote): (&Files, &Files),
        (stacks, way): Stacks,
    ) {
        self.behind(read);
        let step = Turned::of(way, self.stacks, stacks);
        let refused = matches!(step, Turned::Dropped(_));
        let gone = stacks[0] + usize::from(way == Some(Way::Redo));
        let below = stacks[0] < self.floor;
        let keyed = way.is_none() || !refused && below;
        let depths = [self.stacks[0], stacks[0]];
        for since in &mut self.since {
            let was = since.at(depths[0]).clone();
            if keyed {
                since.grow(moved, (read, wrote), depths);
            } else if !refused {
                since.stepped(moved, (read, wrote), depths);
            } else if gone < since.at.len() {
                since.at.remove(gone);
            }
            since.turned(&was, (read, wrote), (moved, step, depths));
            since.back = step.through(since.back, stacks[0]);
        }
        self.made = step.through(self.made, stacks[0]);
        self.pasted = step.through(self.pasted, stacks[0]);
        self.floor = self.floor.min(stacks[0]);
        self.stacks = stacks;
        self.seen.clone_from(wrote);
        self.relinked((way, refused), moved, (read, wrote));
    }

    /// Follows what the key (an undo or a redo by `way`, that the list
    /// `refused` or not) did to the `dep:` of the dependents, the lines and
    /// steps followed.
    fn relinked(
        &mut self,
        (way, refused): (Option<Way>, bool),
        moved: &Moved,
        files: (&Files, &Files),
    ) {
        let now = self.stacks[0];
        let turned = match way {
            Some(Way::Undo) => self.pasted == Some(now + 1),
            Some(Way::Redo) => self.made == Some(now),
            None => false,
        };
        if turned && !refused {
            self.unlinked_again(moved, files);
        }
        if way != Some(Way::Undo) && !self.taken() {
            self.given_back(moved, files);
        }
    }

    /// Follows the dependents over the undo of the paste that took them or
    /// the redo of the cut, which wrote `wrote` over `read`: it names their
    /// lines anew, whatever writes behind the list did before. Each line it
    /// took a `dep:` of theirs off is one dependent's: that of the one that
    /// stands there, or else of the first with its text, one surely gone
    /// last.
    fn unlinked_again(&mut self, moved: &Moved, files: (&Files, &Files)) {
        let [r, w] = [files.0, files.1].map(|f| lines(&f[0]));
        let now = self.stacks[0];
        let ours = |d: &Vec<u8>| *d == self.id || self.was.contains(d);
        let off = |q: usize, to: usize| {
            let left = deps(left_at(&w, to));
            deps(r[q]).iter().any(|d| ours(d) && !left.contains(d))
        };
        let mut free: Vec<usize> = (0..r.len())
            .filter_map(|q| at(moved, q).filter(|to| off(q, *to)))
            .collect();
        let stood = |s: &Since| {
            let row = s.at(now).0.filter(|_| *s.line(now) == *s.left);
            row.filter(|_| !s.did(|f| f.lost || f.gone))
        };
        let mut order: Vec<_> = self.since.iter_mut().collect();
        order.sort_by_key(|s| (stood(s).is_none(), s.did(|f| f.gone)));
        for since in order {
            let row = stood(since);
            let its = |to: &usize| {
                left_at(&w, *to) == since.left && row.is_none_or(|r| r == *to)
            };
            if let Some(n) = free.iter().position(its) {
                let to = free.remove(n);
                let last = since.at.len() - 1;
                since.at[now.min(last)] = (Some(to), since.left.clone());
                (since.kept, since.out) = Default::default();
                since.brought.clear();
            }
        }
    }

    /// Notes the dependents a key that wrote `wrote` over `read` gave the
    /// `dep:` back that the cut took off.
    fn given_back(&mut self, moved: &Moved, (read, wrote): (&Files, &Files)) {
        let now = self.stacks[0];
        let [r, w] = [read, wrote].map(|f| lines(&f[0]));
        let ours = |d: &Vec<u8>| *d == self.id || self.was.contains(d);
        let came = |to: usize| {
            let from = (0..r.len()).find(|q| at(moved, *q) == Some(to))?;
            let had = deps(r[from]);
            let has = deps(w.get(to)?);
            Some(has.iter().any(|d| ours(d) && !had.contains(d)))
        };
        let free = |s: &&mut Since| {
            s.back.is_none_or(|d| now < d) && !s.did(|f| f.unsure)
        };
        for since in self.since.iter_mut().filter(free) {
            if since.at(now).0.and_then(came) == Some(true) {
                since.back = Some(now);
            }
        }
    }
}

/// What a key did to the steps of the undo stack, each read by the depth
/// it left, which it stands at and above ([`Turned::through`]).
#[derive(Clone, Copy)]
enum Turned {
    /// It undid or redid one, or none.
    Kept,
    /// It put a step on the stack this deep, so that none of those it was
    /// as deep or deeper before stands again.
    Pushed(usize),
    /// The list refused an undo or a redo of the step that leaves the
    /// stack as deep as now, and dropped it: one it refused to undo stands
    /// for good, one it refused to redo never again; each above it is a
    /// step lower.
    Dropped(Option<Way>),
}

impl Turned {
    /// What an undo or a redo (`way`), or a key, did to the undo and redo
    /// stacks, `was` long and then `now`: one the list refused leaves them a
    /// step shorter together.
    fn of(way: Option<Way>, was: [usize; 2], now: [usize; 2]) -> Self {
        match way {
            Some(_) if now[0] + now[1] < was[0] + was[1] => Self::Dropped(way),
            None if now[0] > was[0] => Self::Pushed(was[0]),
            _ => Self::Kept,
        }
    }

    /// The depth the step that left the undo stack `step` deep is read by
    /// after it, the stack then `now` deep: 0 once it stands for good, none
    /// once it never stands again.
    fn through(self, step: Option<usize>, now: usize) -> Option<usize> {
        let d = step?;
        match self {
            Self::Pushed(at) if d > at => None,
            Self::Dropped(way) if d > 0 => match (d - 1).cmp(&now) {
                Ordering::Less => Some(d),
                Ordering::Equal => (way == Some(Way::Undo)).then_some(0),
                Ordering::Greater => Some(d - 1),
            },
            Self::Kept | Self::Pushed(_) | Self::Dropped(_) => Some(d),
        }
    }
}

impl Flags {
    /// Reads a write behind the list over its line, a `task` or blank, that
    /// was on `was` lines of the todo file and is on `now`, its row holding
    /// it no more when `off`; the write `took` only lines out
    /// ([`took_only`]), or a task line `came` or moved past another. A task
    /// text that went is gone when the write only took lines out, and lost
    /// when a task line came; one gone is lost at a write where one came,
    /// and no longer surely gone at one that did more than take lines out;
    /// any other on another number of lines, or off its row, is lost. A
    /// blank line, the list's own delete, of which the list keeps no row,
    /// is lost at a write that did more than take lines out.
    fn behind(
        &mut self,
        task: bool,
        ([was, now], off): ([usize; 2], bool),
        [took, came]: [bool; 2],
    ) {
        // on some line before, on none now
        let went = task && !self.lost && now < was.min(1);
        let moved = if task { was != now || off } else { !took };
        if self.gone || went {
            self.gone = took;
            self.lost = came;
        } else if moved {
            self.lost = true;
        }
    }
}

impl Since {
    /// Forgets what writes behind the list did while its line was out, once
    /// a key that read `read` and wrote `wrote` (the undo stack then `now`
    /// deep, its lines where `moved` put them) took its line `was` out or
    /// gave it back, and takes its text and rank there. A key other than an
    /// undo that leaves it out and puts its text on more lines may have
    /// brought it back elsewhere: it is then unsure, and not surely gone,
    /// until an undo or a redo turns the step of each such key again
    /// (`step`: what this key did to the stack).
    fn turned(
        &mut self,
        was: &Stood,
        (read, wrote): (&Files, &Files),
        (moved, step, [from, now]): (&Moved, Turned, [usize; 2]),
    ) {
        let out = blank(self.line(now));
        if blank(&was.1) != out {
            self.out = Flags::default();
            self.brought.clear();
            // read only once its line is out
            self.rank = rank(was, (read, wrote), moved);
            self.text.clone_from(&was.1);
        } else if out {
            let [r, w] =
                [read, wrote].map(|f| twins(&f[0], |l| l == self.text));
            let by = |d| step.through(Some(d), now).unwrap_or(0);
            self.brought.iter_mut().for_each(|d| *d = by(*d));
            let turned = if from == now { 0 } else { from.max(now) };
            let known = self.brought.iter().position(|d| *d == turned);
            // what an undo gives back stood while the line was out, or is
            // the line itself, which `stepped` follows
            if let Some(at) = known.filter(|_| turned > 0) {
                self.brought.remove(at);
            } else if w > r && now >= from {
                self.brought.push(turned);
            }
        }
    }

    /// Whether a write behind the list did `what` to it, while it stood on
    /// a task line or while its line is out, or a key that may have brought
    /// it back did.
    fn did(&self, what: impl Fn(&Flags) -> bool) -> bool {
        let brought = Flags {
            lost: !self.brought.is_empty(),
            gone: false,
            unsure: !self.brought.is_empty(),
        };
        what(&self.kept) || what(&self.out) || what(&brought)
    }

    /// Its row and line with the undo stack `depth` deep.
    fn at(&self, depth: usize) -> &Stood {
        &self.at[depth.min(self.at.len() - 1)]
    }

    /// Puts its row at each depth where `moved` says.
    fn moved(&mut self, moved: &Moved) {
        for (row, _) in &mut self.at {
            *row = row.and_then(|r| at(moved, r));
        }
    }

    /// Follows the dependent over an undo or a redo that wrote `wrote` over
    /// `read`, the undo stack `was` deep and then `now`: it keeps its line
    /// at that depth. One that gives back its line, out, puts it on the
    /// line with its text the step wrote of its `rank` ([`back`]); any
    /// other puts it where `moved` puts the row it stood on.
    fn stepped(
        &mut self,
        moved: &Moved,
        (read, wrote): (&Files, &Files),
        [was, now]: [usize; 2],
    ) {
        let out = blank(self.line(was));
        let to = self.at(was).0.and_then(|r| at(moved, r));
        let (last, rank) = (self.at.len() - 1, self.rank);
        let (row, line) = &mut self.at[now.min(last)];
        *row = if out && !blank(line) {
            back(line, rank, (read, wrote), moved)
        } else {
            to
        };
    }

    /// Its line with the undo stack `depth` deep.
    fn line(&self, depth: usize) -> &[u8] {
        &self.at(depth).1
    }

    /// Follows the dependent over a key that wrote the second of `files`
    /// over the first, putting its lines where `moved` says, the undo stack
    /// `was` deep and then `now`: its row goes where `moved` puts it, and
    /// its line is what the key changed it to, whatever row it acted on
    /// ([`rewritten`]). A new step empties the redo stack.
    fn grow(
        &mut self,
        moved: &Moved,
        files: (&Files, &Files),
        [was, now]: [usize; 2],
    ) {
        let written = rewritten(moved, files, self.at(was));
        let (row, line) = self.at(was).clone();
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

/// The rank of the dependent `stood` among the lines with its text that a
/// key took out, as it read them in `read`: blanked or taken out of what it
/// wrote (`wrote`, its lines where `moved` puts them).
fn rank((row, line): &Stood, files: (&Files, &Files), moved: &Moved) -> usize {
    let above = |q: &usize| *q < row.unwrap_or(0);
    let same = |l: &[u8]| l == line;
    taken_out(same, files, moved).take_while(above).count()
}

/// The row an undo or a redo that wrote `wrote` over `read` gives back the
/// line `line` of a dependent of the rank `rank` on: of the lines with its
/// text that it wrote, those it filled from blank, which `moved` puts no
/// task line of `read` on (one it changed back to that text is not), the
/// `rank`-th.
fn back(
    line: &[u8],
    rank: usize,
    (read, wrote): (&Files, &Files),
    moved: &Moved,
) -> Option<usize> {
    let [r, w] = [read, wrote].map(|f| lines(&f[0]));
    let kept = |to: usize| {
        (0..r.len()).any(|q| !blank(r[q]) && at(moved, q) == Some(to))
    };
    (0..w.len())
        .filter(|&to| w[to] == line && !kept(to))
        .nth(rank)
}

/// Whether a line is blank, no task: it holds only spaces and tabs.
pub(super) fn blank(line: &[u8]) -> bool {
    line.iter().copied().all(is_gap)
}

/// Whether a write from the file `from` to `to` only took lines out: no
/// task line came or moved and no twin of one that went stands, so that a
/// line without a place is surely gone. A blank line is no task: only the
/// task lines count. `to` holds, in order, every line of `from` whose text
/// it holds, and no other.
pub(super) fn took_only(from: &[u8], to: &[u8]) -> bool {
    let [from, to] = [from, to].map(tasks);
    from.iter().filter(|l| to.contains(l)).eq(&to)
}

/// The task lines of a file, which hold no blank line.
fn tasks(file: &[u8]) -> Vec<&[u8]> {
    lines(file).into_iter().filter(|l| !blank(l)).collect()
}

/// Whether a write from the file `from` to `to` kept in their order the
/// task lines both hold, each where it first stands: a twin that comes or
/// goes moves none.
fn in_order([from, to]: [&[u8]; 2]) -> bool {
    fn firsts<'a>(file: &[&'a [u8]], other: &[&[u8]]) -> Vec<&'a [u8]> {
        let mut kept: Vec<&[u8]> = Vec::new();
        for l in file.iter().filter(|l| other.contains(l)) {
            if !kept.contains(l) {
                kept.push(l);
            }
        }
        kept
    }
    let [from, to] = [from, to].map(tasks);
    firsts(&from, &to) == firsts(&to, &from)
}

/// Whether a write from the file `from` to `to` put a task line on more
/// lines than it was.
fn came(from: &[u8], to: &[u8]) -> bool {
    let [from, to] = [from, to].map(tasks);
    to.iter().any(|l| count(&to, l) > count(&from, l))
}

/// Whether a write from the file `from` to `to` took a task line out, put a
/// line in, blank or not, and left one that stands on another row: the task
/// there may then be the one that went, edited.
fn slid([from, to]: [&[u8]; 2]) -> bool {
    let went = came(to, from);
    let [from, to] = [from, to].map(lines);
    let mut rest = from.iter();
    let put_in = !to.iter().all(|l| rest.any(|f| f == l));
    let mut rows = from.iter().enumerate();
    went && put_in && rows.any(|(r, l)| to.get(r) != Some(l) && to.contains(l))
}

/// How many of `lines` are `line`.
fn count(lines: &[&[u8]], line: &[u8]) -> usize {
    lines.iter().filter(|l| **l == line).count()
}

/// The line a write left on the row `to` of its lines `wrote`: blank past
/// the end, where a last line with no line break is put when it goes.
fn left_at<'a>(wrote: &[&'a [u8]], to: usize) -> &'a [u8] {
    wrote.get(to).copied().unwrap_or_default()
}

/// The row `moved` puts the row `r` on, if any.
fn at(moved: &Moved, r: usize) -> Option<usize> {
    moved.get(r).copied().flatten()
}

/// The line a write from `read` to `wrote` left of the dependent on `row`,
/// where `moved` puts it, when the write changed it. One it left alone is
/// not taken: an undo before it may have left it wrong. Nor is one of a
/// dependent out (its `line` blank): a key acts on no blank row, so a task
/// line there is another writer's, not the dependent's, and it stays out.
fn rewritten(
    moved: &Moved,
    (read, wrote): (&Files, &Files),
    (row, line): &Stood,
) -> Option<Vec<u8>> {
    let was = line_at(read, (0, (*row)?));
    let now = line_at(wrote, (0, at(moved, (*row)?)?));
    now.filter(|_| now != was && !blank(line))
        .map(<[u8]>::to_vec)
}

/// Takes `line` out of `rest`, when it is there.
fn take(rest: &mut Vec<&[u8]>, line: &[u8]) -> bool {
    let at = rest.iter().position(|l| *l == line);
    at.map(|at| rest.swap_remove(at)).is_some()
}

/// The rows of `read` whose line is `one` of those asked for and that a key
/// took out: blanked or taken out of what it wrote (`wrote`, its lines where
/// `moved` puts them).
fn taken_out<'a>(
    one: impl Fn(&[u8]) -> bool + 'a,
    (read, wrote): (&'a Files, &'a Files),
    moved: &'a Moved,
) -> impl Iterator<Item = usize> + 'a {
    let [r, w] = [read, wrote].map(|f| lines(&f[0]));
    (0..r.len()).filter(move |&q| {
        let out = || {
            let to = at(moved, q).and_then(|to| w.get(to));
            to.is_none_or(|l| blank(l))
        };
        one(r[q]) && out()
    })
}

/// A line of todo.txt a write left the same but for its `dep:` tags: its
/// row after, and the line as it was and as left.
type Redepped = (usize, [Vec<u8>; 2]);

/// Each line of todo.txt a write from `before` to `wrote` left the same
/// but for its `dep:` tags on the row `moved` puts its row on, that `keep`
/// keeps as it was and as left.
fn redepped(
    moved: &Moved,
    (before, wrote): (&Files, &Files),
    keep: impl Fn(&[u8], &[u8]) -> bool,
) -> Vec<Redepped> {
    let [b, w] = [before, wrote].map(|f| lines(&f[0]));
    let pair = |(r, was): (usize, &&[u8])| {
        let row = at(moved, r)?;
        let now = left_at(&w, row);
        let redepped = but_deps(was) == but_deps(now) && keep(was, now);
        redepped.then(|| (row, [was.to_vec(), now.to_vec()]))
    };
    b.iter().enumerate().filter_map(pair).collect()
}

/// The dependents the lines the list last put on the clipboard (`board`,
/// written `copies` times), and those still owed, hold after a key that
/// wrote `wrote` over `before`, as the list keeps them. A new clipboard
/// holds none. A paste that wrote (`pasted`) takes those it was given. A
/// write that takes a line out with a `dep:` on its id gives the dependents
/// it unlinked to that line, when it holds none that its step (an undo or a
/// redo by `way`) cut or took, the undo and redo stacks then `stacks` long,
/// the lines where `moved` put them.
pub(super) fn clip_after(
    clip: Clip,
    (pasted, (stacks, way), moved): (bool, Stacks, &Moved),
    (before, wrote): (&Files, &Files),
    (board, copies): (&[u8], usize),
) -> Clip {
    let mut gave = clip.gave;
    let (mut links, mut past) = (clip.links, clip.past);
    if clip.copies != copies {
        past.append(&mut links);
    }
    if pasted {
        gave.extend(taken(&mut links, (board, wrote), (stacks[0], moved)));
    }
    // the depth the step leaves that an undo turns, or a redo or a key
    let step = Some(stacks[0] + usize::from(way == Some(Way::Undo)));
    let owed = clip.owed.iter().map(|(l, _)| &l[..]);
    for line in board.split(|b| *b == b'\n').chain(owed) {
        let at =
            |l: &Links| l.line == line && [l.made, l.pasted].contains(&step);
        if !links.iter().any(at)
            && let Some(mut made) =
                unlinks(line, ((stacks, way), moved), (before, wrote), &gave)
        {
            made.known(&links);
            links.push(made);
        }
    }
    Clip {
        copies,
        links,
        gave,
        stacks,
        had: clip.had,
        dropped: clip.dropped,
        foreign: clip.foreign,
        lost: clip.lost,
        owed: clip.owed,
        past,
    }
}

/// What a paste [`given`] those of `links` takes: the paste is the last
/// to take them, and they may wait for its copies.
fn taken(
    links: &mut [Links],
    files: (&[u8], &Files),
    (now, moved): (usize, &Moved),
) -> Vec<Gave> {
    let put = given(links, files, (now, moved));
    for l in links.iter_mut().filter(|l| l.uncut()) {
        l.pasted = Some(now);
        let copies = put.iter().filter(|g| g.was.contains(&l.id));
        l.was.extend(copies.map(|g| g.id.clone()));
    }
    put
}

/// What a paste of the clipboard `board` that wrote `wrote` and left the
/// undo stack `now` deep gave each line it put in, of the dependents
/// `links` holds: the lines of `wrote` that `moved` puts none of the lines
/// before it on, in the order of the clipboard's.
fn given(
    links: &[Links],
    (board, wrote): (&[u8], &Files),
    (now, moved): (usize, &Moved),
) -> Vec<Gave> {
    let put = lines(&wrote[0]);
    let put = (put.iter().enumerate())
        .filter(|(row, _)| !moved.contains(&Some(*row)));
    let gave = |(line, (_, put)): (&[u8], (_, _))| {
        // this paste may have given the `dep:` back already
        let took = |l: &&Links| {
            let kept = |s: &Since| s.back.is_none_or(|d| d >= now);
            l.line == line && l.uncut() && l.since.iter().any(kept)
        };
        let ours: Vec<_> = links.iter().filter(took).collect();
        let ids = ours.iter().flat_map(|l| l.was.iter().chain([&l.id]));
        Some(Gave {
            id: Line::parse(put).tags().id?.to_vec(),
            paste: now,
            cut: ours.iter().filter_map(|l| l.made).max()?,
            was: ids.cloned().collect(),
        })
    };
    board
        .split(|b| *b == b'\n')
        .zip(put)
        .filter_map(gave)
        .collect()
}

/// The links a write left on the id of `line` when it took out a line with
/// that id, whatever its words are by then, and the `dep:` on it, the undo
/// and redo stacks then `stacks` long, the lines where `moved` put them;
/// none when it took out no such line or unlinked nothing. A line it
/// unlinked still stands: one that is blank after it was taken out too, as
/// no unlink may leave a line without text. An undo (`way`) undid a paste,
/// which took them from the cut `gave` says.
fn unlinks(
    line: &[u8],
    ((stacks, way), moved): (Stacks, &Moved),
    (before, wrote): (&Files, &Files),
    gave: &[Gave],
) -> Option<Links> {
    let id = Line::parse(line).tags().id?.to_vec();
    let has_id = |l: &[u8]| Line::parse(l).tags().id == Some(&id[..]);
    taken_out(has_id, (before, wrote), moved).next()?;
    let has = |line: &[u8]| Line::parse(line).tags().deps.contains(&&id[..]);
    let unlinked =
        |was: &[u8], now: &[u8]| has(was) && !has(now) && !blank(now);
    let pairs = Some(redepped(moved, (before, wrote), unlinked))
        .filter(|p| !p.is_empty())?;
    let undone = way == Some(Way::Undo);
    let ours = |g: &&Gave| g.paste == stacks[0] + 1 && g.id == id;
    let gave = gave.iter().find(ours).filter(|_| undone);
    if undone && gave.is_none() {
        return None;
    }
    let since = |(row, [was, left]): Redepped| {
        let row = Some(row);
        // as it was below the cut, as left at and above it
        let mut at = vec![(row, was); stacks[0]];
        at.push((row, left.clone()));
        Since {
            left,
            at,
            kept: Flags::default(),
            out: Flags::default(),
            brought: Vec::new(),
            rank: 0,
            text: Vec::new(),
            who: 0,
            maybe: None,
            back: None,
        }
    };
    Some(Links {
        line: line.to_vec(),
        id,
        since: pairs.into_iter().map(since).collect(),
        stacks,
        seen: wrote.clone(),
        was: gave.map_or_else(Vec::new, |g| g.was.clone()),
        made: Some(gave.map_or(stacks[0], |g| g.cut)),
        pasted: gave.map(|g| g.paste),
        floor: stacks[0].saturating_sub(usize::from(!undone)),
    })
}

/// The ids of the dependents a paste over `before` did not put back and
/// its message (`said`) does not say so of: each the lines of the clipboard
/// hold (`clip`) whose row in `before` holds it other than as the write
/// that unlinked it left it needs a clause on its id, one that is gone
/// too, but not one that waits for the id again.
/// No row holds it as it was while the clipboard keeps it: a write that
/// puts its `dep:` back with the line lets go of it, and none puts the
/// `dep:` back alone, as a `dep:` on an id no task has is refused.
pub(super) fn unrestored<'c>(
    clip: &'c Clip,
    said: &Message,
    before: &Files,
) -> Vec<&'c [u8]> {
    let mut missing = Vec::new();
    for id in clip.ids() {
        let each = clip.dependents(id);
        let lost = each.iter().filter(|d| !d.doubt && !clip.keeps(d, before));
        missing.extend(lost.map(|_| id));
    }
    for c in &said.clauses {
        if let Some((id, n)) = lost_by(c) {
            // one with nothing to put back may still be said, by its id
            let ours = clip.usable().any(|l| l.id == id.as_bytes());
            assert!(ours, "no dependent of {id} in the clipboard: {c:?}");
            for _ in 0..n {
                take(&mut missing, id.as_bytes());
            }
        } else {
            // `owed_held` reads the other
            let owes = c.kind == Kind::Owes;
            assert!(owes || c.kind.by() != By::Clip, "{c:?}");
        }
    }
    missing
}

/// The id a clause says dependents of are not given back, and how many it
/// counts; `dep:b not restored` counts none, as the clause before it does, nor
/// does a link left off, which its loop names ([`left_off`]).
fn lost_by(c: &Clause) -> Option<(&str, usize)> {
    match (&c.kind, &c.of) {
        (Kind::Gone(id, n) | Kind::ChangedSince(id, n), _) => {
            Some((id.as_str(), *n))
        }
        (Kind::Unrestored(id) | Kind::LeftOff(_, id), _) => {
            Some((id.as_str(), 0))
        }
        (Kind::Left, Some(id)) => Some((id.as_str(), 1)),
        _ => None,
    }
}

/// Checks that a paste counts no more dependents of an id lost than it
/// left without saying why: not one whose `dep:` it gave back, nor one that
/// held the link before it, but for one a write behind the list may not have
/// kept, which it may say changed since whatever its line holds.
pub(super) fn not_over(clip: &Clip, press: &Press<'_>, files: [&Files; 2]) {
    for id in clip.ids() {
        let left = |d: &&Dependent<'_>| {
            let (l, s) = (d.links, d.since);
            let had = l.line_in(s, files[0]).map_or_default(deps);
            let row = s.at(l.stacks[0]).0.and_then(|r| at(press.moved[0], r));
            let has = row.and_then(|r| line_at(files[1], (0, r))).map(deps);
            let given =
                has.is_some_and(|h| h.iter().any(|d| !had.contains(d)));
            let held = had.iter().any(|h| h == id);
            d.doubt || !given && (s.did(|f| f.unsure) || !held)
        };
        let left = clip.dependents(id).iter().filter(left).count();
        let lost = press.said.clauses.iter().filter_map(lost_by);
        let ours = lost.filter(|(i, _)| i.as_bytes() == id);
        let said: usize = ours.map(|(_, n)| n).sum();
        assert!(said <= left, "{said} lost of {left}: {}", press.name);
    }
}

/// Checks that each dependent a paste that wrote (`pasted`) says changed
/// since (`id`) is one a write behind the list may not have kept since the
/// cut ([`Since`]), whether the list read it or not; that each it says is
/// gone is ([`gone`]); and that it says gone of each surely gone
/// ([`gone_said`]).
pub(super) fn changed_since(
    clip: &Clip,
    press: &Press<'_>,
    (before, pasted): (&Files, bool),
) {
    for c in &press.said.clauses {
        let held = if let Kind::ChangedSince(id, n) = &c.kind {
            let each = clip.dependents(id.as_bytes());
            let unsure = |d: &&Dependent<'_>| d.since.did(|f| f.unsure);
            each.iter().filter(unsure).count() >= *n
        } else if let Kind::Gone(id, n) = &c.kind {
            gone(clip, id, before) >= *n
        } else {
            true
        };
        assert!(held, "not {:?}: {}", c.kind, press.name);
    }
    if pasted {
        gone_said(clip, press, before);
    }
}

/// Checks that a paste says gone of each dependent a write behind the list
/// surely took out ([`took_only`]), or the list's own key blanked and no
/// write behind it made unsure, where no task line stands.
fn gone_said(clip: &Clip, press: &Press<'_>, before: &Files) {
    let said = |id: &[u8]| {
        let gone = |c: &Clause| match lost_by(c) {
            Some((i, n)) if i.as_bytes() == id => {
                usize::from(matches!(c.kind, Kind::Gone(..))) * n
            }
            _ => 0,
        };
        press.said.clauses.iter().map(gone).sum::<usize>()
    };
    for id in clip.ids() {
        let sure = |d: &&Dependent<'_>| {
            let (l, s) = (d.links, d.since);
            let blanked = !s.did(|f| f.unsure) && blank(s.line(l.stacks[0]));
            (s.did(|f| f.gone) || blanked) && !l.stands(s, before)
        };
        let sure = clip.dependents(id).iter().filter(sure).count();
        assert!(said(id) >= sure, "gone unsaid: {}", press.name);
    }
}

/// How many dependents of `id` the clipboard holds are gone from the todo
/// file of `before`: no write behind the list having moved or changed it,
/// no task line stands where the list followed it and none holds its line,
/// but for one a write behind the list surely took out ([`took_only`]), as a
/// line that holds it is then a twin's.
pub(super) fn gone(clip: &Clip, id: &str, before: &Files) -> usize {
    let tasks = lines(&before[0]);
    let gone = |d: &&Dependent<'_>| {
        let (l, s) = (d.links, d.since);
        let line = s.line(l.stacks[0]);
        !s.did(|f| f.lost)
            && !l.stands(s, before)
            && (s.did(|f| f.gone) || blank(line) || !tasks.contains(&line))
    };
    let each = clip.dependents(id.as_bytes());
    each.iter().filter(gone).count()
}

/// Whether `press` is a paste.
fn pastes(press: &Press<'_>) -> bool {
    let paste = [Action::PasteBelow, Action::PasteAbove];
    press.aim.is_some_and(|a| paste.contains(&a))
}

/// Whether `press` is a paste that wrote.
fn pasted(press: &Press<'_>, [before, wrote]: [&Files; 2]) -> bool {
    pastes(press) && wrote != before
}

/// The ids of the task lines of `files`.
fn ids(files: &Files) -> Vec<Vec<u8>> {
    let lines = files.iter().flat_map(|f| f.split(|b| *b == b'\n'));
    lines
        .filter_map(|l| Some(Line::parse(l).tags().id?.to_vec()))
        .collect()
}

/// The ids the `dep:` tags of `line` name.
fn deps(line: &[u8]) -> Vec<Vec<u8>> {
    Line::parse(line)
        .tags()
        .deps
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect()
}

/// Whether `off` has the link of the line at `row` to the id `id`.
fn is_off(off: &[IdOn<'_>], row: usize, id: &[u8]) -> bool {
    off.iter()
        .any(|(at, on)| *at == (0, row) && on.as_bytes() == id)
}

/// Whether `said` has that the `dep:` on `id` is not restored.
fn told(said: &Message, id: &[u8]) -> bool {
    said.clauses
        .iter()
        .any(|c| matches!(&c.kind, Kind::Unrestored(i) if i.as_bytes() == id))
}

/// What a paste from `before` to `wrote`, its lines put where `moved`
/// says, left unlinked: the id of each line of the clipboard (`clip`) one
/// of whose dependents it found as the cut left it, waiting on no id the
/// paste added (the line's own, moved, or its copy's) after it, and the
/// message (`said`) says nothing of, nor says left off (`off`, by its line
/// and the id); each id no task holds that a `dep:`
/// the paste gave a line names; and each id a `dep:` it took off one named,
/// as a paste adds links alone.
pub(super) fn unrelinked(
    clip: &Clip,
    (said, off): (&Message, &[IdOn<'_>]),
    (before, wrote): (&Files, &Files),
    moved: &Moved,
) -> Vec<Vec<u8>> {
    let [had, holds] = [before, wrote].map(ids);
    let added = |dep: &Vec<u8>| holds.contains(dep) && !had.contains(dep);
    let waits = |l: &Links, s: &Since| {
        let row = s.at(l.stacks[0]).0.and_then(|r| at(moved, r));
        row.is_some_and(|r| {
            let line = line_at(wrote, (0, r));
            line.is_some_and(|l| deps(l).iter().any(added))
                || is_off(off, r, &l.id)
        })
    };
    // one a write behind the list may not have kept may be the one told
    let excused =
        |l: &Links, s: &Since| told(said, &l.id) && s.did(|f| f.unsure);
    let mut short: Vec<Vec<u8>> = (clip.usable())
        .filter(|l| {
            l.free().any(|s| {
                l.line_in(s, before).is_some_and(|line| s.as_left(line))
                    && !waits(l, s)
                    && !excused(l, s)
            })
        })
        .map(|l| l.id.clone())
        .collect();
    for (_, [was, now]) in redepped(moved, (before, wrote), |_, _| true) {
        let [was, now] = [was, now].map(|l| deps(&l));
        let dead = |d: &&Vec<u8>| !was.contains(d) && !holds.contains(d);
        short.extend(now.iter().filter(dead).cloned());
        short.extend(was.into_iter().filter(|d| !now.contains(d)));
    }
    short
}

/// The lines a paste that wrote `wrote` over `before` linked to a task it
/// put in though no line of the clipboard (`clip`) holds them as its
/// dependents: the person has the link, or took it off.
pub(super) fn unowed(
    clip: &Clip,
    files: (&Files, &Files),
    moved: &Moved,
) -> Vec<usize> {
    let [had, holds] = [files.0, files.1].map(ids);
    let given = |was: &[u8], now: &[u8]| {
        let was = deps(was);
        let mut new = deps(now).into_iter().filter(|d| !was.contains(d));
        new.any(|d| holds.contains(&d) && !had.contains(&d))
    };
    let owed: Vec<Option<usize>> = (clip.usable())
        .flat_map(|l| l.free().map(|s| s.at(l.stacks[0]).0))
        .collect();
    let owed = |row: usize| {
        let ours = owed.iter().flatten();
        ours.filter_map(|r| at(moved, *r)).any(|r| r == row)
    };
    let unsure = (clip.usable())
        .any(|l| l.free().any(|s| s.did(|f| f.unsure || f.gone)));
    let linked = redepped(moved, files, given).into_iter().map(|(r, _)| r);
    linked.filter(|r| !unsure && !owed(*r)).collect()
}

/// Checks that a paste says each dependent the clipboard holds (`clip`)
/// that it did not put back, and that each it says changed since did;
/// that it put back each it found as the cut left it, on ids a task holds,
/// and took no link off ([`unrelinked`]), but for those it says it left off
/// for a loop ([`left_off`]); and that it gave no other line a link
/// ([`unowed`]).
pub(super) fn unrestored_held(
    clip: &Clip,
    press: &Press<'_>,
    (files, now): ([&Files; 2], &Rows),
) {
    let off = left_off(press, now);
    let missing = unrestored(clip, &press.said, files[0]);
    let pasted = pasted(press, files);
    changed_since(clip, press, (files[0], pasted));
    not_over(clip, press, files);
    assert!(
        !pasted || missing.is_empty(),
        "not restored: {}",
        press.name
    );
    let moved = press.moved[0];
    let short =
        || unrelinked(clip, (&press.said, &off), (files[0], files[1]), moved);
    assert!(
        !pasted || short().is_empty(),
        "not relinked: {}",
        press.name
    );
    let over = || unowed(clip, (files[0], files[1]), moved);
    assert!(
        !pasted || over().is_empty(),
        "linked unasked: {}",
        press.name
    );
}

/// Follows what the clipboard holds over the key, which left the undo and
/// redo stacks `stacks` long and its lines where `press.moved` says.
pub(super) fn clip_held(
    mut clip: Clip,
    press: &Press<'_>,
    (before, wrote): (&Files, &Files),
    (board, stacks): (&Board, [usize; 2]),
) -> Clip {
    let pasted = !clip.foreign && pasted(press, [before, wrote]);
    let step = Turned::of(press.way(), clip.stacks, stacks);
    clip.gave.retain_mut(|g| {
        let through = |d| step.through(Some(d), stacks[0]);
        // a cut the history dropped stands for good
        g.cut = through(g.cut).unwrap_or(0);
        g.paste = through(g.paste).unwrap_or(0);
        g.paste > 0
    });
    for links in clip.links.iter_mut().chain(&mut clip.past) {
        links.follow(press.moved[0], (before, wrote), (stacks, press.way()));
    }
    let yanked = clip.copies != board.copies();
    let text = board.written().pop().unwrap_or_default();
    let mut clip = clip_after(
        clip,
        (pasted, (stacks, press.way()), press.moved[0]),
        (before, wrote),
        (&text, board.copies()),
    );
    if yanked {
        clip.had = had(&text, press.over, press.listed);
        (clip.dropped, clip.foreign) = (false, false);
    }
    clip
}

/// The tags lsty writes or acts on. A `file:` is the person's own text.
const OWN_TAGS: [&[u8]; 10] = [
    b"due", b"t", b"rec", b"pri", b"started", b"ended", b"owner", b"id",
    b"dep", b"wontdo",
];

/// The person's own text of `line` past every mark and date it starts with.
fn bare_words(line: &[u8]) -> Vec<Vec<u8>> {
    let mark = |w: &Vec<u8>| {
        matches!(w[..], [b'x'] | [b'(', b'A'..=b'Z', b')'])
            || w.len() == 10
                && w.iter().all(|b| b.is_ascii_digit() || *b == b'-')
    };
    own_words(line).into_iter().skip_while(mark).collect()
}

/// The person's own text of `line`.
fn own_words(line: &[u8]) -> Vec<Vec<u8>> {
    let line = Line::parse(line);
    let ours = |t: &TokenView<'_>| OWN_TAGS.iter().any(|k| t.is_tag(k));
    line.tokens()
        .filter(|t| !ours(t))
        .map(|t| t.text.to_vec())
        .collect()
}

/// The lines only a dropped step held, which would have given back the files
/// `back` for those it `left`: each text it took out that `now` has fewer
/// lines of than it read, but for one whose words a line it wrote has; and
/// whether it surely was: no line of `now` reads so, and none at all that it
/// left has them, past the marks and dates it starts with, which a step may
/// have written alone.
pub(super) fn lost<'s>(
    [back, left]: &'s [Files; 2],
    now: &Files,
) -> Vec<(&'s [u8], bool)> {
    let all = |f: &'s Files| -> Vec<&'s [u8]> {
        f.iter().flat_map(|f| lines(f)).collect()
    };
    let [was, is] = [back, left].map(all);
    let here: Vec<&[u8]> = now.iter().flat_map(|f| lines(f)).collect();
    let more = |line: &[u8], a: &[&[u8]], b: &[&[u8]]| {
        let [a, b] = [a, b].map(|f| f.iter().filter(|l| **l == line).count());
        a > b
    };
    let came = |line: &[u8]| {
        let words = own_words(line);
        (is.iter().filter(|l| more(l, &is, &was)))
            .any(|l| own_words(l) == words)
    };
    let stands = |line: &[u8]| {
        let words = bare_words(line);
        is.iter().any(|l| bare_words(l) == words)
    };
    (was.iter().copied())
        .filter(|l| !blank(l) && more(l, &was, &here) && more(l, &was, &is))
        .filter(|l| !came(l))
        .map(|l| (l, !stands(l) && !here.contains(&l)))
        .collect()
}

/// Checks a press over the clipboard (`board`), which an undo and a redo
/// leave as it is. One that dropped `step` says that a paste gives its text
/// when only it surely held some, over the files `now`, or when that of an
/// earlier one is still owed; no other press says so.
pub(super) fn owed_held(
    clip: &Clip,
    press: &Press<'_>,
    step: Option<&[Files; 2]>,
    (board, now): (&Board, &Files),
) {
    let name = press.name;
    let kept = !press.history() || clip.copies == board.copies();
    assert!(kept, "an undo or a redo wrote the clipboard: {name}");
    let told = press.said.clauses.iter().any(|c| c.kind == Kind::Owes);
    let Some(step) = step else {
        assert!(!told, "no step dropped: {name}");
        return;
    };
    let owes = lost(step, now).iter().any(|(_, sure)| *sure)
        || clip.owed.iter().any(|(_, sure)| *sure);
    assert!(told || !owes, "the text of a dropped step unsaid: {name}");
}

/// Of each line of `text`, copied from the rows `over` of the files the
/// list read (`listed`), the todo lines that were exactly it: 0 for a line
/// of the done file.
pub(super) fn had(text: &[u8], over: &[Spot], listed: &Files) -> Vec<usize> {
    let todo = lines(&listed[0]);
    let twins = |line: &[u8]| todo.iter().filter(|l| **l == line).count();
    (lines(text).into_iter().zip(over))
        .map(|(line, at)| if at.0 == 0 { twins(line) } else { 0 })
        .collect()
}

/// What `RETYPE` types back of the clipboard of `side`, if anything.
pub(super) fn retyped(side: &Side) -> Option<String> {
    let text = side.board.read().unwrap_or_default();
    let todo = side.files()[0].clone();
    let id = |l: &[u8]| Line::parse(l).tags().id.map(<[u8]>::to_vec);
    let held: Vec<_> = todo.split(|b| *b == b'\n').filter_map(id).collect();
    let mut lines = text.split(|b| *b == b'\n');
    let free = lines.find(|l| id(l).is_some_and(|i| !held.contains(&i)))?;
    Some(lossy(free))
}

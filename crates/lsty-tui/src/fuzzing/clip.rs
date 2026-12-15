//! The dependents the lines of the clipboard hold since the write that
//! unlinked them, and the clauses a paste says of those it did not put back.

use std::cmp::Ordering;

use lsty_core::{clip::Pasteboard, keys::Action, todotxt::Line};

use super::{
    Files, Press, Side, Spot, but_deps,
    claims::{lines, rows_kept, twins},
    line_at,
    said::{By, Kind, Message},
};
use crate::{history::Way, test_util::Board};

/// The step byte that types back, with `Go`, the first line of the
/// clipboard whose `id:` no line of the todo file holds: the person putting
/// back by hand what they cut. With none, it is the key of `KEYS` it picks.
/// No seed held it.
pub(super) const RETYPE: u8 = 0xE0;

/// The dependents the lines of the clipboard hold, as the list keeps them:
/// how many times the clipboard was written, and the lines that hold some.
#[derive(Clone, Default)]
pub(super) struct Clip {
    copies: usize,
    pub(super) links: Vec<Links>,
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
/// the last key left; and the depth of the undo stack that write left,
/// below which no step holds where a dependent stood.
#[derive(Clone)]
pub(super) struct Links {
    line: Vec<u8>,
    id: Vec<u8>,
    pub(super) since: Vec<Since>,
    stacks: [usize; 2],
    seen: Files,
    made: usize,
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
pub(super) struct Since {
    pub(super) left: Vec<u8>,
    at: Vec<Stood>,
    lost: bool,
}

impl Links {
    /// The line of `files` the dependent `s` stands on, if any.
    fn line_in<'f>(&self, s: &Since, files: &'f Files) -> Option<&'f [u8]> {
        s.at(self.stacks[0]).0.and_then(|r| line_at(files, (0, r)))
    }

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
        let moved = rows_kept((&self.seen[0], &read[0]));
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
    /// at that depth ([`Since::stepped`]), but an undo below the write that
    /// unlinked them, which moves them as any key does. One the list
    /// refused as its lines changed popped its step and wrote nothing, the
    /// stacks shorter by it (one refused for an id left them as they were):
    /// the dependent's line after the step goes, that of an undo at the
    /// depth now, that of a redo one deeper.
    pub(super) fn follow(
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
        let keyed = way.is_none() || !refused && stacks[0] < self.made;
        for since in &mut self.since {
            if keyed {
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

/// Whether a dependent's line is blank: a delete left nothing of it.
fn blank(line: &[u8]) -> bool {
    line.trim_ascii().is_empty()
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

/// The lines of todo.txt in `a` that `b` does not have as often.
fn lines_not_in(a: &Files, b: &Files) -> Vec<Vec<u8>> {
    let mut rest: Vec<&[u8]> = b[0].split(|b| *b == b'\n').collect();
    let mut out = Vec::new();
    for l in a[0].split(|b| *b == b'\n') {
        if !take(&mut rest, l) {
            out.push(l.to_vec());
        }
    }
    out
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

/// The lines a write from `a` to `b` changed in their `dep:` tags alone,
/// each as it was and as left.
fn relinked(a: &Files, b: &Files) -> Vec<[Vec<u8>; 2]> {
    let mut left = lines_not_in(b, a);
    let mut pairs = Vec::new();
    for was in lines_not_in(a, b) {
        let at = left.iter().position(|l| but_deps(l) == but_deps(&was));
        pairs.extend(at.map(|at| [was.clone(), left.swap_remove(at)]));
    }
    pairs
}

/// The dependents the lines of the clipboard (`board`, written `copies`
/// times) hold after a key that wrote `wrote` over `before`, as the list
/// keeps them. A new clipboard, or a paste that wrote (`pasted`), holds
/// none. A write that puts a line of it back with a `dep:` on its id lets
/// go of that line's; one that takes a line out with a `dep:` on its id
/// gives the dependents it unlinked to that line, when it holds none,
/// the undo and redo stacks then `stacks` long, the lines where `moved`
/// put them.
pub(super) fn clip_after(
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
                made: stacks[0],
            });
        }
    }
    Clip { copies, links }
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
    let kept = |l: &Links, s: &Since| {
        l.line_in(s, before).is_some_and(|line| {
            let waits = Line::parse(line).tags().deps.contains(&&l.id[..]);
            line == s.left || waits
        })
    };
    let mut missing: Vec<&[u8]> = (clip.links.iter())
        .flat_map(|l| {
            let lost = l.since.iter().filter(|s| !kept(l, s));
            lost.map(|_| l.id.as_slice())
        })
        .collect();
    for c in &said.clauses {
        if let Kind::Unrestored(id) | Kind::Closes(id) = &c.kind {
            // one with nothing to put back may still be said, by its id
            let ours = clip.links.iter().any(|l| l.id == id.as_bytes());
            assert!(ours, "no dependent of {id} in the clipboard: {c:?}");
            take(&mut missing, id.as_bytes());
        } else if !matches!(c.kind, Kind::ChangedSince(_)) {
            assert!(c.kind.by() != By::Clip, "{c:?}");
        }
    }
    missing
}

/// Checks that each dependent a paste says changed since (`id`) is one a
/// write behind the list moved or took out, which the key ran over unread:
/// one the list read as gone, or that its keys left a blank line, is gone.
fn changed_since(clip: &Clip, press: &Press<'_>, before: &Files) {
    let stale = press.listed != before;
    let changed = |l: &Links| {
        let blank = |s| l.line_in(s, before).is_some_and(blank);
        l.since.iter().any(|s| s.lost && !blank(s))
    };
    for c in &press.said.clauses {
        if let Kind::ChangedSince(id) = &c.kind {
            let held = stale && clip.of(Some(id)).any(changed);
            assert!(held, "not changed since: {id}: {}", press.name);
        }
    }
}

/// Whether `press` is a paste that wrote.
fn pasted(press: &Press<'_>, [before, wrote]: [&Files; 2]) -> bool {
    let paste = [Action::PasteBelow, Action::PasteAbove];
    press.aim.is_some_and(|a| paste.contains(&a)) && wrote != before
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

/// What a paste from `before` to `wrote`, its lines put where `moved`
/// says, left unlinked: the id of each line of the clipboard (`clip`) one
/// of whose dependents it found as the cut left it, waiting on no id the
/// paste added (the line's own, moved, or its copy's) after it, and the
/// message (`said`) says nothing of; and each id no task holds that a
/// `dep:` the paste gave a line names.
pub(super) fn unrelinked(
    clip: &Clip,
    said: &Message,
    (before, wrote): (&Files, &Files),
    moved: &Moved,
) -> Vec<Vec<u8>> {
    let [had, holds] = [before, wrote].map(ids);
    let added = |dep: &Vec<u8>| holds.contains(dep) && !had.contains(dep);
    let told = |id: &[u8]| {
        said.clauses.iter().any(|c| {
            let (Kind::Unrestored(i) | Kind::Closes(i)) = &c.kind else {
                return false;
            };
            i.as_bytes() == id
        })
    };
    let waits = |l: &Links, s: &Since| {
        let row = s.at(l.stacks[0]).0.and_then(|r| at(moved, r));
        let line = row.and_then(|r| line_at(wrote, (0, r)));
        line.is_some_and(|l| deps(l).iter().any(added))
    };
    let mut short: Vec<Vec<u8>> = (clip.links.iter())
        .filter(|l| !told(&l.id))
        .filter(|l| {
            l.since.iter().any(|s| {
                l.line_in(s, before) == Some(&s.left[..]) && !waits(l, s)
            })
        })
        .map(|l| l.id.clone())
        .collect();
    for [was, now] in relinked(before, wrote) {
        let [was, now] = [was, now].map(|l| deps(&l));
        let dead = now.into_iter().filter(|d| !was.contains(d));
        short.extend(dead.filter(|d| !holds.contains(d)));
    }
    short
}

/// Checks that a paste says each dependent the clipboard holds (`clip`)
/// that it did not put back, and that each it says changed since did;
/// and that it put back each it found as the cut left it, on ids a task
/// holds ([`unrelinked`]).
pub(super) fn unrestored_held(
    clip: &Clip,
    press: &Press<'_>,
    files: [&Files; 2],
) {
    let missing = unrestored(clip, &press.said, files[0]);
    changed_since(clip, press, files[0]);
    let pasted = pasted(press, files);
    assert!(
        !pasted || missing.is_empty(),
        "not restored: {}",
        press.name
    );
    let moved = press.moved[0];
    let short = || unrelinked(clip, &press.said, (files[0], files[1]), moved);
    assert!(
        !pasted || short().is_empty(),
        "not relinked: {}",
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
    let pasted = pasted(press, [before, wrote]);
    for links in &mut clip.links {
        let moved = press.moved[0];
        links.follow(moved, (before, wrote), (stacks, press.way()));
    }
    let text = board.read().unwrap_or_default();
    let board = (&text[..], board.copies());
    clip_after(
        clip,
        (pasted, stacks, press.moved[0]),
        (before, wrote),
        board,
    )
}

/// What `RETYPE` types back of the clipboard of `side`, if anything.
pub(super) fn retyped(side: &Side) -> Option<String> {
    let text = side.board.read().unwrap_or_default();
    let todo = side.files()[0].clone();
    let id = |l: &[u8]| Line::parse(l).tags().id.map(<[u8]>::to_vec);
    let held: Vec<_> = todo.split(|b| *b == b'\n').filter_map(id).collect();
    let mut lines = text.split(|b| *b == b'\n');
    let free = lines.find(|l| id(l).is_some_and(|i| !held.contains(&i)))?;
    Some(String::from_utf8_lossy(free).into_owned())
}

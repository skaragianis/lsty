//! The mapping from the lines of one reading to those of the next.

use std::collections::{HashMap, HashSet};

use super::diff::common_pairs;
use crate::todotxt::Line;

/// Maps each line of `old` to its place in `new`.
///
/// Entry `i` is the index in `new`, or `None` when line `i` has no
/// partner, that is, when it changed or is gone. No index of `new` is
/// the partner of two lines, and a partner has the same text.
pub fn remap<A, B>(old: &[A], new: &[B]) -> Vec<Option<usize>>
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let (mut mapping, taken) = common(old, new);
    follow_unique(old, new, &mut mapping, &taken);
    mapping
}

/// The lines the two hold in common, in order: each line of `old` to its
/// place in `new`, and which places of `new` are so taken.
fn common<A, B>(old: &[A], new: &[B]) -> (Vec<Option<usize>>, Vec<bool>)
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let mut mapping = vec![None; old.len()];
    let mut taken = vec![false; new.len()];
    for (i, j) in common_pairs(old, new) {
        mapping[i] = Some(j);
        taken[j] = true;
    }
    (mapping, taken)
}

/// Reports where line `i` of `old` is in `new`.
///
/// `None` means the line changed: it has no partner, or `i` is not a
/// line of `old`. It agrees with [`remap`] for every index.
pub fn follow<A, B>(old: &[A], new: &[B], i: usize) -> Option<usize>
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    remap(old, new).get(i).copied().flatten()
}

/// Where the lines of one reading stand in the next, for an action aimed
/// at them from the first, which takes no line for another.
#[derive(Debug)]
pub struct Kept {
    /// Entry `i` is the place of line `i` of `old`, `None` when it changed
    /// or went, or when the count of its text differs between the two, so
    /// that it cannot be told from a twin. Every entry is `None` when the
    /// file was reordered: a line both hold could not be kept in order. A
    /// blank line is no task, and moving one reorders nothing.
    pub lines: Vec<Option<usize>>,
    /// Whether the change only took lines out: it added no task line, no
    /// twin of a line that went stands, and it reordered nothing. A line
    /// without a place is then surely gone.
    pub took_only: bool,
}

/// Maps each line of `old` to its place in `new` for an action aimed at it
/// from `old`, and tells whether the change only took lines out ([`Kept`]).
pub fn kept<A, B>(old: &[A], new: &[B]) -> Kept
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let (mapping, taken) = common(old, new);
    sort(old, new, mapping, &taken).0
}

/// One diff of a file, read both ways: the [`remap`] of its lines, their
/// [`kept`], and the texts the diff left unpaired.
pub struct Read<'a> {
    /// Where each line went, as [`remap`] has it.
    pub plain: Vec<Option<usize>>,
    /// Where each line stands for an action, as [`kept`] has it.
    pub kept: Kept,
    /// What the diff left unpaired.
    pub changed: Changed<'a>,
}

/// The texts of one file that a diff left unpaired: those that `went` from
/// old lines and `came` to new ones, and the `twins`, texts of lines the
/// diff paired that [`kept`] does not keep.
pub struct Changed<'a> {
    went: HashSet<&'a [u8]>,
    came: HashSet<&'a [u8]>,
    twins: Vec<&'a [u8]>,
    /// Whether [`kept`] found the file reordered, so that it keeps no
    /// line and the twins are still to be told.
    reordered: bool,
}

/// The old and the new lines of a file.
pub type Sides<'a, A> = (&'a [A], &'a [A]);

/// Reads each changed file, `(old, new)`, with one diff. Every diff and
/// its [`remap`] are made before any set of [`Changed`] is built, and the
/// [`kept`] mapping is the diff's own pairs taken from the remap, so the
/// sets of the two files never live beside a diff still to be made.
pub fn read_both<A: AsRef<[u8]>>(
    files: [Option<Sides<'_, A>>; 2],
) -> [Option<Read<'_>>; 2] {
    let plains = files.map(|file| {
        file.map(|(old, new)| {
            let (mut plain, taken) = common(old, new);
            follow_unique(old, new, &mut plain, &taken);
            (old, new, plain, taken)
        })
    });
    plains.map(|file| {
        file.map(|(old, new, plain, taken)| {
            let paired = |m: &Option<usize>| m.filter(|&j| taken[j]);
            let mapping = plain.iter().map(paired).collect();
            let (kept, mut changed) = sort(old, new, mapping, &taken);
            if changed.reordered {
                let both = changed.went.intersection(&changed.came).copied();
                let lines = old.iter().zip(&plain);
                let paired_lines = lines.filter(|(_, m)| paired(m).is_some());
                let twins =
                    both.chain(paired_lines.map(|(line, _)| line.as_ref()));
                changed.twins = twins.collect();
            }
            Read {
                plain,
                kept,
                changed,
            }
        })
    })
}

/// The texts that the edit changed lines of on both sides, none blank:
/// texts an old line held that [`kept`] does not keep, and a new line
/// held that no old line lands on, over both files. Within a file that is
/// its twins; across the two, what went from one file and came to the
/// other. The went sets are filtered in place, so no text is hashed anew.
pub fn moved(files: [Option<Changed<'_>>; 2]) -> HashSet<&[u8]> {
    let blank = Line::is_blank_text;
    match files {
        [Some(todo), Some(done)] => {
            let mut moved = todo.went;
            moved.retain(|l| done.came.contains(l) && !blank(l));
            drop(done.came);
            let mut back = done.went;
            back.retain(|l| todo.came.contains(l) && !blank(l));
            drop(todo.came);
            moved.extend(back);
            let twins = todo.twins.into_iter().chain(done.twins);
            moved.extend(twins.filter(|l| !blank(l)));
            moved
        }
        [Some(one), None] | [None, Some(one)] => {
            one.twins.into_iter().filter(|l| !blank(l)).collect()
        }
        [None, None] => HashSet::new(),
    }
}

/// Keeps the lines of `mapping` that can be told from a twin (see
/// [`kept`]), and tells what the diff left unpaired.
fn sort<'a, A, B>(
    old: &'a [A],
    new: &'a [B],
    mut mapping: Vec<Option<usize>>,
    taken: &[bool],
) -> (Kept, Changed<'a>)
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let went: HashSet<&[u8]> = old
        .iter()
        .zip(&mapping)
        .filter(|(_, m)| m.is_none())
        .map(|(line, _)| line.as_ref())
        .collect();
    let came: HashSet<&[u8]> = new
        .iter()
        .zip(taken)
        .filter(|(_, t)| !**t)
        .map(|(line, _)| line.as_ref())
        .collect();
    let mut twins = Vec::new();
    let reordered = went
        .intersection(&came)
        .any(|line| !Line::is_blank_text(line));
    let kept = if reordered {
        Kept {
            lines: vec![None; old.len()],
            took_only: false,
        }
    } else {
        let task_came = came.iter().any(|line| !Line::is_blank_text(line));
        let mut stood = false;
        for (line, slot) in old.iter().zip(&mut mapping) {
            let text = line.as_ref();
            if went.contains(text) || came.contains(text) {
                stood |= unpair(slot, text, &mut twins);
            }
        }
        Kept {
            lines: mapping,
            took_only: !task_came && !stood,
        }
    };
    let changed = Changed {
        went,
        came,
        twins,
        reordered,
    };
    (kept, changed)
}

/// Takes the partner of a line whose text went from a line or came to one,
/// as a twin cannot be told from it; whether a task so stands, whose text
/// joins `twins`.
#[cold]
#[inline(never)]
fn unpair<'a>(
    slot: &mut Option<usize>,
    text: &'a [u8],
    twins: &mut Vec<&'a [u8]>,
) -> bool {
    let task = slot.take().is_some() && !Line::is_blank_text(text);
    if task {
        twins.push(text);
    }
    task
}

/// Maps a line the diff left alone when its text is unmapped exactly
/// once on each side.
fn follow_unique<A, B>(
    old: &[A],
    new: &[B],
    mapping: &mut [Option<usize>],
    taken: &[bool],
) where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let mut old_count: HashMap<&[u8], usize> = HashMap::new();
    for (line, _) in
        old.iter().zip(mapping.iter()).filter(|(_, m)| m.is_none())
    {
        *old_count.entry(line.as_ref()).or_default() += 1;
    }

    // First index and count of each unmapped text of `new`.
    let mut new_at: HashMap<&[u8], (usize, usize)> = HashMap::new();
    for (j, line) in new.iter().enumerate().filter(|(j, _)| !taken[*j]) {
        new_at.entry(line.as_ref()).or_insert((j, 0)).1 += 1;
    }

    for (line, slot) in old.iter().zip(mapping.iter_mut()) {
        if slot.is_some() {
            continue;
        }
        let text = line.as_ref();
        if old_count.get(text) != Some(&1) {
            continue;
        }
        if let Some(&(only, 1)) = new_at.get(text) {
            *slot = Some(only);
        }
    }
}

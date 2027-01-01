//! The mapping from the lines of one reading to those of the next.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

use super::diff::common_pairs;
use crate::todotxt::{FEW, Line};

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
    let mut common = common(old, new);
    follow_unique(old, new, &mut common);
    common.mapping
}

/// The lines two lists hold in common, in order.
struct Common {
    /// Each line of the old list to its place in the new one.
    mapping: Vec<Option<usize>>,
    /// Which places of the new list are so taken.
    taken: Vec<bool>,
    /// Whether a task line without a partner may have its text on another
    /// in the other list.
    crossed: bool,
}

fn common<A, B>(old: &[A], new: &[B]) -> Common
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let mut mapping = vec![None; old.len()];
    let mut taken = vec![false; new.len()];
    let crossed = common_pairs(old, new, |i, j| {
        mapping[i] = Some(j);
        taken[j] = true;
    });
    Common {
        mapping,
        taken,
        crossed,
    }
}

/// The texts of the lines that have no partner, as `paired` tells of each.
fn alone<A: AsRef<[u8]>>(
    lines: &[A],
    paired: impl Iterator<Item = bool> + Clone,
) -> impl Iterator<Item = &[u8]> + Clone {
    let lines = lines.iter().zip(paired).filter(|(_, paired)| !paired);
    lines.map(|(line, _)| line.as_ref())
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
#[derive(Debug, PartialEq, Eq)]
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
    /// The lines with a place that may as well stand elsewhere, in order:
    /// see [`doubtful`].
    doubted: Vec<usize>,
}

impl Kept {
    /// Whether line `i` of `old`, which has a place, may as well be another
    /// there, so that nothing a step took from it may go back on it.
    pub fn doubts(&self, i: usize) -> bool {
        self.doubted.binary_search(&i).is_ok()
    }
}

/// The lines of `old` that may as well stand elsewhere than `mapping` has
/// them: next to one, between the lines that stand, a task went on one side
/// and a line as surely came on the other. The one that went may have got
/// its text, and it the text of the one that came. Lines of one text count
/// as one, unless between them it went the other way than above them.
fn doubtful<A, B>(
    old: &[A],
    new: &[B],
    mapping: &[Option<usize>],
) -> Vec<usize>
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let mut doubted = Vec::new();
    // the lines that count as one, and what became of those above them
    let (mut run, mut above) = (0, Ordering::Equal);
    // below the last line that stands, in each list
    let (mut line, mut row) = (0, 0);
    let stand = mapping.iter().enumerate();
    let stand = stand.filter_map(|(i, at)| Some((i, (*at)?)));
    for (i, at) in stand.chain([(old.len(), new.len())]) {
        let between = came(
            old.get(line..i).unwrap_or_default(),
            new.get(row..at).unwrap_or_default(),
        );
        (line, row) = (i + 1, at + 1);
        if above.is_eq() {
            (run, above) = (i, between);
            continue;
        }
        let text = |i: usize| old.get(i).map(AsRef::as_ref);
        let turned = between == above.reverse();
        if !turned && text(run) == text(i) {
            continue;
        }
        if turned {
            let stands =
                |i: &usize| mapping.get(*i).is_some_and(Option::is_some);
            doubted.extend((run..i).filter(stands));
        }
        (run, above) = (i, between);
    }
    doubted
}

/// Whether more lines came than went where `old` was and `new` is, or fewer,
/// a task among them.
fn came<A: AsRef<[u8]>, B: AsRef<[u8]>>(old: &[A], new: &[B]) -> Ordering {
    fn tasks<A: AsRef<[u8]>>(lines: &[A]) -> usize {
        let task = |l: &&A| !Line::is_blank_text(l.as_ref());
        lines.iter().filter(task).count()
    }
    let came = new.len().cmp(&old.len());
    if came.is_lt() && tasks(new) >= tasks(old) {
        return Ordering::Equal;
    }
    came
}

/// Maps each line of `old` to its place in `new` for an action aimed at it
/// from `old`, and tells whether the change only took lines out ([`Kept`]).
pub fn kept<A, B>(old: &[A], new: &[B]) -> Kept
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let Common {
        mapping,
        taken,
        crossed,
    } = common(old, new);
    told_apart(old, new, mapping, (&taken, crossed))
}

/// The [`kept`] of two lists from what they hold in common: its `mapping`,
/// and its `taken` and `crossed`.
fn told_apart<A, B>(
    old: &[A],
    new: &[B],
    mapping: Vec<Option<usize>>,
    (taken, crossed): (&[bool], bool),
) -> Kept
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    if crossed {
        return sort(old, new, mapping, taken).0;
    }
    let went = alone(old, mapping.iter().map(Option::is_some));
    let came = alone(new, taken.iter().copied());
    let task_came = came.clone().any(|line| !Line::is_blank_text(line));
    let changed = went.chain(came);
    let paired = old.iter().zip(&mapping).filter(|(_, m)| m.is_some());
    // The texts are looked for among the fewer.
    let few = taken.iter().filter(|t| **t).count() < changed.clone().count();
    let twins: HashSet<_> = if few {
        let paired: HashSet<_> =
            runs(paired.map(|(l, _)| l.as_ref())).collect();
        let few = paired.len() <= FEW / 2;
        runs(changed).filter(|l| holds(&paired, l, few)).collect()
    } else {
        runs(changed).collect()
    };
    keep((old, new), mapping, &[&twins], task_came).0
}

/// The [`remap`] of the lines of `old` and their [`kept`], from one diff.
pub fn remap_and_kept<A, B>(old: &[A], new: &[B]) -> (Vec<Option<usize>>, Kept)
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let mut common = common(old, new);
    let (taken, crossed) = (&common.taken, common.crossed);
    let kept = told_apart(old, new, common.mapping.clone(), (taken, crossed));
    follow_unique(old, new, &mut common);
    (common.mapping, kept)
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
            let mut common = common(old, new);
            follow_unique(old, new, &mut common);
            (old, new, common.mapping, common.taken)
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
    mapping: Vec<Option<usize>>,
    taken: &[bool],
) -> (Kept, Changed<'a>)
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let went: HashSet<_> =
        runs(alone(old, mapping.iter().map(Option::is_some))).collect();
    let came: HashSet<_> = runs(alone(new, taken.iter().copied())).collect();
    let reordered = went
        .intersection(&came)
        .any(|line| !Line::is_blank_text(line));
    let (kept, twins) = if reordered {
        let kept = Kept {
            lines: vec![None; old.len()],
            took_only: false,
            doubted: Vec::new(),
        };
        (kept, Vec::new())
    } else {
        let task_came = came.iter().any(|line| !Line::is_blank_text(line));
        keep((old, new), mapping, &[&went, &came], task_came)
    };
    let changed = Changed {
        went,
        came,
        twins,
        reordered,
    };
    (kept, changed)
}

/// `lines` with each run of one text as one: blank lines often come many in
/// a row, as an archive leaves one for each line it took.
fn runs<'a>(
    lines: impl Iterator<Item = &'a [u8]>,
) -> impl Iterator<Item = &'a [u8]> {
    let mut last = None;
    lines.filter(move |&line| last.replace(line) != Some(line))
}

/// Whether `text` is among `texts`; where they are `few`, a hash of it costs
/// more than to compare each.
fn holds(texts: &HashSet<&[u8]>, text: &[u8], few: bool) -> bool {
    if few {
        texts.iter().any(|t| *t == text)
    } else {
        texts.contains(text)
    }
}

/// The lines of `mapping`, less those whose text is among `changed`, and
/// the texts of the tasks among those. `task_came`: the change added one.
fn keep<'a, A: AsRef<[u8]>, B: AsRef<[u8]>>(
    (old, new): (&'a [A], &[B]),
    mut mapping: Vec<Option<usize>>,
    changed: &[&HashSet<&[u8]>],
    task_came: bool,
) -> (Kept, Vec<&'a [u8]>) {
    let (mut twins, mut stood) = (Vec::new(), false);
    let few = changed.iter().all(|texts| texts.len() <= FEW / 2);
    let differs =
        empty_once(|text| changed.iter().any(|texts| holds(texts, text, few)));
    for (line, slot) in old.iter().zip(&mut mapping) {
        let text = line.as_ref();
        if differs(text) {
            stood |= unpair(slot, text, &mut twins);
        }
    }
    let kept = Kept {
        doubted: doubtful(old, new, &mapping),
        lines: mapping,
        took_only: !task_came && !stood,
    };
    (kept, twins)
}

/// How many of `lines` have each text; the empty ones are hashed once.
fn counts<'a>(
    lines: impl Iterator<Item = &'a [u8]>,
) -> HashMap<&'a [u8], usize> {
    let mut count: HashMap<&[u8], usize> = HashMap::new();
    let mut empty = 0;
    for text in lines {
        if text.is_empty() {
            empty += 1;
        } else {
            *count.entry(text).or_default() += 1;
        }
    }
    if empty > 0 {
        count.insert(&[], empty);
    }
    count
}

/// `asked` of a text, where the answer for an empty one is found once.
fn empty_once(asked: impl Fn(&[u8]) -> bool) -> impl Fn(&[u8]) -> bool {
    let empty = asked(b"");
    move |text| {
        if text.is_empty() { empty } else { asked(text) }
    }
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
/// once on each side, which a task's is only when they are `crossed`.
fn follow_unique<A, B>(old: &[A], new: &[B], common: &mut Common)
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let Common {
        mapping,
        taken,
        crossed,
    } = common;
    let both = |line: &[u8]| *crossed || Line::is_blank_text(line);
    let left = alone(old, mapping.iter().map(Option::is_some));
    let old_count = counts(left.filter(|l| both(l)));
    if !old_count.values().any(|&n| n == 1) {
        return;
    }
    let once = empty_once(|text| old_count.get(text) == Some(&1));

    // First index and count of each unmapped text of `new`.
    let mut new_at: HashMap<&[u8], (usize, usize)> = HashMap::new();
    let left = new.iter().map(AsRef::as_ref).zip(taken.iter()).enumerate();
    for (j, (line, _)) in left.filter(|(_, (l, taken))| !**taken && both(l)) {
        new_at.entry(line).or_insert((j, 0)).1 += 1;
    }

    let left = old.iter().map(AsRef::as_ref).zip(mapping);
    for (line, slot) in left.filter(|(l, slot)| slot.is_none() && once(l)) {
        if let Some(&(only, 1)) = new_at.get(line) {
            *slot = Some(only);
        }
    }
}

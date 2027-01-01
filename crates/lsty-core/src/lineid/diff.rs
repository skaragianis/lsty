//! A Myers line diff in linear space: a longest common subsequence.

use std::collections::HashSet;

use crate::todotxt::{FEW, Line};

/// Tells `keep` the lines of `a` and `b` a shortest edit script keeps, as
/// their indexes in the two, in increasing order. Gives whether it may have
/// left a task line on each side with one text: it left some on each that
/// the other list holds too.
///
/// A blank line is no task, so the pairs are made task lines first: the
/// common start and end are kept at once, and the search runs over the
/// task lines of the middle that both sides hold. Blank lines pair after
/// that, only within a gap between two task pairs (or an end), so that a
/// blank line never costs a task line its partner. Which of several equal
/// lines pairs can differ from a search over every line.
pub(super) fn common_pairs<A, B>(
    a: &[A],
    b: &[B],
    mut keep: impl FnMut(usize, usize),
) -> bool
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let (prefix, suffix) = common_affixes(a, b);
    (0..prefix).for_each(|i| keep(i, i));

    let (end_a, end_b) = (a.len() - suffix, b.len() - suffix);
    if prefix == end_a || prefix == end_b {
        // lines only came or only went
        (0..suffix).for_each(|i| keep(end_a + i, end_b + i));
        return false;
    }
    let (old, new) = shared(&a[prefix..end_a], &b[prefix..end_b], prefix);
    let pairs = Differ::pairs(&old.lines, &new.lines);

    let mut at = (prefix, prefix);
    for &(i, j) in &pairs {
        let (i, j) = (old.index[i], new.index[j]);
        pair_blanks(&a[at.0..i], &b[at.1..j], at, &mut keep);
        keep(i, j);
        at = (i + 1, j + 1);
    }
    pair_blanks(&a[at.0..end_a], &b[at.1..end_b], at, &mut keep);

    (0..suffix).for_each(|i| keep(end_a + i, end_b + i));
    old.lines.len() > pairs.len() && new.lines.len() > pairs.len()
}

/// Pairs the blank lines of one gap, which starts at `at` in the two
/// lists, as a longest common subsequence of them.
fn pair_blanks<A: AsRef<[u8]>, B: AsRef<[u8]>>(
    gap_a: &[A],
    gap_b: &[B],
    at: (usize, usize),
    keep: &mut impl FnMut(usize, usize),
) {
    if gap_a.is_empty() || gap_b.is_empty() {
        return;
    }
    // Blank lines of one text pair in order, which needs no search.
    let first = blank_lines(gap_a, at.0).next().map(|(_, l)| l);
    let one = blank_lines(gap_a, at.0).all(|(_, l)| Some(l) == first)
        && blank_lines(gap_b, at.1).all(|(_, l)| Some(l) == first);
    if one {
        let pair = blank_lines(gap_a, at.0).zip(blank_lines(gap_b, at.1));
        pair.for_each(|((i, _), (j, _))| keep(i, j));
        return;
    }
    let (old, new) = (blanks(gap_a, at.0), blanks(gap_b, at.1));
    for (i, j) in Differ::pairs(&old.lines, &new.lines) {
        keep(old.index[i], new.index[j]);
    }
}

/// The blank lines of `gap` with their indexes shifted by `from`.
fn blank_lines<L: AsRef<[u8]>>(
    gap: &[L],
    from: usize,
) -> impl Iterator<Item = (usize, &[u8])> {
    let lines = gap.iter().map(AsRef::as_ref).enumerate();
    lines
        .filter(|(_, line)| Line::is_blank_text(line))
        .map(move |(i, line)| (from + i, line))
}

/// The blank lines of `gap` as lines kept for the search.
fn blanks<L: AsRef<[u8]>>(gap: &[L], from: usize) -> Kept<'_> {
    let (index, lines) = blank_lines(gap, from).unzip();
    Kept { index, lines }
}

/// Lines kept for the search, and the index of each in its list.
struct Kept<'a> {
    index: Vec<usize>,
    lines: Vec<&'a [u8]>,
}

/// The task lines of `a` and those of `b` whose text both hold, with their
/// indexes shifted by `from`.
fn shared<'a, A: AsRef<[u8]>, B: AsRef<[u8]>>(
    a: &'a [A],
    b: &'a [B],
    from: usize,
) -> (Kept<'a>, Kept<'a>) {
    let tasks = a.iter().map(AsRef::as_ref);
    let tasks = tasks.filter(|l| !Line::is_blank_text(l));
    let new = held_in(b, (a.len(), tasks), from);
    let kept = new.lines.iter().copied();
    let old = held_in(a, (kept.len(), kept), from);
    (old, new)
}

/// The lines of `lines` that are among `texts`, of which there are at most
/// `room`, with their indexes shifted by `from`.
fn held_in<'a, L: AsRef<[u8]>>(
    lines: &'a [L],
    (room, texts): (usize, impl Iterator<Item = &'a [u8]> + Clone),
    from: usize,
) -> Kept<'a> {
    // Most edits change a few lines: a hash costs more than to compare each.
    let few = room <= FEW;
    let mut held = HashSet::new();
    if !few {
        held.reserve(room);
        held.extend(texts.clone());
    }
    let is_held = |line: &[u8]| {
        if few {
            texts.clone().any(|text| text == line)
        } else {
            held.contains(line)
        }
    };
    let lines = lines.iter().map(AsRef::as_ref).enumerate();
    let (index, lines) = lines
        .filter(|(_, l)| !l.is_empty() && is_held(l))
        .map(|(i, line)| (from + i, line))
        .unzip();
    Kept { index, lines }
}

type Lines<'a> = &'a [&'a [u8]];

/// A run of equal lines in the middle of an edit: from `(x, y)` to
/// `(u, v)`, as indexes into the old and the new lines.
struct Snake {
    x: usize,
    y: usize,
    u: usize,
    v: usize,
}

struct Differ {
    forward: Vec<isize>,
    backward: Vec<isize>,
    off: isize,
    pairs: Vec<(usize, usize)>,
}

/// The lengths of the common start and end of two line lists.
fn common_affixes<A: AsRef<[u8]>, B: AsRef<[u8]>>(
    old: &[A],
    new: &[B],
) -> (usize, usize) {
    let same = |(p, q): &(&A, &B)| p.as_ref() == q.as_ref();
    let prefix = old.iter().zip(new).take_while(same).count();
    let (old, new) = (&old[prefix..], &new[prefix..]);
    let ends = old.iter().rev().zip(new.iter().rev());
    (prefix, ends.take_while(same).count())
}

fn len(lines: Lines<'_>) -> isize {
    lines.len().cast_signed()
}

/// The value of diagonal `k` in a table that is centred on `off`.
fn at(table: &[isize], off: isize, k: isize) -> isize {
    table[(off + k).cast_unsigned()]
}

fn put(table: &mut [isize], off: isize, k: isize, value: isize) {
    table[(off + k).cast_unsigned()] = value;
}

fn index(value: isize) -> usize {
    value.cast_unsigned()
}

impl Differ {
    /// The lines of `old` and `new` a shortest edit script keeps. Most edits
    /// leave the two sides no text in common, and that takes no search.
    fn pairs(old: Lines<'_>, new: Lines<'_>) -> Vec<(usize, usize)> {
        if old.is_empty() || new.is_empty() {
            return Vec::new();
        }
        let mut differ = Self::new(old.len(), new.len());
        differ.solve(old, new, (0, 0));
        differ.pairs
    }

    /// A differ for lists of `old` and `new` lines.
    fn new(old: usize, new: usize) -> Self {
        let total = old + new;
        let size = 2 * total + 3;
        Self {
            forward: vec![0; size],
            backward: vec![0; size],
            off: total.cast_signed() + 1,
            pairs: Vec::new(),
        }
    }

    fn keep(&mut self, at: (usize, usize), count: usize) {
        self.pairs.extend((0..count).map(|i| (at.0 + i, at.1 + i)));
    }

    fn solve(&mut self, old: Lines<'_>, new: Lines<'_>, at: (usize, usize)) {
        let (prefix, suffix) = common_affixes(old, new);
        self.keep(at, prefix);

        let old = &old[prefix..old.len() - suffix];
        let new = &new[prefix..new.len() - suffix];
        let at = (at.0 + prefix, at.1 + prefix);

        if !old.is_empty() && !new.is_empty() {
            let s = self.middle_snake(old, new);
            self.solve(&old[..s.x], &new[..s.y], at);
            self.keep((at.0 + s.x, at.1 + s.y), s.u - s.x);
            self.solve(&old[s.u..], &new[s.v..], (at.0 + s.u, at.1 + s.v));
        }

        self.keep((at.0 + old.len(), at.1 + new.len()), suffix);
    }

    /// The snake in the middle of a shortest edit of `old` into `new`.
    fn middle_snake(&mut self, old: Lines<'_>, new: Lines<'_>) -> Snake {
        put(&mut self.forward, self.off, 1, 0);
        put(&mut self.backward, self.off, 1, 0);
        // The two searches meet by round `ceil((n + m) / 2)`.
        let mut round = 0;
        loop {
            if let Some(s) = self
                .forward(old, new, round)
                .or_else(|| self.backward(old, new, round))
            {
                return s;
            }
            round += 1;
        }
    }

    fn forward(
        &mut self,
        old: Lines<'_>,
        new: Lines<'_>,
        round: isize,
    ) -> Option<Snake> {
        let delta = len(old) - len(new);
        for k in (-round..=round).step_by(2) {
            let start = next_x(&self.forward, self.off, round, k);
            let end = slide(old, new, start, k);
            put(&mut self.forward, self.off, k, end);
            let other = delta - k;
            let meets = delta % 2 != 0
                && (1 - round..round).contains(&other)
                && end + at(&self.backward, self.off, other) >= len(old);
            if meets {
                return Some(Snake {
                    x: index(start),
                    y: index(start - k),
                    u: index(end),
                    v: index(end - k),
                });
            }
        }
        None
    }

    fn backward(
        &mut self,
        old: Lines<'_>,
        new: Lines<'_>,
        round: isize,
    ) -> Option<Snake> {
        let (n_old, n_new) = (len(old), len(new));
        let delta = n_old - n_new;
        for k in (-round..=round).step_by(2) {
            let start = next_x(&self.backward, self.off, round, k);
            let end = slide_back(old, new, start, k);
            put(&mut self.backward, self.off, k, end);
            let other = delta - k;
            let meets = delta % 2 == 0
                && (-round..=round).contains(&other)
                && end + at(&self.forward, self.off, other) >= n_old;
            if meets {
                return Some(Snake {
                    x: index(n_old - end),
                    y: index(n_new - (end - k)),
                    u: index(n_old - start),
                    v: index(n_new - (start - k)),
                });
            }
        }
        None
    }
}

/// Where the furthest path on diagonal `k` of `round` starts.
fn next_x(table: &[isize], off: isize, round: isize, k: isize) -> isize {
    let below = at(table, off, k - 1);
    let above = at(table, off, k + 1);
    if k == -round || (k != round && below < above) {
        above
    } else {
        below + 1
    }
}

/// Follows equal lines forward from `x` on diagonal `k`.
fn slide(old: Lines<'_>, new: Lines<'_>, mut x: isize, k: isize) -> isize {
    while x < len(old) && x - k < len(new) && x >= k {
        if old[index(x)] != new[index(x - k)] {
            break;
        }
        x += 1;
    }
    x
}

/// Follows equal lines backward from the ends, `x` lines in.
fn slide_back(
    old: Lines<'_>,
    new: Lines<'_>,
    mut x: isize,
    k: isize,
) -> isize {
    let (n_old, n_new) = (len(old), len(new));
    while x < n_old && x - k < n_new && x >= k {
        if old[index(n_old - 1 - x)] != new[index(n_new - 1 - (x - k))] {
            break;
        }
        x += 1;
    }
    x
}

//! A Myers line diff in linear space: a longest common subsequence.

use std::collections::HashSet;

use crate::todotxt::Line;

/// The lines of `a` and `b` a shortest edit script keeps, as
/// `(index in a, index in b)` in increasing order.
///
/// A blank line is no task, so the pairs are made task lines first: the
/// common start and end are kept at once, and the search runs over the
/// task lines of the middle that both sides hold. Blank lines pair after
/// that, only within a gap between two task pairs (or an end), so that a
/// blank line never costs a task line its partner. Which of several equal
/// lines pairs can differ from a search over every line.
pub(super) fn common_pairs<A, B>(a: &[A], b: &[B]) -> Vec<(usize, usize)>
where
    A: AsRef<[u8]>,
    B: AsRef<[u8]>,
{
    let a: Vec<&[u8]> = a.iter().map(AsRef::as_ref).collect();
    let b: Vec<&[u8]> = b.iter().map(AsRef::as_ref).collect();
    let (prefix, suffix) = common_affixes(&a, &b);
    let mut pairs = Vec::with_capacity(a.len().min(b.len()));
    pairs.extend((0..prefix).map(|i| (i, i)));

    let (end_a, end_b) = (a.len() - suffix, b.len() - suffix);
    let old = shared(&a[prefix..end_a], &b[prefix..end_b], prefix);
    let new = shared(&b[prefix..end_b], &a[prefix..end_a], prefix);
    let mut differ = Differ::new(old.lines.len(), new.lines.len());
    differ.solve(&old.lines, &new.lines, (0, 0));

    let mut at = (prefix, prefix);
    for &(i, j) in &differ.pairs {
        let (i, j) = (old.index[i], new.index[j]);
        pair_blanks(&a[at.0..i], &b[at.1..j], at, &mut pairs);
        pairs.push((i, j));
        at = (i + 1, j + 1);
    }
    pair_blanks(&a[at.0..end_a], &b[at.1..end_b], at, &mut pairs);

    pairs.extend((0..suffix).map(|i| (end_a + i, end_b + i)));
    pairs
}

/// Pairs the blank lines of one gap, which starts at `at` in the two
/// lists, as a longest common subsequence of them.
fn pair_blanks(
    gap_a: Lines<'_>,
    gap_b: Lines<'_>,
    at: (usize, usize),
    pairs: &mut Vec<(usize, usize)>,
) {
    if gap_a.is_empty() || gap_b.is_empty() {
        return;
    }
    // Blank lines of one text pair in order, which needs no search.
    let first = blank_lines(gap_a, at.0).next().map(|(_, l)| l);
    let same =
        |gap, from| blank_lines(gap, from).all(|(_, l)| Some(l) == first);
    if same(gap_a, at.0) && same(gap_b, at.1) {
        let pair = blank_lines(gap_a, at.0).zip(blank_lines(gap_b, at.1));
        pairs.extend(pair.map(|((i, _), (j, _))| (i, j)));
        return;
    }
    let (old, new) = (blanks(gap_a, at.0), blanks(gap_b, at.1));
    let mut differ = Differ::new(old.lines.len(), new.lines.len());
    differ.solve(&old.lines, &new.lines, (0, 0));
    pairs.extend(
        differ
            .pairs
            .iter()
            .map(|&(i, j)| (old.index[i], new.index[j])),
    );
}

/// The blank lines of `gap` with their indexes shifted by `from`.
fn blank_lines(
    gap: Lines<'_>,
    from: usize,
) -> impl Iterator<Item = (usize, &[u8])> {
    let blank = |(_, line): &(usize, &&[u8])| Line::is_blank_text(line);
    (gap.iter().enumerate())
        .filter(blank)
        .map(move |(i, line)| (from + i, *line))
}

/// The blank lines of `gap` as lines kept for the search.
fn blanks(gap: Lines<'_>, from: usize) -> Kept<'_> {
    let (index, lines) = blank_lines(gap, from).unzip();
    Kept { index, lines }
}

/// Lines kept for the search, and the index of each in its list.
struct Kept<'a> {
    index: Vec<usize>,
    lines: Vec<&'a [u8]>,
}

/// The task lines of `lines` that `other` also holds, with their indexes
/// shifted by `from`.
fn shared<'a>(lines: Lines<'a>, other: Lines<'_>, from: usize) -> Kept<'a> {
    let held: HashSet<&[u8]> = other.iter().copied().collect();
    let (index, lines) = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| held.contains(*line) && !Line::is_blank_text(line))
        .map(|(i, line)| (from + i, *line))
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
fn common_affixes(old: Lines<'_>, new: Lines<'_>) -> (usize, usize) {
    let prefix = old.iter().zip(new).take_while(|(p, q)| p == q).count();
    let (rest_old, rest_new) = (&old[prefix..], &new[prefix..]);
    let suffix = rest_old
        .iter()
        .rev()
        .zip(rest_new.iter().rev())
        .take_while(|(p, q)| p == q)
        .count();
    (prefix, suffix)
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

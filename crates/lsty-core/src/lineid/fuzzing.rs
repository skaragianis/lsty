//! The properties the fuzz targets check, and the helpers the tests share
//! with them.
#![expect(clippy::panic, reason = "a property fails by panicking")]

use std::collections::HashSet;

use super::{
    Kept, diff::common_pairs, follow, kept, moved, read_both, remap,
    remap_and_kept,
};
use crate::todotxt::Line;

/// The length of a longest common subsequence, by the table.
pub fn lcs(a: &[&[u8]], b: &[&[u8]]) -> usize {
    let mut table = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            table[i + 1][j + 1] = if x == y {
                table[i][j] + 1
            } else {
                table[i][j + 1].max(table[i + 1][j])
            };
        }
    }
    table[a.len()][b.len()]
}

/// The lines that are blank, or those that are not.
fn only<'a>(lines: &[&'a [u8]], blank: bool) -> Vec<&'a [u8]> {
    let pick = |l: &&[u8]| Line::is_blank_text(l) == blank;
    lines.iter().copied().filter(pick).collect()
}

/// The pairs a line diff tells.
pub(super) fn pairs<L: AsRef<[u8]>>(
    old: &[L],
    new: &[L],
) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    common_pairs(old, new, |i, j| pairs.push((i, j)));
    pairs
}

/// The pairs of a line diff are strictly increasing on both sides and pair
/// equal lines only. The pairs of task lines are as many as a longest common
/// subsequence of the task lines, and the blank pairs in each gap between
/// two task pairs are as many as one of the blank lines of that gap.
///
/// # Panics
///
/// When the property fails.
pub fn pairs_property(old: &[&[u8]], new: &[&[u8]]) {
    let pairs = pairs(old, new);
    assert!(
        pairs.iter().all(|&(i, j)| old[i] == new[j])
            && pairs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1),
        "{old:?} {new:?}: {pairs:?}"
    );
    let tasks: Vec<_> = (pairs.iter())
        .filter(|&&(i, _)| !Line::is_blank_text(old[i]))
        .collect();
    let want = lcs(&only(old, false), &only(new, false));
    assert_eq!(tasks.len(), want, "{old:?} {new:?}: {pairs:?}");
    // the gaps between task pairs, from the start to the end
    let starts = tasks.iter().map(|&&(i, j)| (i + 1, j + 1));
    let starts = [(0, 0)].into_iter().chain(starts);
    let ends = (tasks.iter().map(|&&p| p)).chain([(old.len(), new.len())]);
    for ((fi, fj), (ti, tj)) in starts.zip(ends) {
        let held = pairs
            .iter()
            .filter(|&&(i, j)| (fi..ti).contains(&i) && (fj..tj).contains(&j))
            .count();
        let want = lcs(&only(&old[fi..ti], true), &only(&new[fj..tj], true));
        assert_eq!(held, want, "{old:?} {new:?}: {pairs:?}");
    }
}

/// [`pairs_property`] over two lists of [`lines`] split at the first
/// `|`, each cut to 300 lines: the table is as big as the product of the
/// lengths.
pub fn pairs_bytes(data: &[u8]) {
    let mut parts = data.splitn(2, |b| *b == b'|');
    let mut list = || lines(parts.next().unwrap_or_default());
    let (old, new) = (list(), list());
    pairs_property(&old[..old.len().min(300)], &new[..new.len().min(300)]);
}

/// [`remap_property`] over two lists of [`lines`], the second and third
/// parts of the input split at `|`; the first byte of the first part is
/// the pick, the rest of it is skipped.
pub fn remap_bytes(data: &[u8]) {
    let mut parts = data.splitn(3, |b| *b == b'|');
    let pick = parts.next().and_then(|p| p.first()).copied();
    let mut list = || lines(parts.next().unwrap_or_default());
    let (old, new) = (list(), list());
    remap_property(&old, &new, usize::from(pick.unwrap_or(0)));
}

/// One line per byte, from a small alphabet that includes two blank lines,
/// so that repeats are common.
#[must_use]
pub fn lines(data: &[u8]) -> Vec<&'static [u8]> {
    const ALPHABET: [&[u8]; 7] = [b"", b"a", b"b", b"c", b"d", b"e", b" "];
    data.iter().map(|b| ALPHABET[usize::from(b % 7)]).collect()
}

/// Every line of the new list is the partner of at most one old line, a
/// partner has the same text, and following line `pick` agrees with the
/// whole mapping. [`read_both`] agrees with [`remap()`] and [`kept`], over
/// the two lists as two files (one each way) and as one, and [`moved`]
/// holds the texts, not blank, of the lines left unkept on both sides.
///
/// # Panics
///
/// When the property fails.
pub fn remap_property(old: &[&[u8]], new: &[&[u8]], pick: usize) {
    let mapping = remap(old, new);
    let mut seen = vec![false; new.len()];
    for (i, j) in mapping.iter().enumerate() {
        let Some(j) = *j else { continue };
        assert!(!seen[j]);
        seen[j] = true;
        assert_eq!(old[i], new[j]);
    }
    assert_eq!(follow(old, new, pick), mapping.get(pick).copied().flatten());

    let blank = Line::is_blank_text;
    let read = read_both([Some((old, new)), Some((new, old))]);
    let [Some(todo), Some(done)] = read else {
        panic!("a file given was not read");
    };
    let (plain, one) = remap_and_kept(old, new);
    let old_kept = kept(old, new);
    assert_eq!([&todo.plain, &plain], [&mapping; 2]);
    assert_eq!([&todo.kept, &one], [&old_kept; 2]);
    assert_eq!(done.kept, kept(new, old));
    let [went_todo, came_todo] = unkept(old, new, &todo.kept);
    let [went_done, came_done] = unkept(new, old, &done.kept);
    let came = |l: &&[u8]| came_todo.contains(l) || came_done.contains(l);
    let both: HashSet<_> = (went_todo.iter().chain(&went_done))
        .filter(|l| came(l) && !blank(l))
        .copied()
        .collect();
    let changed = [Some(todo.changed), Some(done.changed)];
    assert_eq!(moved(changed), both, "{old:?} {new:?}: both files");
    let [Some(one), None] = read_both([Some((old, new)), None]) else {
        panic!("one file given, and not one read");
    };
    let [went, came] = unkept(old, new, &one.kept);
    let alone: HashSet<_> = went
        .intersection(&came)
        .filter(|l| !blank(l))
        .copied()
        .collect();
    assert_eq!(moved([Some(one.changed), None]), alone, "one file");
}

/// The texts of the lines of `old` that `kept` does not keep, and of the
/// lines of `new` that none lands on.
fn unkept<'a>(
    old: &[&'a [u8]],
    new: &[&'a [u8]],
    kept: &Kept,
) -> [HashSet<&'a [u8]>; 2] {
    let mut landed = vec![false; new.len()];
    let mut went = HashSet::new();
    for (line, to) in old.iter().zip(&kept.lines) {
        match to {
            Some(j) => landed[*j] = true,
            None => _ = went.insert(*line),
        }
    }
    let came = new.iter().zip(&landed).filter(|(_, l)| !**l);
    [went, came.map(|(line, _)| *line).collect()]
}

/// A small deterministic generator for the tests.
#[cfg(test)]
pub struct Lcg(pub u64);

#[cfg(test)]
impl Lcg {
    /// A number below `n`.
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    /// `len` line codes below `alphabet`.
    pub fn codes(&mut self, len: usize, alphabet: usize) -> Vec<u8> {
        (0..len)
            .map(|_| self.below(alphabet).to_le_bytes()[0])
            .collect()
    }
}

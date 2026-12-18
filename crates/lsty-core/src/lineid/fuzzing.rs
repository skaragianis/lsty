//! The properties the fuzz targets check, and the helpers the tests share
//! with them.
#![expect(clippy::panic, reason = "a property fails by panicking")]

use std::collections::HashSet;

use super::{Kept, diff::common_pairs, follow, kept, moved, read_both, remap};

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

/// The pairs of a line diff are strictly increasing on both sides, pair
/// equal lines only, and are as many as a longest common subsequence.
///
/// # Panics
///
/// When the property fails.
pub fn pairs_property(old: &[&[u8]], new: &[&[u8]]) {
    let pairs = common_pairs(old, new);
    let mut last: Option<(usize, usize)> = None;
    for &(i, j) in &pairs {
        assert_eq!(old[i], new[j], "{old:?} {new:?}");
        if let Some((li, lj)) = last {
            assert!(i > li && j > lj, "{old:?} {new:?}: {pairs:?}");
        }
        last = Some((i, j));
    }
    assert_eq!(pairs.len(), lcs(old, new), "{old:?} {new:?}: {pairs:?}");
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

/// One line per byte, from a small alphabet that includes a blank line,
/// so that repeats are common.
#[must_use]
pub fn lines(data: &[u8]) -> Vec<&'static [u8]> {
    const ALPHABET: [&[u8]; 6] = [b"", b"a", b"b", b"c", b"d", b"e"];
    data.iter().map(|b| ALPHABET[usize::from(b % 6)]).collect()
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

    let blank = |l: &[u8]| l.trim_ascii().is_empty();
    let read = read_both([Some((old, new)), Some((new, old))]);
    let [Some(todo), Some(done)] = read else {
        panic!("a file given was not read");
    };
    assert_eq!(todo.plain, mapping);
    assert_eq!(todo.kept.lines, kept(old, new).lines);
    assert_eq!(done.kept.lines, kept(new, old).lines);
    let [went_todo, came_todo] = unkept(old, new, &todo.kept);
    let [went_done, came_done] = unkept(new, old, &done.kept);
    let came = |l: &&[u8]| came_todo.contains(l) || came_done.contains(l);
    let both: HashSet<_> = (went_todo.iter().chain(&went_done))
        .filter(|l| came(l) && !blank(l))
        .copied()
        .collect();
    let changed = [Some(todo.changed), Some(done.changed)];
    assert_eq!(moved(changed, blank), both, "{old:?} {new:?}: both files");
    let [Some(one), None] = read_both([Some((old, new)), None]) else {
        panic!("one file given, and not one read");
    };
    let [went, came] = unkept(old, new, &one.kept);
    let alone: HashSet<_> = went
        .intersection(&came)
        .filter(|l| !blank(l))
        .copied()
        .collect();
    assert_eq!(moved([Some(one.changed), None], blank), alone, "one file");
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

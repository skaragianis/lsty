//! Which lines will be written with an id, and how many each file has:
//! asked of the staged rows, and kept from one question to the next.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    mem,
    ops::RangeInclusive,
};

#[cfg(test)]
use super::staged::SCANNED;
use super::{
    staged::{LineRef, Row, scanned},
    tx::Tx,
};
#[cfg(test)]
use crate::list::LOOKED;
use crate::{errs::Source, list::Task, todotxt::raw_id};

/// What answers the questions about ids from the second asked since the
/// list was last built: counts and the edited rows, kept current by
/// [`Tx::refiled`]; a write it was not told of drops them, and the next
/// question walks. Nothing of it lives while the list is built.
#[derive(Debug, Default)]
pub(super) struct Holders {
    /// Per id read, by the first task of its run in the snapshot's id
    /// index: how many of its lines each file changed, the todo file's
    /// first.
    gone: BTreeMap<usize, [u32; 2]>,
    /// Per file, by row: whether `gone` counts the row.
    counted: [Vec<bool>; 2],
    /// The edited rows with an id, by the hash of the id they had when
    /// filed. An entry whose row has another hash now is stale, and taken
    /// out where it is found.
    now: BTreeSet<(u64, LineRef)>,
    /// Where the stale entries a question finds are gathered.
    stale: Vec<(u64, LineRef)>,
    /// The writes of each file it has filed, the todo file's first.
    pub(super) seen: [u64; 2],
}

impl Holders {
    /// Marks the row `at` as counted in `gone` or not; says whether that
    /// changed.
    fn count(&mut self, at: LineRef, gone: bool) -> bool {
        let rows = &mut self.counted[slot(at.source)];
        if rows.len() <= at.index {
            rows.resize(at.index + 1, false);
        }
        rows.get_mut(at.index)
            .is_some_and(|counted| mem::replace(counted, gone) != gone)
    }
}

/// The edited rows that have an id: what one walk of both files finds,
/// for a batch of questions with nothing staged between them.
pub(super) struct Carried<'a> {
    /// How many of each file have each id, the todo file's first.
    counts: HashMap<&'a [u8], [usize; 2]>,
    /// Each, with its id, for the errors, which list them.
    rows: Vec<(&'a [u8], LineRef)>,
}

impl Carried<'_> {
    /// The rows that have `id`.
    fn with<'s>(&'s self, id: &'s [u8]) -> impl Iterator<Item = LineRef> + 's {
        let rows = self.rows.iter().inspect(|_| scanned(1));
        rows.filter(move |&&(has, _)| has == id).map(|&(_, at)| at)
    }
}

/// The hash `Holders::now` files an id under: it picks the entries to
/// read, each then compared with the row's id. In tests, the ids that
/// begin with the same byte share one, so that every test meets entries
/// of other ids.
fn hash_id(id: &[u8]) -> u64 {
    #[cfg(test)]
    return id.first().copied().map_or(0, u64::from);
    #[cfg(not(test))]
    id.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The entries of `Holders::now` filed under `key`, the todo file's first.
fn filed(key: u64) -> RangeInclusive<(u64, LineRef)> {
    let at = |source, index| (key, LineRef { source, index });
    at(Source::Todo, 0)..=at(Source::Done, usize::MAX)
}

/// The place of `source` in counts by file, the todo file's first.
pub(super) fn slot(source: Source) -> usize {
    source.pick(0, 1)
}

/// Runs `f`, a walk that checks an answer of the holders, outside the
/// counts of the write.
#[cfg(test)]
fn uncounted<R>(f: impl FnOnce() -> R) -> R {
    let (looked, scanned) = (LOOKED.get(), SCANNED.get());
    let words = crate::todotxt::WORDS.get();
    let answer = f();
    LOOKED.set(looked);
    SCANNED.set(scanned);
    crate::todotxt::WORDS.set(words);
    answer
}

impl Tx {
    /// The edited rows that have an id: a walk of both files.
    pub(super) fn carried(&self) -> Carried<'_> {
        let rows: Vec<_> = (self.edited_rows())
            .filter_map(|(at, row)| Some((raw_id(&row.raw)?, at)))
            .collect();
        // sized at once: a map that grows hashes them all again
        let mut counts = HashMap::with_capacity(rows.len());
        for (id, at) in &rows {
            let n: &mut [usize; 2] = counts.entry(*id).or_default();
            n[slot(at.source)] += 1;
        }
        Carried { counts, rows }
    }

    /// How many lines of each file will be written with `id`, the edited
    /// ones from `carried`, the todo file's first.
    pub(super) fn count_in(
        &self,
        carried: &Carried<'_>,
        id: &[u8],
    ) -> [usize; 2] {
        let mut n = carried.counts.get(id).copied().unwrap_or_default();
        self.read_holders(id).for_each(|at| n[slot(at.source)] += 1);
        #[cfg(test)]
        assert_eq!(n, uncounted(|| self.walk_count(id)), "a batch count");
        n
    }

    /// Calls `f` with the holders, built at the second question since the
    /// list was last built and kept current by [`Tx::refiled`]: `None` at
    /// the first, which a walk answers, as most writes ask once, and after
    /// a write the holders were not told of, which drops them.
    fn with_holders<R>(&self, f: impl FnOnce(&mut Holders) -> R) -> Option<R> {
        if !self.asked.replace(true) {
            return None;
        }
        let mut kept = self.holders.borrow_mut();
        let writes = self.writes();
        if kept.as_ref().is_some_and(|held| held.seen != writes) {
            // a write the holders were not told of: walk, as the first
            // question does
            *kept = None;
            return None;
        }
        let held = kept.get_or_insert_with(|| self.build_holders());
        Some(f(held))
    }

    /// The holders as the rows are now.
    fn build_holders(&self) -> Holders {
        let mut held = Holders::default();
        for (at, _) in self.rows_where(Row::changed) {
            self.file_row(&mut held, at);
        }
        held.seen = self.writes();
        held
    }

    /// Files the row `at` as it is now: counted as gone from the id it
    /// was read with while it is changed, and filed by its id while it is
    /// edited and has one.
    pub(super) fn file_row(&self, held: &mut Holders, at: LineRef) {
        let Some(row) = self.row_at(at) else {
            return;
        };
        if row.edited()
            && let Some(id) = raw_id(&row.raw)
        {
            held.now.insert((hash_id(id), at));
        }
        let read = row.task.and_then(|t| self.snap.task(t));
        let Some(id) = read.and_then(|t| self.snap.id_text(t)) else {
            return;
        };
        let gone = row.changed();
        if held.count(at, gone)
            && let Some(&first) = self.snap.with_id(id).first()
        {
            let n = &mut held.gone.entry(first).or_default()[slot(at.source)];
            *n = if gone { *n + 1 } else { *n - 1 };
        }
    }

    /// Calls `f` with each edited row that has `id`, of those filed under
    /// its hash; takes out the stale entries it meets.
    fn filed_with(
        &self,
        held: &mut Holders,
        id: &[u8],
        mut f: impl FnMut(LineRef),
    ) {
        let Holders { now, stale, .. } = held;
        for &(key, at) in now.range(filed(hash_id(id))) {
            let row = self.row_at(at).filter(|row| row.edited());
            let has = row.and_then(|row| raw_id(&row.raw));
            if has != Some(id) && has.map(hash_id) != Some(key) {
                stale.push((key, at));
            }
            if has == Some(id) {
                f(at);
            }
        }
        for entry in stale.drain(..) {
            now.remove(&entry);
        }
    }

    /// Whether the row `at` will be written with `id`.
    fn holds(&self, at: LineRef, id: &[u8]) -> bool {
        self.row_at(at)
            .is_some_and(|row| raw_id(&row.raw) == Some(id))
    }

    /// How many lines of each file will be written with `id`, the todo
    /// file's first.
    pub(super) fn held_count(&self, id: &[u8]) -> [usize; 2] {
        self.held_run(id).0
    }

    /// `held_count`, and the first task read with `id`, by index, when the
    /// count came by it.
    pub(super) fn held_run(&self, id: &[u8]) -> ([usize; 2], Option<usize>) {
        let Some(run) = self.with_holders(|held| self.count_held(held, id))
        else {
            return (self.walk_count(id), None);
        };
        #[cfg(test)]
        assert_eq!(run.0, uncounted(|| self.walk_count(id)), "a built count");
        run
    }

    /// `held_count` by a walk of both files.
    fn walk_count(&self, id: &[u8]) -> [usize; 2] {
        let mut n = [0, 0];
        self.walk_holders(None, id, |at| n[slot(at.source)] += 1);
        n
    }

    /// `held_count` from the holders: the lines read with `id`, less those
    /// that changed, and the edited ones that have it.
    fn count_held(
        &self,
        held: &mut Holders,
        id: &[u8],
    ) -> ([usize; 2], Option<usize>) {
        let run = self.snap.id_run(id);
        let gone = run.and_then(|(first, _)| held.gone.get(&first).copied());
        let gone = gone.unwrap_or_default();
        let mut edited = [0, 0];
        self.filed_with(held, id, |at| edited[slot(at.source)] += 1);
        let n = run.map_or([0, 0], |(_, n)| n);
        let n = [0, 1].map(|f| n[f] - gone[f] as usize + edited[f]);
        (n, run.map(|(first, _)| first))
    }

    /// How many lines besides `own` each file will write with `id`, of the
    /// `n` that will.
    pub(super) fn others(
        &self,
        own: LineRef,
        id: &[u8],
        mut n: [usize; 2],
    ) -> [usize; 2] {
        if self.holds(own, id) {
            n[slot(own.source)] -= 1;
        }
        n
    }

    /// Calls `f` with every line that will be written with `id`, in no set
    /// order; `f` asks nothing about ids.
    pub(super) fn each_holder(&self, id: &[u8], mut f: impl FnMut(LineRef)) {
        #[cfg(test)]
        let mut visited = Vec::new();
        let mut f = |at| {
            #[cfg(test)]
            visited.push(at);
            f(at);
        };
        self.read_holders(id).for_each(&mut f);
        let indexed = self.with_holders(|held| {
            self.filed_with(held, id, &mut f);
        });
        if indexed.is_none() {
            self.edited_with(id, &mut f);
        }
        #[cfg(test)]
        if indexed.is_some() {
            visited.sort_unstable();
            let walked = uncounted(|| self.holders(id));
            assert_eq!(visited, walked, "each holder of an id");
        }
    }

    /// Every line that will be written with `id`, in the order of the
    /// rows, the todo file's first, by a walk of both files: for the
    /// errors, which end the write.
    pub(super) fn holders(&self, id: &[u8]) -> Vec<LineRef> {
        self.holders_by(None, id)
    }

    /// `holders`, the edited lines from `carried` when given.
    pub(super) fn holders_by(
        &self,
        carried: Option<&Carried<'_>>,
        id: &[u8],
    ) -> Vec<LineRef> {
        let mut all = Vec::new();
        self.walk_holders(carried, id, |at| all.push(at));
        all.sort_unstable();
        all
    }

    /// How many entries the holders file by id: `None` until they are
    /// built.
    #[cfg(test)]
    pub(super) fn held_filed(&self) -> Option<usize> {
        self.holders.borrow().as_ref().map(|held| held.now.len())
    }

    /// Calls `f` with every line that will be written with `id`: the
    /// edited ones from `carried` when given, else by a walk of both files.
    fn walk_holders(
        &self,
        carried: Option<&Carried<'_>>,
        id: &[u8],
        mut f: impl FnMut(LineRef),
    ) {
        self.read_holders(id).for_each(&mut f);
        match carried {
            Some(carried) => carried.with(id).for_each(f),
            None => self.edited_with(id, f),
        }
    }

    /// Each line read with `id` that is as read.
    fn read_holders(&self, id: &[u8]) -> impl Iterator<Item = LineRef> {
        let as_read =
            |at: &LineRef| self.row_at(*at).is_some_and(|row| !row.changed());
        self.snap
            .tasks_with_id(id)
            .map(Task::line_ref)
            .filter(as_read)
    }

    /// Calls `f` with each edited row that has `id`, by a walk of both
    /// files.
    fn edited_with(&self, id: &[u8], f: impl FnMut(LineRef)) {
        self.edited_rows()
            .filter(|(_, row)| raw_id(&row.raw) == Some(id))
            .map(|(at, _)| at)
            .for_each(f);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::ops::{Env, run::run, staged::Row, test_util::folder, tx::Tx};

    /// The lines of an id are counted through each write told to the holders
    /// between two questions: a row that takes the id, one that changes it
    /// again, one removed, a write that changes nothing, a row that leaves its
    /// id and takes it back, one that takes an id another shares a hash with;
    /// a write not told, to either file, drops them, though one told follows,
    /// and the list built does too; every answer is checked against a walk of
    /// both files.
    #[test]
    fn the_holders_of_an_id_follow_each_touch() {
        let dir = folder("A id:a\nB id:b\nC\nD id:d\nE\n", Some("x F id:d\n"));
        let env = dir.env();
        run(&env, "x", false, |tx: &mut Tx| {
            let walked = (tx.held_count(b"a"), tx.held_filed());
            assert_eq!(walked, ([1, 0], None), "the first question walks");
            put(tx, 2, b"C id:a");
            assert_eq!(tx.held_count(b"a"), [2, 0]);
            put(tx, 2, b"C id:c");
            let counts = [tx.held_count(b"a"), tx.held_count(b"c")];
            let filed = tx.held_filed();
            assert_eq!(
                (counts, filed),
                ([[1, 0]; 2], Some(1)),
                "no stale entry"
            );
            refile(tx, 0, |row| row.removed = true);
            assert_eq!(tx.held_count(b"a"), [0, 0]);
            refile(tx, 1, |_| ());
            assert_eq!(tx.held_count(b"b"), [1, 0]);
            lines_join_and_leave(tx);
            assert!(tx.held_filed().is_some(), "every write was told");
            set_done(tx, b"x F");
            put(tx, 4, b"E id:dd");
            let untold = (tx.held_count(b"d"), tx.held_filed().is_some());
            let again = (tx.held_count(b"d"), tx.held_filed().is_some());
            let said = "a write not told, though one told follows: one walk";
            assert_eq!(
                (untold, again),
                (([1, 0], false), ([1, 0], true)),
                "{said}"
            );
            set_done(tx, b"x F id:d");
            let untold = (tx.held_count(b"d"), tx.held_filed());
            assert_eq!(
                untold,
                ([1, 1], None),
                "a done write not told: a walk"
            );
            held_again_after_the_list(tx, &env);
            Ok(())
        })
        .unwrap();
    }

    fn lines_join_and_leave(tx: &mut Tx) {
        put(tx, 2, b"C id:b");
        assert_eq!(tx.held_count(b"b"), [2, 0]);
        put(tx, 1, b"B");
        let first = tx.holders(b"b").first().map(|at| at.index);
        assert_eq!((tx.held_count(b"b"), first), ([1, 0], Some(2)));
        put(tx, 1, b"B id:b");
        assert_eq!(tx.held_count(b"b"), [2, 0]);
        put(tx, 3, b"D");
        assert_eq!(tx.held_count(b"d"), [0, 1]);
        put(tx, 4, b"E id:dd");
        assert_eq!(
            [tx.held_count(b"d"), tx.held_count(b"dd")],
            [[0, 1], [1, 0]]
        );
        put(tx, 3, b"D id:d");
    }

    /// Stages `raw` as the todo row `index`, told to the holders.
    fn put(tx: &mut Tx, index: usize, raw: &'static [u8]) {
        refile(tx, index, |row| row.raw = Arc::from(raw));
    }

    /// Changes the todo row `index` by `f`, told to the holders.
    fn refile(tx: &mut Tx, index: usize, f: impl FnOnce(&mut Row)) {
        let at = tx.todo.line_ref(index);
        tx.refiled(Some(at), |tx| f(tx.todo.row_mut(index).expect("a row")));
    }

    fn held_again_after_the_list(tx: &mut Tx, env: &Env<'_>) {
        tx.snapshot_after(env);
        assert_eq!(tx.held_filed(), None, "nothing of the holders at a list");
        set(tx, 2, b"C");
        let walked = (tx.held_count(b"b"), tx.held_filed());
        let said = "the list built, the first question walks";
        assert_eq!(walked, ([1, 0], None), "{said}");
        assert_eq!((tx.held_count(b"d"), tx.holders(b"d").len()), ([1, 1], 2));
    }

    /// Stages `raw` as the todo row `index`.
    fn set(tx: &mut Tx, index: usize, raw: &[u8]) {
        tx.todo.row_mut(index).expect("a row").raw = Arc::from(raw);
    }

    /// Stages `raw` as the done file's first row.
    fn set_done(tx: &mut Tx, raw: &[u8]) {
        tx.done.row_mut(0).expect("a row").raw = Arc::from(raw);
    }
}

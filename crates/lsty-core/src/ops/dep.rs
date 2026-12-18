//! `dep` and `undep`: make tasks wait for others, or stop.

use std::collections::HashSet;

use super::{
    claim::Guard,
    env::Env,
    id::{NewId, check_chosen, chosen_or_drawn, keep_id, put_id},
    ids::Taken,
    refs::{Target, no_task},
    result::Outcome,
    run::run,
    staged::Path,
    tx::{Picked, Tx, gone},
};
use crate::{
    errs::{Of, Result, Source, Waits},
    list::{FoundId, Snapshot, Task, TaskId, Walk},
    todotxt::{FEW, Id, anchored_line, first_of_each, scan},
};

/// Makes each waiting task wait for each prerequisite. A prerequisite
/// without an id gets one: `chosen`, or a random one.
///
/// # Errors
///
/// A usage error when `chosen` is given for several prerequisites,
/// `invalid_value` when an agent chooses one for a prerequisite without
/// an id, `wrong_state` for a prerequisite that has another id or is archived
/// without one, `cycle` for a dependency that closes a loop, and
/// whatever the rules refuse.
pub fn dep(
    env: &Env<'_>,
    waiting: &[Target],
    prereqs: &[Target],
    chosen: Option<&str>,
) -> Result<Outcome> {
    let chosen = check_chosen(chosen, prereqs.len())?;
    run(env, "dep", false, |tx| {
        let pres = prerequisites(tx, prereqs)?;
        no_loop(tx, waiting, &pres, env.actor.is_human())?;
        let mut ids = None;
        tx.each_edit(waiting, &env.actor, |tx, task| {
            if ids.is_none() {
                ids = Some(prerequisite_ids(tx, env, &pres, chosen.as_ref())?);
            }
            let ids = ids.as_deref().unwrap_or_default();
            add_deps(tx, task, &pres, ids)
        })
    })
}

/// Refuses to make a waiting task wait for a prerequisite that is it or
/// waits for it, before any link reads an id: no new id lifts it. A
/// prerequisite it waits for already is no new link. Its tasks are named
/// for the `human` or the agent who acts.
fn no_loop(
    tx: &mut Tx,
    waiting: &[Target],
    pres: &[TaskId],
    human: bool,
) -> Result<()> {
    // The links are not in the list yet: a loop closes through a task only
    // when a prerequisite it does not hold is it or leads to it. The first
    // task is walked to from those alone. Then one walk from them all, in
    // order, finds the tasks after it that can close one: a task first
    // reached from one it does not hold closes one and ends the search; a
    // task first reached from one it holds is walked to again from those
    // it lacks.
    let mut held = Held::new(&tx.snap, pres);
    let mut all = Walk::new(std::iter::empty(), Snapshot::waits);
    let mut read = false;
    let mut first = None;
    for (at, target) in waiting.iter().enumerate() {
        let Some(task) = tx.accepted(target) else {
            continue;
        };
        let snap = &tx.snap;
        let waits = snap.task(task).map_or(&[][..], |t| snap.waits(t));
        if read {
            if !all.reaches(snap, task, |_| true) {
                continue;
            }
            if all.reached_first_from(task, waits) {
                held.push(waits, task, waiting.len() - at);
                continue;
            }
        }
        all.restart(held.pres.iter().copied().filter(|p| !waits.contains(p)));
        first = all.loop_to(snap, task, |_| true);
        if first.is_some() {
            break;
        }
        read = true;
        all.restart_rooted(held.pres.iter().copied());
    }
    let path = held.first_loop(&mut all, &tx.snap).or(first);
    path.map_or(Ok(()), |path| Err(tx.cycle_error(&tx.snap, &path, human)))
}

/// The waiting tasks the prerequisites `pres` reach that already hold
/// some of them, in order, with which they hold, as `words` words of bits
/// each in `bits`.
struct Held {
    /// The prerequisites, the open ones first: of loops as short, the one
    /// through an open prerequisite is named.
    pres: Vec<TaskId>,
    /// Each prerequisite with its place in `pres`, by task.
    by_task: Vec<(TaskId, usize)>,
    words: usize,
    rows: Vec<TaskId>,
    bits: Vec<u64>,
}

/// The places in `pres` of the prerequisites in `waits`.
fn held_of<'a>(
    by_task: &'a [(TaskId, usize)],
    waits: &'a [TaskId],
) -> impl Iterator<Item = usize> + 'a {
    let at = |w| by_task.binary_search_by_key(w, |&(p, _)| p).ok();
    waits
        .iter()
        .filter_map(move |w| at(w).map(|i| by_task[i].1))
}

impl Held {
    fn new(snap: &Snapshot, given: &[TaskId]) -> Self {
        let open = |p: &&TaskId| snap.task(**p).is_some_and(Task::is_open);
        let mut pres = Vec::with_capacity(given.len());
        pres.extend(given.iter().filter(open));
        pres.extend(given.iter().filter(|p| !open(p)));
        Self::new_in_order(pres)
    }

    /// Of the prerequisites `pres`, in the order given.
    fn new_in_order(pres: Vec<TaskId>) -> Self {
        let mut by_task: Vec<_> = pres.iter().copied().zip(0..).collect();
        by_task.sort_unstable();
        Self {
            words: pres.len().div_ceil(64),
            pres,
            by_task,
            rows: Vec::new(),
            bits: Vec::new(),
        }
    }

    /// Adds `task`, which holds the prerequisites in `waits`; `left`
    /// tasks, it among them, are still to come.
    fn push(&mut self, waits: &[TaskId], task: TaskId, left: usize) {
        if self.rows.is_empty() {
            self.rows.reserve_exact(left);
            self.bits.reserve_exact(left * self.words);
        }
        let at = self.bits.len();
        self.bits.resize(at + self.words, 0);
        for j in held_of(&self.by_task, waits) {
            self.bits[at + j / 64] |= 1 << (j % 64);
        }
        self.rows.push(task);
    }

    /// Whether the task in `row` holds the `j`th prerequisite.
    fn has(&self, row: usize, j: usize) -> bool {
        self.set(row)[j / 64] >> (j % 64) & 1 == 1
    }

    /// The prerequisites the task in `row` holds, a word at a time.
    fn set(&self, row: usize) -> &[u64] {
        &self.bits[row * self.words..(row + 1) * self.words]
    }

    /// The prerequisites the task in `row` does not hold.
    fn lacks(&self, row: usize) -> impl Iterator<Item = TaskId> {
        let new = self
            .pres
            .iter()
            .enumerate()
            .filter(move |&(j, _)| !self.has(row, j));
        new.map(|(_, &p)| p)
    }

    /// How many prerequisites some task lacks.
    fn lacked(&self) -> usize {
        let rows = 0..self.rows.len();
        let held_by_all: u32 = (0..self.words)
            .map(|k| rows.clone().fold(!0, |and, row| and & self.set(row)[k]))
            .map(u64::count_ones)
            .sum();
        self.pres.len().saturating_sub(held_by_all as usize)
    }

    /// The shortest loop of the first task a prerequisite it does not
    /// hold reaches. It walks once for each prerequisite some task lacks,
    /// or once for each set of them the tasks lack, whichever is fewer,
    /// over the tasks before the first found.
    fn first_loop(
        &self,
        all: &mut Walk,
        snap: &Snapshot,
    ) -> Option<Vec<TaskId>> {
        let lacked = self.lacked();
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        order.sort_unstable_by(|&a, &b| {
            self.set(a).cmp(self.set(b)).then(a.cmp(&b))
        });
        let sets = order.chunk_by(|&a, &b| self.set(a) == self.set(b));
        let looped = if (1..lacked).contains(&sets.clone().count()) {
            self.by_set(all, snap, sets)
        } else {
            drop(order);
            self.by_prerequisite(all, snap)
        };
        let &task = self.rows.get(looped)?;
        all.restart(self.lacks(looped));
        all.loop_to(snap, task, |_| true)
    }

    /// The first row a prerequisite it lacks reaches, or past the last:
    /// one walk for each prerequisite.
    fn by_prerequisite(&self, all: &mut Walk, snap: &Snapshot) -> usize {
        let mut looped = self.rows.len();
        for (j, &p) in self.pres.iter().enumerate() {
            let mut todo = (0..looped).filter(|&row| !self.has(row, j));
            all.restart(std::iter::once(p));
            if let Some(row) =
                todo.find(|&row| all.reaches(snap, self.rows[row], |_| true))
            {
                looped = row;
            }
        }
        looped
    }

    /// The first row a prerequisite it lacks reaches, or past the last:
    /// one walk for each set, from the first task holding it. A walk that
    /// reaches a later task of the set goes on, through a prerequisite
    /// they all hold, to the first.
    fn by_set<'o>(
        &self,
        all: &mut Walk,
        snap: &Snapshot,
        sets: impl Iterator<Item = &'o [usize]>,
    ) -> usize {
        let mut looped = self.rows.len();
        for &first in sets.filter_map(<[usize]>::first) {
            if first >= looped {
                continue;
            }
            all.restart(self.lacks(first));
            if all.reaches(snap, self.rows[first], |_| true) {
                looped = first;
            }
        }
        looped
    }
}

/// The tasks the prerequisite targets name, once each. A prerequisite
/// may be in the done file.
fn prerequisites(tx: &mut Tx, targets: &[Target]) -> Result<Vec<TaskId>> {
    let mut out = Vec::new();
    for target in targets {
        let target = target.clone().archived();
        match tx.target(&target)? {
            Picked::Gone(_) => return Err(no_task(&target)),
            Picked::Task(id) => out.push(id),
        }
    }
    first_of_each(&mut out);
    Ok(out)
}

fn prerequisite_ids(
    tx: &mut Tx,
    env: &Env<'_>,
    pres: &[TaskId],
    chosen: Option<&Id>,
) -> Result<Vec<FoundId>> {
    let mut taken = Taken::new([]);
    pres.iter()
        .map(|&pre| prerequisite_id(tx, env, pre, chosen, &mut taken))
        .collect()
}

/// The id a prerequisite has, or gets.
fn prerequisite_id(
    tx: &mut Tx,
    env: &Env<'_>,
    pre: TaskId,
    chosen: Option<&Id>,
    taken: &mut Taken,
) -> Result<FoundId> {
    let task = tx.task(pre).ok_or_else(gone)?;
    if let Some(have) = tx.id_text(pre) {
        keep_id(tx, pre, &have, chosen)?;
    }
    if let Some(found) = tx.link_id(pre)? {
        return Ok(found);
    }
    if task.source() == Source::Done {
        return Err(tx.closed(task));
    }
    let id = chosen_or_drawn(tx, env, chosen, taken)?;
    give_id(tx, env, pre, &id)?;
    Ok(id.found())
}

/// Appends `id:` to a prerequisite, as a metadata edit on it.
pub(super) fn give_id(
    tx: &mut Tx,
    env: &Env<'_>,
    pre: TaskId,
    id: &NewId,
) -> Result<()> {
    tx.guarded(Guard::edit(&env.actor), pre, |tx| {
        put_id(tx, env, pre, id)?;
        tx.did_last();
        let line_ref = tx.line_ref(pre)?;
        tx.side.push(line_ref);
        Ok(())
    })
}

fn add_deps(
    tx: &mut Tx,
    task: TaskId,
    pres: &[TaskId],
    ids: &[FoundId],
) -> Result<()> {
    let line = tx.current(task).ok_or_else(gone)?;
    let mut words = Vec::new();
    {
        // many links: the line's deps in a set, dropped with this block
        let many: Option<HashSet<&[u8]>> =
            (ids.len() > FEW).then(|| line.deps().collect());
        let has = |id: &[u8]| {
            many.as_ref()
                .map_or_else(|| scan(line.deps(), id), |m| m.contains(id))
        };
        for (&pre, id) in pres.iter().zip(ids) {
            let (name, prereq) = (tx.name(task), tx.name(pre));
            if has(id.bytes()) {
                tx.say(name.of(Of::Waits(Waits::Already, vec![prereq])));
            } else {
                push_word(&mut words, &id.dep_word());
                tx.did(name.of(Of::Waits(Waits::Now, vec![prereq])));
            }
        }
    }
    let line = tx.append_tok(task, &line, &words)?;
    tx.set_line(task, line, Path::Action);
    Ok(())
}

/// Appends `word` to `words`, a space between.
fn push_word(words: &mut Vec<u8>, word: &str) {
    if !words.is_empty() {
        words.push(b' ');
    }
    words.extend_from_slice(word.as_bytes());
}

/// Makes `task` wait for the task whose id is `id`, as a side effect of
/// the operation. A task that waits already is left alone.
pub(super) fn wait_for(
    tx: &mut Tx,
    env: &Env<'_>,
    task: TaskId,
    id: &FoundId,
) -> Result<()> {
    tx.guarded(Guard::edit(&env.actor), task, |tx| {
        let line = tx.current(task).ok_or_else(gone)?;
        if !line.tags().deps.contains(&id.bytes()) {
            // The person named no word of it: see `anchored_line`.
            let dep = id.dep_word().into_bytes();
            let line = anchored_line(&line, env.clock.today_stamp(), |l| {
                l.with_token(&dep)
            });
            tx.set_line(task, line, Path::Action);
            let line_ref = tx.line_ref(task)?;
            tx.side.push(line_ref);
        }
        Ok(())
    })
}

/// Stops each waiting task waiting for each prerequisite.
///
/// # Errors
///
/// `no_task` for a prerequisite that is not there, and whatever the
/// rules refuse.
pub fn undep(
    env: &Env<'_>,
    waiting: &[Target],
    prereqs: &[Target],
) -> Result<Outcome> {
    run(env, "undep", false, |tx| {
        let pres = prerequisites(tx, prereqs)?;
        let mut ids = None;
        tx.each_edit(waiting, &env.actor, |tx, task| {
            if pres.len() <= FEW {
                return drop_few(tx, task, &pres);
            }
            if ids.is_none() {
                ids = Some(joined_ids(tx, &pres)?);
            }
            let ids = ids.as_deref().unwrap_or_default();
            drop_many(tx, task, &pres, ids)
        })
    })
}

fn drop_few(tx: &mut Tx, task: TaskId, pres: &[TaskId]) -> Result<()> {
    let mut line = tx.current(task).ok_or_else(gone)?;
    for &pre in pres {
        let (name, prereq) = (tx.name(task), tx.name(pre));
        let id = tx.named_id(pre)?.unwrap_or_default().to_vec();
        let (next, removed) = tx.remove_where(task, &line, |t| {
            t.is_tag(b"dep") && t.value == id
        })?;
        line = next;
        if removed == 0 {
            tx.say(name.of(Of::Waits(Waits::DoesNot, vec![prereq])));
        } else {
            tx.did(name.of(Of::Waits(Waits::NoLonger, vec![prereq])));
        }
    }
    tx.set_line_filed(task, line, Path::Action);
    Ok(())
}

/// The ids the `dep:` tags on `pres` name, joined by a space, which an id
/// does not hold.
fn joined_ids(tx: &Tx, pres: &[TaskId]) -> Result<Vec<u8>> {
    let mut joined = Vec::new();
    for (at, &pre) in pres.iter().enumerate() {
        if at > 0 {
            joined.push(b' ');
        }
        joined.extend_from_slice(tx.named_id(pre)?.unwrap_or_default());
    }
    Ok(joined)
}

/// An `undep` of many: the line is read once and cut once.
fn drop_many(
    tx: &mut Tx,
    task: TaskId,
    pres: &[TaskId],
    ids: &[u8],
) -> Result<()> {
    let line = tx.current(task).ok_or_else(gone)?;
    let set: HashSet<&[u8]> = ids.split(|&b| b == b' ').collect();
    let (cut, _) = tx.remove_where(task, &line, |t| {
        t.is_tag(b"dep") && set.contains(t.value)
    })?;
    let waited: HashSet<&[u8]> = line.deps().collect();
    for (&pre, id) in pres.iter().zip(ids.split(|&b| b == b' ')) {
        let (name, prereq) = (tx.name(task), tx.name(pre));
        if waited.contains(id) {
            tx.did(name.of(Of::Waits(Waits::NoLonger, vec![prereq])));
        } else {
            tx.say(name.of(Of::Waits(Waits::DoesNot, vec![prereq])));
        }
    }
    tx.set_line_filed(task, cut, Path::Action);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Held;
    use crate::list::TaskId;

    /// Prerequisites, the ones each task holds, how many some task lacks.
    type Row = (usize, &'static [&'static [usize]], usize);

    /// Prerequisites, and the ones each task holds, to how many some task
    /// lacks: a prerequisite held by all, in any word of the bits, is not.
    #[test]
    fn a_prerequisite_held_by_every_task_is_not_lacked() {
        let rows: &[Row] = &[
            (3, &[&[0], &[0, 2]], 2),
            (64, &[&[0, 63], &[63]], 63),
            (65, &[&[64], &[0, 64]], 64),
            (130, &[&[1, 64, 129], &[64, 129]], 128),
            (
                130,
                &[&[64, 65, 128], &[64, 65, 128], &[0, 64, 65, 128]],
                127,
            ),
        ];
        for &(n, tasks, lacked) in rows {
            let pres: Vec<_> = (0..n).map(TaskId::at).collect();
            let mut held = Held::new_in_order(pres.clone());
            for (i, task) in tasks.iter().enumerate() {
                let waits: Vec<_> = task.iter().map(|&j| pres[j]).collect();
                held.push(&waits, TaskId::at(n + i), tasks.len() - i);
            }
            assert_eq!(held.lacked(), lacked, "{n} {tasks:?}");
        }
    }
}

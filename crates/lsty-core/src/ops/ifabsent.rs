//! `add` with `if_absent`: a text that an open task already matches is
//! reported instead of added, and may give that task an id.

use std::{
    collections::{HashMap, hash_map::Entry},
    hash::{DefaultHasher, Hash, Hasher},
};

use super::{
    add::{NewLine, Wanted, append_id},
    env::Env,
    id::{Pick, own_id},
    ids::Taken,
    staged::{LineRef, Path, scanned},
    tx::{Tx, gone},
};
use crate::{
    errs::{Result, Source},
    list::TaskId,
    todotxt::{Kind, Line, TokenView, is_claim_key},
};

/// What became of one text of an add.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum How {
    /// A new line.
    Added,
    /// An open task was already there.
    Found,
    /// An open task was already there and got an id.
    Named,
}

/// The line one text ended up as.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    pub(super) line: LineRef,
    pub(super) how: How,
}

/// Whether `token` tells one task from another: all but these tags.
fn counts(token: &TokenView<'_>) -> bool {
    token.kind != Kind::Tag
        || !(matches!(token.key, b"id" | b"dep" | b"pri")
            || is_claim_key(token.key))
}

/// The words of a line that tell it apart from other tasks.
fn words(line: &Line) -> impl Iterator<Item = &[u8]> {
    line.tokens().filter(counts).map(|t| t.text)
}

/// A hash of the words of a line, each by its bytes.
fn words_hash(line: &Line) -> u64 {
    let mut hasher = DefaultHasher::new();
    words(line).for_each(|word| word.hash(&mut hasher));
    hasher.finish()
}

/// The first open row of the todo file for each text, for the asks of one
/// add. The first ask walks the rows, as one ask is cheaper than building
/// the table; the second builds it, and the rows the add inserts after
/// that enter it. A text is found by a hash of its words: a row found
/// is checked, and a hash that fits another text walks the rows.
#[derive(Default)]
pub(super) struct OpenWords {
    asked: bool,
    first: Option<HashMap<u64, usize>>,
}

impl OpenWords {
    /// A table that has the row `index` for the words of `line`.
    #[cfg(test)]
    pub(super) fn holding(line: &Line, index: usize) -> Self {
        let first = HashMap::from([(words_hash(line), index)]);
        Self {
            asked: true,
            first: Some(first),
        }
    }

    /// The first open row of `tx` with the words of `new`.
    pub(super) fn find(&mut self, tx: &Tx, new: &Line) -> Option<usize> {
        let same = |line: &Line| words(line).eq(words(new));
        if self.first.is_none() {
            if !std::mem::replace(&mut self.asked, true) {
                return tx.first_open(same);
            }
            self.first = Some(tx.first_by_words());
        }
        let first = self.first.as_ref()?;
        let index = *first.get(&words_hash(new))?;
        let hit = tx.with_row(index, |line, _| same(line));
        if hit == Some(true) {
            Some(index)
        } else {
            tx.first_open(same)
        }
    }

    /// Enters the row `index` the add inserted, unless a row before it
    /// has its words.
    pub(super) fn enter(&mut self, tx: &Tx, index: usize) {
        let Some(first) = &mut self.first else {
            return;
        };
        let Some(key) = tx.open_words(index) else {
            return;
        };
        match first.entry(key) {
            Entry::Vacant(at) => {
                at.insert(index);
            }
            Entry::Occupied(mut at) => {
                if tx.todo.position(index) < tx.todo.position(*at.get()) {
                    at.insert(index);
                }
            }
        }
    }
}

impl Tx {
    /// The row of the first open line of the todo file that is the task
    /// `new` describes: the one with the key id, else the first with the
    /// same text. A key id held by a done task or by the done file
    /// finds nothing, so that the add runs into the id rules.
    fn find_open(
        &self,
        open: &mut OpenWords,
        new: &Line,
        key: Option<&[u8]>,
    ) -> Option<usize> {
        if let Some(key) = key.filter(|key| self.held_count(key) != [0, 0]) {
            let mut first = None;
            self.each_holder(key, |at| {
                let open = at.source == Source::Todo && self.is_open(at.index);
                let placed = open.then(|| self.todo.position(at.index));
                let placed = placed.flatten().map(|pos| (pos, at.index));
                first = first.into_iter().chain(placed).min();
            });
            return first.map(|(_, index)| index);
        }
        open.find(self, new)
    }

    /// The first open row of the todo file for the hash of each text.
    fn first_by_words(&self) -> HashMap<u64, usize> {
        let mut first = HashMap::with_capacity(self.todo.order().len());
        for &index in self.todo.order() {
            scanned(1);
            if let Some(key) = self.open_words(index) {
                first.entry(key).or_insert(index);
            }
        }
        first
    }

    /// The hash of the words of the todo row `index`, when it is an open
    /// task.
    fn open_words(&self, index: usize) -> Option<u64> {
        let key = self.with_row(index, |line, _| {
            (!line.is_done()).then(|| words_hash(line))
        });
        key.flatten()
    }

    fn first_open(&self, hit: impl Fn(&Line) -> bool) -> Option<usize> {
        let order = self.todo.order().iter().copied();
        order.inspect(|_| scanned(1)).find(|&index| {
            self.with_row(index, |line, _| {
                !line.blank && !line.is_done() && hit(line)
            })
            .unwrap_or(false)
        })
    }

    /// Whether the todo row `index` is an open task.
    fn is_open(&self, index: usize) -> bool {
        self.with_row(index, |line, _| !line.blank && !line.is_done())
            .unwrap_or(false)
    }

    /// Calls `f` with the line of a todo row and its id, if it has one.
    /// A row as read is not parsed again.
    fn with_row<R>(
        &self,
        index: usize,
        f: impl FnOnce(&Line, Option<&[u8]>) -> R,
    ) -> Option<R> {
        let row = self.todo.rows().get(index)?;
        let task = row.task.and_then(|id| self.snap.task(id));
        if let (true, Some(task)) = (row.as_read(), task) {
            let id = self.snap.id_text(task);
            return Some(f(self.snap.line(task), id));
        }
        let line = row.line();
        let id = line.tags().id;
        Some(f(&line, id))
    }

    /// Decides what the add does with the open task that `new` matches:
    /// nothing, or give it an id. `None` when no task matches.
    ///
    /// # Errors
    ///
    /// `wrong_state` when the task has another id than the key, and
    /// whatever drawing or appending an id fails with.
    pub(super) fn settle(
        &mut self,
        env: &Env<'_>,
        new: &NewLine,
        (taken, open): (&mut Taken, &mut OpenWords),
    ) -> Result<Option<Placed>> {
        let key = new.key_id();
        let random = matches!(new.wanted, Wanted::Random);
        let Some(index) = self.find_open(open, &new.line, key) else {
            return Ok(None);
        };
        let line = self.todo.line_ref(index);
        let same = Placed {
            line,
            how: How::Found,
        };
        let have = self
            .with_row(index, |_, id| id.map(<[u8]>::to_vec))
            .flatten();
        // An id that finds no task is a line without one, where one is
        // wanted.
        let chosen = new.chosen_id();
        if let Some(task) =
            self.unfound(index).filter(|_| chosen.is_some() || random)
        {
            return self.renew(env, (task, line), Pick { chosen, taken });
        }
        match (have, key) {
            (Some(have), Some(key)) if have != key => {
                return Err(self.id_kept_error(line, &have));
            }
            (Some(_), _) => return Ok(Some(same)),
            (None, None) if !random => return Ok(Some(same)),
            (None, _) => {}
        }
        let id = match key {
            Some(key) => key.to_vec(),
            None => taken
                .draw(self.snapshot(), env.ids)?
                .to_string()
                .into_bytes(),
        };
        self.give_id(index, &id)?;
        self.side.push(line);
        Ok(Some(Placed {
            line,
            how: How::Named,
        }))
    }

    /// Gives the task of an add an id in place of one that finds none, as
    /// `lsty id` does; the add then finds it by the new id.
    fn renew(
        &mut self,
        env: &Env<'_>,
        (task, line): (TaskId, LineRef),
        pick: Pick<'_>,
    ) -> Result<Option<Placed>> {
        if own_id(self, env, task, pick)?.is_some() {
            self.did_last();
        }
        self.side.push(line);
        Ok(Some(Placed {
            line,
            how: How::Found,
        }))
    }

    /// The task of a todo row whose id, as read, does not find it, when it
    /// has one.
    fn unfound(&self, index: usize) -> Option<TaskId> {
        let row = self.todo.rows().get(index)?;
        let task = row.task.filter(|_| row.as_read())?;
        let found = self.snap.task(task)?;
        let bad = self.snap.id_text(found).is_some()
            && self.snap.found_text(found).is_none();
        bad.then_some(task)
    }

    fn give_id(&mut self, index: usize, id: &[u8]) -> Result<()> {
        let row = self.todo.row_mut(index).ok_or_else(gone)?;
        row.raw = append_id(&row.line(), id)?;
        row.path = row.path.max(Path::Action);
        Ok(())
    }
}

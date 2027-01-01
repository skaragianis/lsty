//! Giving the dependents of a moved task their `dep:` back.

mod loose;

use std::{
    cell::OnceCell,
    cmp::Reverse,
    collections::{HashMap, HashSet},
    iter, mem,
    sync::Arc,
};

pub(super) use loose::has_loose;

use self::loose::Off;
use super::{cascade::follow, landing::Stand, staged::Row, tx::Tx};
use crate::{
    errs::{Clause, FoundId, Losses, Name, Nr, text_of},
    todotxt::{Line, Stamp, TokenView, anchored_cut, head_len, raw_deps},
};

/// A dependent that a delete unlinked: where its line is now, and its
/// text before the delete and after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relink {
    /// The number of its line in the todo file; `None` when the line is
    /// known to be gone.
    pub nr: Option<Nr>,
    /// An outside edit moved the line or made it a twin: it is not to be
    /// written on, whatever it reads.
    pub lost: bool,
    /// An undo or redo of the step that cut or took it was refused for a
    /// loop: where its link would be on one, the paste leaves it off and says
    /// so.
    pub loose: bool,
    /// The line before the delete took `dep:` from it.
    pub before: Arc<[u8]>,
    /// The line as the delete left it.
    pub after: Arc<[u8]>,
    /// The delete before it that unlinked the dependent from the id, when no
    /// paste took that: its place in the list of [`OldCut`]s that comes along.
    pub older: Option<u32>,
}

/// An older delete that unlinked a dependent, as [`Relink`] tells the last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldCut {
    /// As [`Relink::before`].
    pub before: Arc<[u8]>,
    /// As [`Relink::after`].
    pub after: Arc<[u8]>,
    /// As [`Relink::older`].
    pub older: Option<u32>,
}

/// An own line that went in as a move, or as a copy.
pub(super) struct Moved<'a> {
    /// Its id, or empty.
    pub(super) id: Vec<u8>,
    /// The new id of a copy, which its dependents wait for instead.
    pub(super) copy: Option<FoundId>,
    /// The dependents of the id, each once, on one line of the id alone.
    pub(super) relink: &'a [Relink],
    /// Their older cuts.
    pub(super) older: &'a [OldCut],
}

/// Why a dependent was not given its `dep:` back.
enum Loss {
    /// It is on no line.
    Gone,
    /// The list lost it: it names no row.
    Lost,
    /// Its row, which changed since.
    Changed(Box<Name>),
    /// Its link would be on a loop: its row, and the loop where that is named.
    Loop(Box<Name>, Vec<Name>),
}

impl Losses {
    /// Adds the `loss` of one of the `all` dependents of the line.
    fn add(&mut self, loss: Loss, all: usize) {
        match loss {
            Loss::Gone => self.gone += 1,
            Loss::Lost => self.lost += 1,
            Loss::Changed(name) => {
                if self.changed.is_empty() {
                    // room for no more than it needs: a name is long
                    self.changed.reserve_exact(all.min(4));
                }
                self.changed.push(*name);
            }
            Loss::Loop(name, path) if path.is_empty() => {
                self.looped.push(*name);
            }
            Loss::Loop(_, path) => self.path = path,
        }
    }
}

/// Restores the dependents of the pasted lines, on the day `today`, and
/// says so. Loose links are left off where they would be on a loop: with one,
/// `named` has the tasks, by index, that the lines pasted wait for.
pub(super) fn relink(
    tx: &mut Tx,
    mut moved: Vec<Moved<'_>>,
    named: Option<Vec<usize>>,
    today: Stamp,
) {
    let copies = copies_of(&moved);
    let mut paste = Pasted {
        copies: &copies,
        moved: &moved,
        today,
        off: None,
        by_id: OnceCell::new(),
    };
    paste.off = named.and_then(|named| tx.on_loops(&paste, &named));
    let mut nrs = Vec::new();
    let mut back = HashSet::new();
    let mut unrestored = Vec::new();
    for (at, line) in oldest_first(&moved) {
        let mut losses = Losses::default();
        for dependent in line.relink {
            match tx.restore(&paste, line, dependent) {
                Ok(Some(nr)) if back.insert(nr.row()) => nrs.push(nr),
                Ok(_) => {}
                Err(loss) => losses.add(loss, line.relink.len()),
            }
        }
        if losses != Losses::default() {
            losses.changed.sort_by_key(|n| n.place);
            losses.looped.sort_by_key(|n| n.place);
            unrestored.push((at, losses));
        }
    }
    unrestored.sort_by_key(|(at, _)| *at);
    if !nrs.is_empty() {
        nrs.sort_by_key(|n| n.place);
        tx.say(Clause::Relinked(nrs));
    }
    if !unrestored.is_empty() {
        let named = unrestored.into_iter().map(|(at, losses)| Losses {
            id: text_of(mem::take(&mut moved[at].id)),
            ..losses
        });
        tx.say(Clause::Unrestored(named.collect()));
    }
}

/// The lines of `moved` with dependents, each with its place, the one whose
/// cut found a longer line first: an older cut found the links that later
/// ones took too, and gives a dependent all of them in one write. Links that
/// can only be put at the end of a dependent come there in this order too.
fn oldest_first<'a>(moved: &'a [Moved<'a>]) -> Vec<(usize, &'a Moved<'a>)> {
    let mut carry: Vec<_> = (moved.iter().enumerate())
        .filter(|(_, m)| !m.relink.is_empty())
        .collect();
    let found = |m: &Moved<'_>| m.relink.first().map(|r| r.before.len());
    carry.sort_by_key(|(_, m)| Reverse(found(m)));
    carry
}

/// For each id of `moved` that went in only as a copy, the copy's id.
fn copies_of(moved: &[Moved<'_>]) -> HashMap<Vec<u8>, FoundId> {
    let mut copies: HashMap<_, _> = (moved.iter())
        .filter_map(|m| m.copy.clone().map(|copy| (m.id.clone(), copy)))
        .collect();
    // most pastes make none
    if !copies.is_empty() {
        for line in moved.iter().filter(|m| m.copy.is_none()) {
            copies.remove(&line.id);
        }
    }
    copies
}

/// The lines of one paste, to ask which of them give a dependent a link.
struct Pasted<'a> {
    copies: &'a HashMap<Vec<u8>, FoundId>,
    moved: &'a [Moved<'a>],
    /// The day of the paste: the creation date a cut of lsty's may have put
    /// in front of a dependent since.
    today: Stamp,
    /// The links it leaves off, if it may leave off any.
    off: Option<Off<'a>>,
    /// The lines that carry dependents, by id, once one is asked for.
    by_id: OnceCell<HashMap<&'a [u8], Giver<'a>>>,
}

/// The dependents of one pasted line, to find one by its line number.
struct Giver<'a> {
    relink: &'a [Relink],
    older: &'a [OldCut],
    /// They in the order of their line numbers, once one is asked for.
    sorted: OnceCell<Vec<&'a Relink>>,
}

/// The line before the cut of `relink`, or one of its `older` ones, whose
/// links a paste gives back: the one that left the dependent as `orig`, the
/// line as read, or else as `orig` but for links other writes took or gave
/// since, the last of them `today`.
fn cut_of<'r>(
    relink: &'r Relink,
    older: &'r [OldCut],
    orig: &[u8],
    today: Stamp,
) -> Option<&'r Arc<[u8]>> {
    if relink.lost {
        return None;
    }
    let at = |at: Option<u32>| older.get(at? as usize);
    let cuts = || {
        let olds = iter::successors(at(relink.older), move |c| at(c.older));
        let olds = olds.map(|c| (&c.before, &c.after));
        iter::once((&relink.before, &relink.after)).chain(olds)
    };
    cuts()
        .find(|(_, after)| *orig == ***after)
        .or_else(|| cuts().find(|(_, a)| same_but_links(a, orig, today)))
        .map(|(before, _)| before)
}

/// Whether the line `left`, as a cut left it, and `orig` are one but for
/// `dep:` links, and for the creation date that a later cut put in front of
/// a text which would else read as a stamp: `today`, the day it was made.
/// Their words say it without a parse, where none is quoted, each `dep:` is
/// surely a link and the stamps of both are as long: a link put in front of
/// one makes it text.
fn same_but_links(left: &[u8], orig: &[u8], today: Stamp) -> bool {
    let link = |w: &[u8]| {
        let id = w.strip_prefix(b"dep:").filter(|id| !id.is_empty());
        id.is_some_and(|id| id.iter().all(u8::is_ascii_alphanumeric))
    };
    let words = |raw| {
        let words = <[u8]>::split(raw, |b| *b == b' ');
        words.filter(|w| !link(w))
    };
    let quotes = [left, orig].iter().any(|raw| raw.contains(&b'`'));
    let stamps = || head_len(left) == head_len(orig);
    !quotes && words(left).eq(words(orig)) && stamps()
        || cut_alike(left, orig, today)
}

/// Whether a cut of the links that only `left` has, made `today`, writes
/// `orig`, less those only it has; or else a cut of every link writes one
/// line of both, as where a link both have stands elsewhere.
fn cut_alike(left: &[u8], orig: &[u8], today: Stamp) -> bool {
    let (left, orig) = (Line::parse(left), Line::parse(orig));
    let link = |t: &TokenView<'_>| t.is_tag(b"dep");
    let had: HashSet<&[u8]> = left.deps().collect();
    let has: HashSet<&[u8]> = orig.deps().collect();
    let gone = |t: &TokenView<'_>| link(t) && !has.contains(t.value);
    let new = |t: &TokenView<'_>| link(t) && !had.contains(t.value);
    let bare = |line: &Line| line.cut_checked(link).ok();
    let one = |a: Option<Line>, b: Option<Line>| {
        a.zip(b).is_some_and(|(a, b)| a.raw() == b.raw())
    };
    one(anchored_cut(&left, today, gone), orig.cut_checked(new).ok())
        || one(bare(&left), bare(&orig))
}

impl Pasted<'_> {
    /// Whether a pasted line with the id `id` gives the dependent on line
    /// `nr`, which reads `orig`, its link back, as [`Tx::restore`] does for
    /// that line.
    fn gives(&self, id: &[u8], nr: Option<Nr>, orig: &[u8]) -> bool {
        if self.off.as_ref().is_some_and(|o| o.of(nr, id).is_some()) {
            return false;
        }
        let by_id = self.by_id.get_or_init(|| {
            let carry = self.moved.iter().filter(|m| !m.relink.is_empty());
            let givers = carry.map(|m| {
                let giver = Giver {
                    relink: m.relink,
                    older: m.older,
                    sorted: OnceCell::new(),
                };
                (&m.id[..], giver)
            });
            givers.collect()
        });
        let Some(giver) = by_id.get(id) else {
            return false;
        };
        let sorted = giver.sorted.get_or_init(|| {
            let mut all: Vec<_> = giver.relink.iter().collect();
            all.sort_unstable_by_key(|r| r.nr);
            all
        });
        let at = sorted.binary_search_by_key(&nr, |r| r.nr);
        at.is_ok_and(|at| {
            cut_of(sorted[at], giver.older, orig, self.today).is_some()
        })
    }

    /// The line that a cut left as `row` was read, as it found it: less each
    /// `dep:` it took and the paste does not give back, and with each on an id
    /// copied made one on the copy. `None` when its text would then read as
    /// a stamp.
    fn before_cut(
        &self,
        cut: &Arc<[u8]>,
        nr: Option<Nr>,
        row: &Row,
    ) -> Option<Line> {
        let had = &row.orig;
        // sized at once: a set that grows hashes them all again
        let mut still = HashSet::with_capacity(raw_deps(had).count());
        still.extend(raw_deps(had));
        let lost = |t: &TokenView<'_>| {
            t.is_tag(b"dep")
                && !still.contains(t.value)
                && !self.gives(t.value, nr, had)
        };
        let line = Line::parse_shared(cut).cut_checked(lost).ok()?;
        if self.copies.is_empty() {
            return Some(line);
        }
        // a `dep:` it still has, no cut took
        let copy =
            |d: &[u8]| self.copies.get(d).filter(|_| !still.contains(d));
        follow(copy, &line)
    }
}

impl Tx {
    /// Gives the dependent of `relink` back the `dep:` a cut took: its name,
    /// or why not. The first line of the paste to give it one writes all
    /// that the paste gives it, in place ([`Pasted::before_cut`]); where that
    /// can't be, each line puts its own at the end. A dependent that waits
    /// for the line's id again is left as it is, unsaid.
    fn restore(
        &mut self,
        paste: &Pasted<'_>,
        line: &Moved<'_>,
        relink: &Relink,
    ) -> Result<Option<Name>, Loss> {
        let index = self.dependent_of(relink)?;
        let at = self.todo.line_ref(index);
        let position = self.todo.position(index);
        let name =
            Self::named_at(at, position, None).map_err(|_| Loss::Gone)?;
        let row = &self.todo.rows()[index];
        let waits = |line: &[u8], id: &[u8]| raw_deps(line).any(|d| d == id);
        if waits(&row.orig, &line.id) {
            return Ok(None);
        }
        let copy = paste.copies.get(&line.id);
        let id = copy.map_or(&line.id[..], FoundId::bytes);
        if waits(&row.raw, id) {
            return Ok(Some(name));
        }
        let off = paste.off.as_ref();
        if let Some(path) = off.and_then(|o| o.of(relink.nr, &line.id)) {
            return Err(Loss::Loop(Box::new(name), path.take()));
        }
        let cut = cut_of(relink, line.older, &row.orig, paste.today);
        let back = cut.and_then(|cut| {
            let whole = paste
                .before_cut(cut, relink.nr, row)
                // with every link the line has now, in its order
                .filter(|whole| {
                    let mut has = whole.deps();
                    raw_deps(&row.raw).all(|now| has.any(|d| d == now))
                });
            let appended = || {
                let dep = [b"dep:", id].concat();
                Line::parse_shared(&row.raw).append_token(&dep).ok()
            };
            whole.or_else(appended)
        });
        let Some(back) = back else {
            return Err(Loss::Changed(Box::new(name)));
        };
        debug_assert!(
            waits(back.raw(), id),
            "each dependent comes once, on one line of the id"
        );
        if let Some(row) = self.todo.row_mut(index) {
            row.set_line(back);
        }
        self.side.push(at);
        Ok(Some(name))
    }

    /// The row the dependent of `relink` stands on, or whether it is gone
    /// (taken out, here or behind the action) or the list lost it: moved,
    /// twinned or edited behind the action.
    fn dependent_of(&self, relink: &Relink) -> Result<usize, Loss> {
        if relink.lost {
            return Err(Loss::Lost);
        }
        let index = match self.landing.stand(relink.nr.map(Nr::index)) {
            Stand::At(index) => index,
            Stand::Gone => return Err(Loss::Gone),
            Stand::Lost => return Err(Loss::Lost),
        };
        let blank = |row: &Row| Line::is_blank_text(&row.orig);
        if self.todo.rows().get(index).is_none_or(blank) {
            return Err(Loss::Gone);
        }
        Ok(index)
    }
}

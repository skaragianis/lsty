//! Giving the dependents of a moved task their `dep:` back.

mod loose;

use std::{
    cell::OnceCell,
    cmp::Reverse,
    collections::{HashMap, HashSet},
    iter, mem,
    sync::Arc,
};

pub(super) use loose::Waits;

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

/// Why a dependent was not given its `dep:` back, with its row where it has
/// one. In the order in which a message says them of one id.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Loss {
    /// It is on no line.
    Gone,
    /// The list lost it: it names no row.
    Lost,
    /// Its row changed since.
    Changed(usize),
    /// Its link would be on the loop that the message names.
    Loop,
    /// Its link would be on a loop.
    Looped(usize),
}

/// Restores the dependents of the pasted lines and says so. Loose links are
/// left off where they would be on a loop: with one, `waits` is what the lines
/// pasted wait for.
pub(super) fn relink(
    tx: &mut Tx,
    mut moved: Vec<Moved<'_>>,
    waits: Option<Waits>,
) {
    let copies = copies_of(&moved);
    let mut paste = Pasted {
        copies: &copies,
        moved: &moved,
        off: None,
        by_id: OnceCell::new(),
    };
    paste.off = waits.and_then(|waits| tx.on_loops(&paste, &waits));
    let mut nrs = Vec::new();
    let mut back = HashSet::new();
    let mut losses = Vec::new();
    for (at, line) in oldest_first(&moved) {
        for dependent in line.relink {
            match tx.restore(&paste, line, dependent) {
                Ok(Some(row)) if back.insert(row) => nrs.push(row),
                Ok(_) => {}
                Err(loss) => losses.push((at, loss)),
            }
        }
    }
    let mut path = paste.off.map_or_default(Off::into_loop);
    if !nrs.is_empty() {
        nrs.sort_unstable();
        let names = nrs.into_iter().filter_map(|row| tx.todo_name(row));
        tx.say(Clause::Relinked(names.collect()));
    }
    if !losses.is_empty() {
        losses.sort_unstable();
        let of_line = losses.chunk_by(|(a, _), (b, _)| a == b);
        let of_line = of_line.map(|of| {
            let id = mem::take(&mut moved[of[0].0].id);
            tx.losses(id, of, &mut path)
        });
        tx.say(Clause::Unrestored(of_line.collect()));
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

/// The line before and after the cut of `relink` and each of its `older`
/// ones, the last first.
fn cuts<'r>(
    relink: &'r Relink,
    older: &'r [OldCut],
) -> impl Iterator<Item = [&'r Arc<[u8]>; 2]> {
    let at = |at: Option<u32>| older.get(at? as usize);
    let olds = iter::successors(at(relink.older), move |c| at(c.older));
    let olds = olds.map(|c| [&c.before, &c.after]);
    iter::once([&relink.before, &relink.after]).chain(olds)
}

/// Whether the line `left`, as a cut left it, and `orig` are one but for
/// `dep:` links, and for the creation date that a later cut put in front of
/// a text which would else read as a stamp: the `day` it was made, asked of
/// each id whose link it cut, where it may have put one.
/// Their words say it without a parse, where none is quoted, each `dep:` is
/// surely a link and the stamps of both are as long: a link put in front of
/// one makes it text. They say that it is not where none left is empty, for
/// a cut may take a blank with the link, or holds a `dep:`, as a link beside
/// a tab does.
fn same_but_links(
    left: &[u8],
    orig: &[u8],
    day: impl Fn(&[u8]) -> Option<Stamp>,
) -> bool {
    let link = |w: &[u8]| {
        let id = w.strip_prefix(b"dep:").filter(|id| !id.is_empty());
        id.is_some_and(|id| id.iter().all(u8::is_ascii_alphanumeric))
    };
    let words = |raw| {
        let words = <[u8]>::split(raw, |b| *b == b' ');
        words.filter(|w| !link(w))
    };
    let plain =
        |w: &[u8]| !w.is_empty() && !w.windows(4).any(|w| w == b"dep:");
    let quotes = [left, orig].iter().any(|raw| raw.contains(&b'`'));
    if !quotes && head_len(left) == head_len(orig) {
        if words(left).eq(words(orig)) {
            return true;
        }
        if words(left).chain(words(orig)).all(plain) {
            debug_assert!(!cut_alike(left, orig, day), "the words tell");
            return false;
        }
    }
    cut_alike(left, orig, day)
}

/// Whether a cut of the links that only `left` has, made on the `day` of one
/// of them where it puts a date, writes `orig`, less those only it has; or
/// else a cut of every link writes one line of both, as where a link both
/// have stands elsewhere.
fn cut_alike(
    left: &[u8],
    orig: &[u8],
    day: impl Fn(&[u8]) -> Option<Stamp>,
) -> bool {
    let (left, orig) = (Line::parse(left), Line::parse(orig));
    let link = |t: &TokenView<'_>| t.is_tag(b"dep");
    let had: HashSet<&[u8]> = left.deps().collect();
    let has: HashSet<&[u8]> = orig.deps().collect();
    let gone = |t: &TokenView<'_>| link(t) && !has.contains(t.value);
    let new = |t: &TokenView<'_>| link(t) && !had.contains(t.value);
    let bare = |line: &Line| line.cut_checked(link).ok();
    let one = |a: Option<Line>, b: Option<&Line>| {
        a.zip(b).is_some_and(|(a, b)| a.raw() == b.raw())
    };
    let old = orig.cut_checked(new).ok();
    let cut = left.cut_checked(gone).map_or_else(
        |_| {
            let ids = left.deps().filter(|id| !has.contains(id));
            let mut lines = ids.map(|id| anchored_cut(&left, day(id)?, gone));
            lines.any(|line| one(line, old.as_ref()))
        },
        |line| one(Some(line), old.as_ref()),
    );
    cut || one(bare(&left), bare(&orig).as_ref())
}

impl Pasted<'_> {
    /// Whether a pasted line with the id `id` gives the dependent on line
    /// `nr`, which reads `orig`, its link back, as [`Tx::restore`] does for
    /// that line.
    fn gives(&self, id: &[u8], nr: Option<Nr>, orig: &[u8]) -> bool {
        if self.off.as_ref().is_some_and(|o| o.has(nr, id)) {
            return false;
        }
        let giver = self.giver(id, nr);
        giver.is_some_and(|(relink, older)| {
            self.cut_of(relink, older, orig).is_some()
        })
    }

    /// The date that a cut of the line with the id `id` put in front of the
    /// dependent on line `nr`. Only a cut that the paste holds shows one: any
    /// other date may be the person's.
    fn dated(&self, id: &[u8], nr: Option<Nr>) -> Option<Stamp> {
        let (relink, older) = self.giver(id, nr)?;
        let [_, after] = cuts(relink, older)
            .find(|[before, after]| head_len(*before) < head_len(*after))?;
        Line::parse(after).created_stamp()
    }

    /// The line before the cut of `relink`, or one of its `older` ones, whose
    /// links a paste gives back: the one that left the dependent as `orig`,
    /// the line as read, or else as `orig` but for links other writes took or
    /// gave since.
    fn cut_of<'r>(
        &self,
        relink: &'r Relink,
        older: &'r [OldCut],
        orig: &[u8],
    ) -> Option<&'r Arc<[u8]>> {
        if relink.lost {
            return None;
        }
        let day = |id: &[u8]| self.dated(id, relink.nr);
        let alike = |a: &[u8]| same_but_links(a, orig, day);
        cuts(relink, older)
            .find(|[_, after]| *orig == ***after)
            .or_else(|| cuts(relink, older).find(|[_, after]| alike(after)))
            .map(|[before, _]| before)
    }

    /// The dependent on line `nr` of the pasted line with the id `id`, with
    /// the older cuts of that line.
    fn giver(
        &self,
        id: &[u8],
        nr: Option<Nr>,
    ) -> Option<(&Relink, &[OldCut])> {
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
        let giver = by_id.get(id)?;
        let sorted = giver.sorted.get_or_init(|| {
            let mut all: Vec<_> = giver.relink.iter().collect();
            all.sort_unstable_by_key(|r| r.nr);
            all
        });
        let at = sorted.binary_search_by_key(&nr, |r| r.nr).ok()?;
        Some((sorted.get(at)?, giver.older))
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
    /// The task on row `index` of the todo file, by its line as written.
    fn todo_name(&self, index: usize) -> Option<Name> {
        let at = self.todo.position(index);
        // its number is not written out until it is asked for
        let typed = Some(String::new());
        Self::named_at(self.todo.line_ref(index), at, typed).ok()
    }

    /// The `losses` of one line, in order, as a message says them; `path` is
    /// the loop it names.
    fn losses(
        &self,
        id: Vec<u8>,
        losses: &[(usize, Loss)],
        path: &mut Vec<Name>,
    ) -> Losses {
        let mut said = Losses {
            id: text_of(id),
            ..Losses::default()
        };
        let add = |names: &mut Vec<_>, row| {
            if names.is_empty() {
                // room for no more than it needs: a name is long
                names.reserve_exact(losses.len().min(4));
            }
            names.extend(self.todo_name(row));
        };
        for &(_, loss) in losses {
            match loss {
                Loss::Gone => said.gone += 1,
                Loss::Lost => said.lost += 1,
                Loss::Changed(row) => add(&mut said.changed, row),
                Loss::Loop => said.path = mem::take(path),
                Loss::Looped(row) => add(&mut said.looped, row),
            }
        }
        said
    }

    /// Gives the dependent of `relink` back the `dep:` a cut took: its row,
    /// or why not. The first line of the paste to give it one writes all
    /// that the paste gives it, in place ([`Pasted::before_cut`]); where that
    /// can't be, each line puts its own at the end. A dependent that waits
    /// for the line's id again is left as it is, unsaid.
    fn restore(
        &mut self,
        paste: &Pasted<'_>,
        line: &Moved<'_>,
        relink: &Relink,
    ) -> Result<Option<usize>, Loss> {
        let index = self.dependent_of(relink)?;
        if let Some(off) = &paste.off
            && off.has(relink.nr, &line.id)
        {
            return Err(if off.is_named(relink.nr, &line.id) {
                Loss::Loop
            } else {
                Loss::Looped(index)
            });
        }
        let row = &self.todo.rows()[index];
        let waits = |line: &[u8], id: &[u8]| raw_deps(line).any(|d| d == id);
        if waits(&row.orig, &line.id) {
            return Ok(None);
        }
        let copy = paste.copies.get(&line.id);
        let id = copy.map_or(&line.id[..], FoundId::bytes);
        if waits(&row.raw, id) {
            return Ok(Some(index));
        }
        let cut = paste.cut_of(relink, line.older, &row.orig);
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
            return Err(Loss::Changed(index));
        };
        debug_assert!(
            waits(back.raw(), id),
            "each dependent comes once, on one line of the id"
        );
        if let Some(row) = self.todo.row_mut(index) {
            row.set_line(back);
        }
        self.side.push(self.todo.line_ref(index));
        Ok(Some(index))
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

//! The `--expect` guard: "is task NR still the one I mean?".

use std::{borrow::Cow, collections::HashSet, io::Write};

use super::refs::{Target, resolve};
use crate::{
    errs::{
        ById, Clause, Code, Error, Field, Given, Hint, Msg, Refusal, Result,
        Source, Verb, lossy,
    },
    list::{FoundId, Snapshot, Task, expect_arg},
    query::contains,
    todotxt::{Kind, Line},
    visible::{is_squashed, write_squashed},
};

/// How many targets with neither a step nor an id that finds them
/// [`id_hint`] asks before it gives up. `id` alone goes on, and only to the
/// lines with no id, which always have a step.
const IN_VAIN: usize = 2;

/// Names each of `targets` by the id that finds its task, in whichever file
/// that is; false, leaving all as they are, when one has none.
pub fn name_by_id(snap: &Snapshot, targets: &mut [&mut Target]) -> bool {
    let ids = targets
        .iter()
        .map(|t| snap.found_id(resolve(snap, t).ok()?));
    let Some(ids) = ids.collect::<Option<Vec<_>>>() else {
        return false;
    };
    for (target, id) in targets.iter_mut().zip(ids) {
        target.take_id(id.id().clone());
    }
    true
}

/// The hint that gives an agent the way to name `targets` by id. When an
/// id finds each, a todo.txt task, that id: in `call` (the command and, if
/// it is one number and plain, the arguments after it), the call itself
/// run with it; else the id to use for each number. Otherwise, for the
/// first target that `command` is not the verb `passing` gives for (else
/// the first), that verb of the line it gives with the text of that line as
/// its guard, so that running it as given works: `lsty id` for a task with
/// no such id, and the step that reaches a done.txt line by number. Where
/// none passes, the id of the task; a target no id finds then is passed over
/// (`IN_VAIN`), and nothing is given when that leaves none.
///
/// # Errors
///
/// Of the first target that [`resolve`] refuses: `expect_mismatch` when
/// its guard does not hold, `no_task` when it has none and names no task.
pub fn id_hint<'s>(
    snap: &'s Snapshot,
    targets: &[&Target],
    (command, plain, given): (&str, Option<&[String]>, Given),
    passing: impl Fn(&Target, &'s Task) -> Option<(Verb, &'s Task)>,
) -> Result<Msg> {
    let tasks = targets.iter().map(|t| resolve(snap, t));
    let tasks: Vec<&Task> = tasks.collect::<Result<_>>()?;
    let ids = || {
        targets.iter().zip(&tasks).map(|(target, task)| {
            let id = snap.found_id(task);
            id.filter(|_| task.source() == Source::Todo)
                .map(FoundId::text)
                .ok_or((target, task))
        })
    };
    let all: std::result::Result<Vec<_>, _> = ids().collect();
    let Ok(ids) = all else {
        let asked = ids().filter_map(std::result::Result::err);
        let asked = asked.map(|(target, task)| (*target, *task));
        let step = first_step(snap, command, asked, passing);
        let Some((target, task, step)) = step else {
            return Ok(Msg::default());
        };
        let handle = target.handle();
        let by = if let Some((verb, line)) = step {
            let expect = expect_arg(snap, line);
            let handle = if line == task { handle } else { line.handle() };
            ById::Use(verb, handle, expect, verb.takes(given))
        } else {
            let id = snap.found_id(task);
            ById::Each(id.map(|id| (id.text(), handle)).into_iter().collect())
        };
        return Ok(Hint::ById(by).into());
    };
    if let (Some(rest), [id]) = (plain, &ids[..]) {
        let call = ById::Call(id.clone(), command.to_owned(), rest.to_vec());
        return Ok(Hint::ById(call).into());
    }
    // A number given twice is named once.
    let mut seen = HashSet::new();
    let handles = targets.iter().map(|t| t.handle());
    let each = (ids.into_iter().zip(handles))
        .filter(|(_, handle)| seen.insert(handle.clone()))
        .collect();
    Ok(Hint::ById(ById::Each(each)).into())
}

/// A target, its task and the step that passes for it.
type Asked<'a, 's> = (&'a Target, &'s Task, Option<(Verb, &'s Task)>);

/// Whether `in_vain` targets asked in vain end the search ([`IN_VAIN`]).
const fn gives_up(id: bool, in_vain: usize) -> bool {
    in_vain == IN_VAIN && !id
}

/// Whether the command is `id` and need not ask for the step of `task`: once
/// it is the step of one line (`own`), any but one of done.txt with no id;
/// or once it has asked [`IN_VAIN`] in vain, a line with an id. Such a
/// line may have another step all the same, where its new id closes a loop.
fn goes_past(
    snap: &Snapshot,
    task: &Task,
    (id, own, in_vain): (bool, bool, usize),
) -> bool {
    let known = || {
        let open = own && task.source() == Source::Todo;
        open || snap.id_text(task).is_some()
    };
    id && (own || in_vain == IN_VAIN) && known()
}

/// The first of `targets` that `command` is not the verb `passing` gives
/// for, else the first, past those [`IN_VAIN`] tells of. Each is asked once
/// at most: a later answer may know less.
fn first_step<'a, 's>(
    snap: &'s Snapshot,
    command: &str,
    targets: impl Iterator<Item = (&'a Target, &'s Task)>,
    passing: impl Fn(&Target, &'s Task) -> Option<(Verb, &'s Task)>,
) -> Option<Asked<'a, 's>> {
    let id = command == Verb::Id.name();
    let (mut first, mut own, mut in_vain) = (None, None, 0);
    for (target, task) in targets {
        if gives_up(id, in_vain) {
            break;
        }
        if goes_past(snap, task, (id, own.is_some(), in_vain)) {
            continue;
        }
        let step = passing(target, task);
        let verb = step.map(|(verb, _)| verb);
        if own == Some(verb) {
            continue;
        }
        if verb.is_none() && snap.found_id(task).is_none() {
            in_vain += 1;
        } else if verb.is_some_and(|verb| verb.name() == command) {
            own = Some(verb);
            first = Some((target, task, step));
        } else {
            return Some((target, task, step));
        }
    }
    first
}

#[cfg(test)]
thread_local! {
    /// How many bytes a search for a guard found to be shared.
    pub(super) static COMPARED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// The text a caller expects a task to have, and how strictly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Expect {
    text: Vec<u8>,
    exact: bool,
}

impl Expect {
    /// A guard for `text`. An exact guard holds when the text equals the
    /// task's text; a loose one when it is a fragment of the raw line or
    /// of the text. Both are compared as seen, or, for a guard with a
    /// character that is seen as a picture, as the JSON gives them. A guard
    /// with nothing to see is exact: it is for a task with no text.
    pub(crate) fn new(text: impl Into<Vec<u8>>, exact: bool) -> Self {
        Self {
            text: text.into(),
            exact,
        }
    }

    fn holds(&self, snap: &Snapshot, task: &Task) -> bool {
        let line = snap.line(task);
        // the whole text, as a hint gives it: nothing to copy or squash
        let mut words = line.of_kind(Kind::Word).map(|t| t.text);
        let first = words.next().and_then(|w| self.text.strip_prefix(w));
        let rest = words.try_fold(first, |rest, w| {
            Some(rest?.strip_prefix(b" ")?.strip_prefix(w))
        });
        if rest.flatten().is_some_and(<[u8]>::is_empty) {
            return true;
        }
        self.holds_drawn(line)
    }

    /// The rest of [`Self::holds`], for a guard that is not the whole text.
    /// Out of line, so that one that is does not pay for its registers.
    #[inline(never)]
    fn holds_drawn(&self, line: &Line) -> bool {
        let (want, longer) = squashed(&self.text, true);
        let raw = longer.is_some();
        if self.exact || want.is_empty() {
            return squashed(&line.text(), raw).0 == want;
        }
        let held = |text: &[u8]| {
            let (text, most) = squashed(text, raw);
            if raw {
                // what drawing adds to a part it adds to the whole as well
                longer <= most && is_part(&text, &want)
            } else {
                contains(&text, &want, <[u8]>::eq)
            }
        };
        held(line.raw()) || {
            let text = line.text();
            // an ordinary guard is looked for faster than a piece is told
            let once = if raw {
                is_piece(line, &text)
            } else {
                text == line.raw()
            };
            !once && held(&text)
        }
    }
}

/// Whether `line` has its whole `text` in one piece, squashed as well: from
/// its first word on, and with no character that goes on behind it. What is
/// no part of the line is then no part of the text.
fn is_piece(line: &Line, text: &[u8]) -> bool {
    let first = line.of_kind(Kind::Word).next();
    let from = first.and_then(|word| line.raw().get(word.start..));
    let behind = from.and_then(|from| from.strip_prefix(text));
    behind.is_some_and(|b| b.first().is_none_or(u8::is_ascii))
}

/// [`drawn`] in the form a guard is compared in: `own`, as the JSON gives it,
/// for one with a raw character, else as a person sees it. A text that is
/// squashed is both, and not copied.
fn squashed(text: &[u8], own: bool) -> (Cow<'_, [u8]>, Option<usize>) {
    if is_squashed(text) {
        return (text.into(), None);
    }
    let (text, more) = if own {
        drawn::<true>(text)
    } else {
        drawn::<false>(text)
    };
    (text.into(), more)
}

/// Whether `want` is a part of `text`. It is not [`contains`] because that
/// reads a long run, or a few characters again and again, anew at each place.
/// Here a word of bits goes over the text once, and stops only at a place that
/// has the first [`HEAD`] bytes. The next stop is more than half of what that
/// shares farther on or, in a repeat, past the places that cannot hold: so the
/// bytes read again are a few times those of the text at most, whatever it is.
/// Out of line: the loop of [`contains`] beside it needs the registers.
#[inline(never)]
pub(super) fn is_part(text: &[u8], want: &[u8]) -> bool {
    let Some(last) = text.len().checked_sub(want.len()) else {
        return false;
    };
    let head = want.len().min(HEAD);
    let mut starts = Starts::new(text, want, head);
    let mut repeats = Repeats {
        want,
        starts: Starts {
            text: want,
            ..starts
        },
        found: Vec::new(),
        next: 1,
    };
    let mut from = 0;
    while let Some(start) = starts.next(from, last) {
        let here = shared(text, start, want, head);
        if here == want.len() {
            return true;
        }
        from = repeats.after(text, start, here);
    }
    false
}

/// How many bytes of a guard a word of bits looks for: it has room for these
/// and the eight that [`Starts::next`] takes at once.
const HEAD: usize = 56;

/// The places of a text that have the first `head` bytes of a guard.
#[derive(Clone, Copy)]
struct Starts<'a> {
    text: &'a [u8],
    head: usize,
    /// For each byte, which of the `head` it is, as bits. All bits from
    /// `head` on are set, so that a start that is found stays.
    fits: [u64; 256],
    /// How much of the text was read.
    upto: usize,
    /// Bit `n`: the last `n` bytes read are the first `n` of the guard.
    state: u64,
}

impl<'a> Starts<'a> {
    fn new(text: &'a [u8], want: &[u8], head: usize) -> Self {
        let mut fits = [u64::MAX << head; 256];
        for (at, b) in want.iter().take(head).enumerate() {
            fits[usize::from(*b)] |= 1 << at;
        }
        Self {
            text,
            head,
            fits,
            upto: 0,
            state: 1,
        }
    }

    /// The first of them from `from` to `last`. No `from` is less than the
    /// one before it, or than a place that was found.
    fn next(&mut self, from: usize, last: usize) -> Option<usize> {
        self.upto = self.upto.max(from);
        self.state &= u64::MAX >> (63 - (self.upto - from));
        let rest = self.text.get(self.upto..).unwrap_or_default();
        let (parts, rest) = rest.as_chunks::<8>();
        let mut end = [0; 8];
        end.iter_mut().zip(rest).for_each(|(to, b)| *to = *b);
        let mut parts = parts.iter().chain([&end]);
        while self.state >> self.head == 0 && self.upto < last + self.head {
            let read = |state: u64, b: &u8| {
                (state & self.fits[usize::from(*b)]) << 1 | 1
            };
            self.state = parts.next()?.iter().fold(self.state, read);
            self.upto += 8;
        }
        let [ago, ..] =
            (self.state >> self.head).checked_ilog2()?.to_le_bytes();
        let start = self.upto - usize::from(ago) - self.head;
        Some(start).filter(|start| *start <= last)
    }
}

/// What the start of a guard repeats, worked out as far as a search asks.
struct Repeats<'a> {
    want: &'a [u8],
    /// Where the guard has its own first [`HEAD`] bytes: what repeats by as
    /// many or more has them again there, and by fewer is tried one by one.
    starts: Starts<'a>,
    /// `(by, upto)`: `by` is the least that the first `upto` bytes repeat
    /// by. Each holds for more bytes than the one before it, by more: at
    /// most a few for each time the guard doubles.
    found: Vec<(usize, usize)>,
    /// The next `by` to try.
    next: usize,
}

impl Repeats<'_> {
    /// The next place that can hold, after `start` that shares just `here`
    /// bytes: none that this passes has the first bytes of the guard and
    /// holds.
    fn after(&mut self, text: &[u8], start: usize, here: usize) -> usize {
        let last = text.len() - self.want.len();
        let most = (here / 2).min(last - start);
        while self.next <= most {
            let by = if self.next < HEAD {
                Some(self.next)
            } else {
                self.starts.next(self.next, most)
            };
            let Some(by) = by else {
                self.next = most + 1;
                break;
            };
            let far = shared(self.want, by, self.want, 0);
            if far >= by {
                self.found.push((by, by + far));
            }
            self.next = self.step(self.want, by, far);
        }
        self.step(text, start, here)
    }

    /// As [`Self::after`], once what `here` bytes repeat by is known. In a
    /// repeat a place holds only when that ends there where it ends in the
    /// guard, so the text is read to its end and the others are passed. If
    /// that one does not hold, the last one in the repeat comes next.
    fn step(&self, text: &[u8], start: usize, here: usize) -> usize {
        let mut found = self.found.iter();
        let found = found.find(|(_, upto)| here <= *upto);
        let Some(&(by, upto)) = found.filter(|(by, _)| 2 * by <= here) else {
            return start + here / 2 + 1;
        };
        let on = text.get(start..).unwrap_or_default();
        let run = by + shared(text, start + by, on, here - by);
        let left = if run > upto && (run - upto).is_multiple_of(by) {
            upto
        } else {
            by
        };
        start + run - left
    }
}

/// How many bytes `text` shares with `want` from `start` on, up to the first
/// other, when the first `known` are known to be shared.
fn shared(text: &[u8], start: usize, want: &[u8], known: usize) -> usize {
    let most = want.len().min(text.len() - start);
    let mut at = known;
    while at < most {
        // a whole block at the end too: it starts in what is known
        let from = at.min(most.saturating_sub(16));
        let other = block(text, start + from) ^ block(want, from);
        let [bits, ..] = other.trailing_zeros().to_le_bytes();
        at = from + usize::from(bits / 8);
        if other != 0 {
            break;
        }
        let from = |text, at| <[u8]>::get(text, at..).unwrap_or_default();
        let (one, other) = (from(text, start + at), from(want, at));
        let blocks = one.as_chunks::<32>().0.iter().zip(other.as_chunks().0);
        at += 32 * blocks.take_while(|(one, other)| one == other).count();
    }
    #[cfg(test)]
    COMPARED.set(COMPARED.get() + at - known);
    at
}

/// The 16 bytes of `text` from `at` on.
#[inline]
fn block(text: &[u8], at: usize) -> u128 {
    let block = text.get(at..).and_then(<[u8]>::first_chunk).copied();
    u128::from_le_bytes(block.unwrap_or_default())
}

/// `text` squashed, as a person sees it or, with `OWN`, as the JSON gives it.
/// With `OWN` it also says how many bytes longer it is as a person sees it,
/// `None` when no character of it is seen as a picture.
pub(super) fn drawn<const OWN: bool>(text: &[u8]) -> (Vec<u8>, Option<usize>) {
    let mut drawn = Vec::with_capacity(text.len());
    let more = write_squashed::<OWN>(text, |part| drawn.write_all(part));
    (drawn, more.unwrap_or_default())
}

/// Checks the guard of `target` against the line it found: `None` for a
/// blank line or no line at all.
pub(super) fn check(
    snap: &Snapshot,
    task: Option<&Task>,
    target: &Target,
    place: (Source, i64),
) -> Result<()> {
    let Some(expect) = target.expect() else {
        return Ok(());
    };
    match task {
        Some(task) if expect.holds(snap, task) => Ok(()),
        _ => Err(mismatch(snap, task, target, expect, place)),
    }
}

fn mismatch(
    snap: &Snapshot,
    task: Option<&Task>,
    target: &Target,
    expect: &Expect,
    place: (Source, i64),
) -> Error {
    let handle = target.handle();
    let Some(task) = task else {
        let expected = lossy(&expect.text);
        let failed = Refusal::NoTaskExpected(handle, expect.text.clone());
        return Error::new(Code::ExpectMismatch, failed)
            .with_place(place.1, place.0)
            .with_field("expected", Field::Str(expected))
            .with_field("actual", Field::Null);
    };
    mismatch_at(snap, task, handle, &expect.text)
}

/// The refusal for a task whose `actual` text is not the `expected`.
pub(super) fn mismatch_at(
    snap: &Snapshot,
    task: &Task,
    handle: String,
    expected: &[u8],
) -> Error {
    let actual = snap.line(task).text();
    let name = snap.name(task, handle);
    let said = Clause::Mismatch(name, actual.clone(), expected.to_vec());
    let (actual, expected) = (lossy(&actual), lossy(expected));
    Error::new(Code::ExpectMismatch, said)
        .with_task(snap.ref_of(task))
        .with_field("expected", Field::Str(expected))
        .with_field("actual", Field::Str(actual))
}

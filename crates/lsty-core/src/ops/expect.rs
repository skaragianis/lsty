//! The `--expect` guard: "is task NR still the one I mean?".

use std::collections::HashSet;

use super::refs::{Target, resolve};
use crate::{
    errs::{
        ById, Clause, Code, Error, Field, Given, Hint, Msg, Refusal, Result,
        Source, Verb, lossy,
    },
    list::{FoundId, Snapshot, Task, expect_arg, seen_text},
    query::contains,
    todotxt::Kind,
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

/// The text a caller expects a task to have, and how strictly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Expect {
    text: Vec<u8>,
    exact: bool,
}

impl Expect {
    /// A guard for `text`. An exact guard holds when the text equals the
    /// task's text; a loose one when it is a fragment of the raw line or
    /// of the text. Both are compared as seen (`seen_text`). A guard with
    /// nothing to see is exact: it is for a task with no text.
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
        let want = seen_text(&self.text);
        let text = seen_text(&line.text());
        if self.exact || want.is_empty() {
            return text == want;
        }
        contains(&seen_text(line.raw()), &want, <[u8]>::eq)
            || contains(&text, &want, <[u8]>::eq)
    }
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

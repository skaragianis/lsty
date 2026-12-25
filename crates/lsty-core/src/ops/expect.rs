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
/// first other target that `command` is not the `verb` for (else the
/// first), `verb` of it with the task's own text as its guard, so that
/// running it as given works: `lsty id` for a task with no such id, and
/// the step that reaches a done.txt line by number. Where no `verb` works,
/// the id of the task, or nothing when no id finds it.
///
/// # Errors
///
/// Of the first target that [`resolve`] refuses: `expect_mismatch` when
/// its guard does not hold, `no_task` when it has none and names no task.
pub fn id_hint(
    snap: &Snapshot,
    targets: &[&Target],
    (command, plain, given): (&str, Option<&[String]>, Given),
    verb: impl Fn(&Target, &Task) -> Option<Verb>,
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
    let ids: Vec<_> = match ids().collect::<std::result::Result<_, _>>() {
        Ok(ids) => ids,
        Err(first) => {
            // The one the command's own verb does not take, when there is one.
            let (target, task) = ids()
                .filter_map(std::result::Result::err)
                .find(|(t, task)| {
                    verb(t, task).is_none_or(|verb| verb.name() != command)
                })
                .unwrap_or(first);
            let handle = target.handle();
            let by = if let Some(verb) = verb(target, task) {
                let expect = expect_arg(snap, task);
                ById::Use(verb, handle, expect, verb.takes(given))
            } else if let Some(id) = snap.found_id(task) {
                ById::Each(vec![(id.text(), handle)])
            } else {
                return Ok(Msg::default());
            };
            return Ok(Hint::ById(by).into());
        }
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

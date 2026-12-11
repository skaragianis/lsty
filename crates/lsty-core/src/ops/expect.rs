//! The `--expect` guard: "is task NR still the one I mean?".

use super::refs::{Target, resolve};
use crate::{
    errs::{
        Clause, Code, Error, Field, Hint, Msg, Refusal, Result, Source, lossy,
        squash_bytes,
    },
    list::{Snapshot, Task, expect_arg},
    query::contains,
};

/// The hint that gives an agent the command naming `target` by id: `verb`
/// with the task's own text as its guard, so that running it as given
/// works. None when the target names no task.
pub fn id_hint(snap: &Snapshot, target: &Target, verb: &str) -> Option<Msg> {
    let task = resolve(snap, target).ok()?;
    let expect = expect_arg(snap, task);
    Some(Hint::UseId(verb.to_owned(), target.handle(), expect).into())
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
    /// of the text.
    pub(crate) fn new(text: impl Into<Vec<u8>>, exact: bool) -> Self {
        Self {
            text: text.into(),
            exact,
        }
    }

    fn holds(&self, snap: &Snapshot, task: &Task) -> bool {
        let line = snap.line(task);
        let want = squash_bytes(&self.text);
        let text = squash_bytes(&line.text());
        if self.exact {
            return text == want;
        }
        contains(&squash_bytes(line.raw()), &want, <[u8]>::eq)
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

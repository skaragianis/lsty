//! Helpers shared by the tests of this module.

use std::{
    cell::RefCell,
    fs, io,
    path::{Path as FsPath, PathBuf},
    sync::Arc,
};

use allocation_counter::measure;
use tempfile::TempDir;

use super::{
    ClaimOpts, Env, Grant, Outcome, PriPair, Target, edit_typed, id,
    parse_refs, reopen,
};
use crate::{
    config::Config,
    dates::Clock,
    discover::{FileState, Found, FoundBy},
    errs::{Code, Error, Lsty, Nr, Result},
    fsio::{self, Hooks},
    list::Snapshot,
    todotxt::{File, Priority},
};

/// A temp folder with a todo file and, maybe, a done file, and what an
/// [`Env`] borrows.
pub(super) struct Dir {
    _tmp: TempDir,
    pub(super) found: Found,
    pub(super) config: Config,
    pub(super) clock: Clock,
    pub(super) ids: Sequence,
}

/// Today is 2026-09-29 and now is 09:00 UTC.
fn clock() -> Clock {
    clock_at("2026-09-29T0900Z")
}

/// A clock that reads `now` (the `LSTY_NOW` form).
pub(super) fn clock_at(now: &str) -> Clock {
    let var = |name: &str| (name == "LSTY_NOW").then(|| now.into());
    Clock::new(&var, jiff::Timestamp::UNIX_EPOCH, jiff::tz::TimeZone::UTC)
        .expect("clock")
}

pub(super) fn folder(todo: impl AsRef<[u8]>, done: Option<&str>) -> Dir {
    let (tmp, real) = fsio::test_util::dir();
    let found = Found {
        todo: real.join("todo.txt"),
        done: real.join("done.txt"),
        report_file: None,
        found_by: FoundBy::File,
        state: FileState::Exists,
    };
    fs::write(&found.todo, todo).expect("write todo");
    if let Some(done) = done {
        fs::write(&found.done, done).expect("write done");
    }
    Dir {
        _tmp: tmp,
        found,
        config: Config::default(),
        clock: clock(),
        ids: Sequence::letters(),
    }
}

impl Dir {
    pub(super) fn env(&self) -> Env<'_> {
        let mut env = Env::new(&self.found, &self.config, &self.clock);
        env.record_undo = true;
        env.ids = &self.ids;
        env
    }

    pub(super) fn todo(&self) -> String {
        read(&self.found.todo)
    }

    /// The todo file without the ids that [`Sequence::letters`] drew (a
    /// letter four times), for tests that are not about ids.
    pub(super) fn plain_todo(&self) -> String {
        ('a'..='z').fold(self.todo(), |text, c| {
            text.replace(&format!(" id:{}", String::from(c).repeat(4)), "")
        })
    }

    pub(super) fn done(&self) -> String {
        read(&self.found.done)
    }

    pub(super) fn dir(&self) -> PathBuf {
        self.found.todo.parent().map_or_default(PathBuf::from)
    }
}

fn read(path: &std::path::Path) -> String {
    String::from_utf8(fs::read(path).expect("read")).expect("utf8")
}

/// The code, message and hint of an error. The hint is kept for as long
/// as the test process runs, which is short.
pub(super) fn parts(err: &Error) -> (Code, &str, &str) {
    let hint = err.hint(&Lsty::CLI).unwrap_or_default().leak();
    (err.code(), err.message(), hint)
}

/// A todo-file target and the priority to give it (`None` removes it).
pub(super) fn pair(nr: i64, priority: Option<Priority>) -> PriPair {
    PriPair {
        target: Target::todo(nr),
        priority,
    }
}

/// Messages as bytes, to compare with what an operation said.
pub(super) fn said(messages: &[&str]) -> Vec<Vec<u8>> {
    messages.iter().map(|m| m.as_bytes().to_vec()).collect()
}

/// A source of ids for tests.
pub(super) struct Sequence {
    given: Option<Vec<String>>,
    at: std::cell::Cell<usize>,
}

impl Sequence {
    /// `aaaa`, `bbbb`, `cccc`, ...: the next letter, repeated as many
    /// times as the length asked for, for the first 26; then the digits of
    /// the draw count in base 26, so that no id comes twice.
    pub(super) fn letters() -> Self {
        Self {
            given: None,
            at: std::cell::Cell::new(0),
        }
    }

    /// The given ids in order; asking for more fails.
    pub(super) fn list<S: Into<String>>(
        ids: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            given: Some(ids.into_iter().map(Into::into).collect()),
            at: std::cell::Cell::new(0),
        }
    }
}

impl super::IdSource for Sequence {
    fn next(&self, length: usize) -> Result<String> {
        let at = self.at.get();
        self.at.set(at + 1);
        if let Some(ids) = &self.given {
            return ids.get(at).cloned().ok_or_else(|| {
                Error::new(Code::Io, crate::errs::Refusal::NoFreeId)
            });
        }
        let letter = |n: usize| char::from(b'a' + (n % 26).to_le_bytes()[0]);
        if at < 26 {
            return Ok(letter(at).to_string().repeat(length));
        }
        // then the draw count in base 26, padded with `a`: never again
        let digits = std::iter::successors(Some(at), |&n| Some(n / 26))
            .take_while(|&n| n > 0)
            .map(letter)
            .collect::<String>();
        let pad = "a".repeat(length.saturating_sub(digits.len()));
        Ok(pad + &digits.chars().rev().collect::<String>())
    }
}

/// The reading of the files of `dir` that held `todo` and `done`.
pub(super) fn snapshot(dir: &Dir, todo: &[u8], done: &[u8]) -> Snapshot {
    Snapshot::build(
        dir.found.clone(),
        File::parse(todo),
        File::parse(done),
        &dir.env().params(),
    )
}

/// Writes `draft` over line `nr` of the file as it is.
pub(super) fn typed(
    dir: &Dir,
    nr: Nr,
    draft: &[u8],
    grants: &[Grant],
) -> Result<Outcome> {
    let target = Target::todo(i64::from(nr.get()));
    edit_typed(&dir.env(), &target, draft, grants)
}

/// Owned copies of string literals.
pub(crate) fn strings(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|t| (*t).to_owned()).collect()
}

/// Lines as a record keeps them.
pub(super) fn shared(lines: &[&str]) -> Vec<Arc<[u8]>> {
    lines.iter().map(|l| l.as_bytes().into()).collect()
}

/// Records the files renamed over, in order; with `crash_at` it fails the
/// rename of that number (the first is 1) as a crash would.
#[derive(Default)]
pub(super) struct Order {
    pub(super) seen: RefCell<Vec<String>>,
    crash_at: Option<usize>,
}

impl Order {
    pub(super) fn crashing_at(n: usize) -> Self {
        Self {
            crash_at: Some(n),
            ..Self::default()
        }
    }
}

impl Hooks for Order {
    fn before_rename(&self, target: &FsPath) -> io::Result<()> {
        let name = target.file_name().unwrap_or_default();
        let mut seen = self.seen.borrow_mut();
        seen.push(name.to_string_lossy().into_owned());
        if self.crash_at == Some(seen.len()) {
            return Err(fsio::crash());
        }
        Ok(())
    }
}

/// Runs `hint` as printed when it says to reopen tasks or to give one a new
/// id: whether it does.
pub(super) fn follow(env: &Env<'_>, hint: &str) -> bool {
    let said = hint.strip_prefix("use lsty ").unwrap_or_default();
    let said = said.trim_end_matches(" first");
    let said = said.trim_end_matches(" to give one a new id");
    let ran = if let Some(refs) = said.strip_prefix("reopen ") {
        let targets = parse_refs(&refs.replace(' ', ",")).expect(hint);
        reopen(env, &targets, ClaimOpts::default())
    } else if let Some(said) = said.strip_prefix("id ") {
        let (name, guard) = said.split_once(" --expect ").unzip();
        let mut targets = parse_refs(name.unwrap_or(said)).expect(hint);
        if let Some(text) = guard {
            let exact = !env.actor.is_human();
            targets[0].set_expect(text.trim_matches('\''), exact);
        }
        id(env, &targets, None)
    } else {
        return false;
    };
    assert!(ran.is_ok(), "{hint}: {ran:?}");
    true
}

/// Lines as a file holds them: each ends in a newline.
pub(super) fn lines(rows: &[&str]) -> String {
    rows.join("\n") + "\n"
}

/// What a write did that a test holds to a cost: lines looked at for an
/// id, tasks a loop walk reached, links the walks that ask which tasks were on
/// a loop went over, tasks a class search entered, messages indexed or looked
/// at, rows a pass over a whole file visited, lines compared token by token,
/// facts of a line a reopening asks, and allocation calls.
#[derive(Debug, Default)]
pub(super) struct Counted {
    pub(super) looked: usize,
    pub(super) reached: usize,
    pub(super) crossed: usize,
    pub(super) entered: usize,
    pub(super) calls: u64,
    pub(super) sought: usize,
    pub(super) scanned: usize,
    pub(super) compared: usize,
    pub(super) asked: usize,
    pub(super) words: usize,
}

/// What `run` counts, from nothing.
pub(super) fn counted(run: impl FnOnce()) -> Counted {
    crate::list::LOOKED.set(0);
    crate::list::REACHED.set(0);
    crate::list::CROSSED.set(0);
    crate::list::ENTERED.set(0);
    super::claim::SOUGHT.set(0);
    super::staged::SCANNED.set(0);
    super::moves::COMPARED.set(0);
    reopen::ASKED.set(0);
    crate::todotxt::WORDS.set(0);
    let calls = measure(run).count_total;
    Counted {
        calls,
        looked: crate::list::LOOKED.get(),
        reached: crate::list::REACHED.get(),
        crossed: crate::list::CROSSED.get(),
        entered: crate::list::ENTERED.get(),
        sought: super::claim::SOUGHT.get(),
        scanned: super::staged::SCANNED.get(),
        compared: super::moves::COMPARED.get(),
        asked: reopen::ASKED.get(),
        words: crate::todotxt::WORDS.get(),
    }
}

/// Holds each count of `size(n)` to a cost that grows with `n`: four times
/// the size does about four times the work, not sixteen.
pub(super) fn grows_linearly(at: &str, size: impl Fn(usize) -> Counted) {
    let (small, large) = (size(25), size(100));
    let counts = [
        ("looked", small.looked, large.looked),
        ("reached", small.reached, large.reached),
        ("entered", small.entered, large.entered),
        ("sought", small.sought, large.sought),
        ("scanned", small.scanned, large.scanned),
        ("compared", small.compared, large.compared),
        ("words", small.words, large.words),
    ];
    for (what, small, large) in counts {
        assert!(
            large < 5 * small.max(1),
            "{at}: {small} {what}, then {large}"
        );
    }
}

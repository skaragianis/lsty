//! Messages as the core builds them, placed on the list, for the tests of
//! the checks.

use lsty_core::{
    errs::{
        self, Clause as C, Count, File, First, Fixed, Nr, Of as O, Phrase,
        Shown, Source, TaskWords, Tasks, Token,
    },
    todotxt::{Line, Priority},
};

use super::Message;

/// The task of the row `n`.
pub(in crate::fuzzing) fn row(n: usize) -> errs::Name {
    errs::Name::on_screen(Shown::Row(n))
}

/// The task of the id `id`.
pub(in crate::fuzzing) fn id(id: &str) -> errs::Name {
    errs::Name::on_screen(Shown::Id(id.to_owned()))
}

/// The line `n` of the todo file (`done` false) or of the done file.
pub(in crate::fuzzing) fn line(n: u32, done: bool) -> errs::Name {
    let nr = Nr::new(n).expect("a line number");
    errs::Name::on_screen(if done {
        Shown::Done(nr)
    } else {
        Shown::Line(nr)
    })
}

/// What `of` says of the row `n`.
pub(in crate::fuzzing) fn of(n: usize, of: O) -> C {
    C::Of(row(n), of)
}

/// The fixed words `fixed` of the row `n`.
pub(in crate::fuzzing) fn fixed(n: usize, fixed: Fixed) -> C {
    of(n, O::Fixed(fixed))
}

/// The words a message names the task of the line `text` by.
pub(in crate::fuzzing) fn task_words(text: impl AsRef<[u8]>) -> TaskWords {
    TaskWords::of(&Line::parse(text))
}

/// `N done: text`.
pub(in crate::fuzzing) fn done(n: usize, text: &str) -> C {
    of(n, O::Done(false, task_words(text)))
}

/// The file of `source`, by its usual name.
pub(in crate::fuzzing) fn file(source: Source) -> File {
    let name = source.pick("todo.txt", "done.txt").into();
    File { source, name }
}

/// `archived to done.txt`, `as N` when `at` names the row `N`.
pub(in crate::fuzzing) fn archived_to(at: Option<usize>) -> C {
    C::Archived(file(Source::Done), at.map(row))
}

/// The tag `text`, of the key before its colon.
pub(in crate::fuzzing) fn token(text: &[u8]) -> Token {
    let key = text.split(|b| *b == b':').next().unwrap_or_default();
    Token {
        key: key.to_vec(),
        text: text.to_vec(),
    }
}

/// Row 1 keeps `text`, the first of its key, over `was` when some.
pub(in crate::fuzzing) fn first(text: &[u8], was: Option<&[u8]>) -> C {
    let was = was.map(<[u8]>::to_vec);
    let first = First {
        tag: token(text),
        was,
    };
    of(1, O::FirstCounts(vec![first]))
}

/// The priority `letter`.
pub(in crate::fuzzing) fn pri(letter: u8) -> Priority {
    Priority::new(letter).expect("a priority")
}

/// `N task(s) <what>`.
pub(in crate::fuzzing) const fn tasks(n: usize, what: Tasks) -> C {
    C::Count(Count::Tasks(n, what))
}

/// A note that `agent2` holds or held the claim on `name`, `now yours`
/// after it when `yours`.
pub(in crate::fuzzing) fn claim(
    name: errs::Name,
    how: Phrase,
    yours: bool,
) -> C {
    C::Of(name, O::Claim(how, b"agent2"[..].into(), yours, None))
}

/// The message of `clauses`, read where no task is selected.
pub(in crate::fuzzing) fn read(
    clauses: impl IntoIterator<Item = C>,
) -> Message {
    let said: Vec<_> = clauses.into_iter().map(errs::Msg::from).collect();
    Message::of(&said, false)
}

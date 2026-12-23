use std::fmt::Write as _;

use super::{
    model::{Alt, Category, Field, Op, StateTest, Test, Word},
    parse::invalid,
};
use crate::{
    dates::Fuzzy,
    errs::{Error, Filter},
    todotxt::{Key, Kind, holds_name, sigil, starts_key, trim_name},
};

const OPERATORS: [(&str, Op); 5] = [
    ("<=", Op::Le),
    (">=", Op::Ge),
    ("<", Op::Lt),
    (">", Op::Gt),
    ("=", Op::Eq),
];

/// An `is:` form, its test and the category it belongs to.
struct StateForm {
    word: &'static str,
    test: StateTest,
    category: Option<Category>,
}

impl StateForm {
    const fn new(
        word: &'static str,
        test: StateTest,
        category: Option<Category>,
    ) -> Self {
        Self {
            word,
            test,
            category,
        }
    }
}

const STATES: [StateForm; 10] = [
    StateForm::new("is:open", StateTest::Open, None),
    StateForm::new("is:done", StateTest::Done, Some(Category::Done)),
    StateForm::new("is:wontdo", StateTest::Wontdo, Some(Category::Done)),
    StateForm::new("is:doing", StateTest::Doing, None),
    StateForm::new("is:blocked", StateTest::Blocked, Some(Category::Blocked)),
    StateForm::new("is:later", StateTest::Later, Some(Category::Later)),
    StateForm::new("is:overdue", StateTest::Overdue, None),
    StateForm::new(
        "is:archived",
        StateTest::Archived,
        Some(Category::Archived),
    ),
    StateForm::new("is:dangling", StateTest::Dangling, None),
    StateForm::new("is:stale", StateTest::Stale, None),
];

/// The words after `is:` that name a state, in table order.
pub fn state_words() -> impl Iterator<Item = &'static str> {
    STATES.iter().filter_map(|s| s.word.strip_prefix("is:"))
}

const PRIORITY_FORMS: [&str; 8] = [
    "pri:", "pri:B", "pri:A-C", "pri:<=B", "pri:<B", "pri:>=B", "pri:>B",
    "pri:=B",
];

const DATE_FORMS: [&str; 3] = [
    "<field>:<date>, <field>:<op><date>",
    "operators: < <= > >= =",
    "a date: today, fri, +3d, -7d, YYYY-MM-DD",
];

/// Turns one atom (not a phrase) into an alternative. `text` is not empty.
pub(super) fn compile(text: &str) -> Result<Alt, Error> {
    if let Some(alt) = token(text) {
        return Ok(alt);
    }
    let Some((key, value)) = tag_form(text) else {
        return Ok(word(text));
    };
    match key {
        "is" => state(text, value),
        "pri" => priority(text, value),
        _ => match field(key) {
            Some(field) => date(text, field, value),
            None => Ok(tag(key, value)),
        },
    }
}

/// An alternative that tests `text` as literal text.
pub(super) fn word(text: &str) -> Alt {
    Alt::new(Test::Word(Word::new(text)))
}

/// An alternative for a project or context and everything below it.
pub(super) fn named(kind: Kind, name: &[u8]) -> Alt {
    Alt::new(Test::Token {
        kind,
        name: name.to_vec(),
    })
}

fn token(text: &str) -> Option<Alt> {
    let (kind, name) = split_sigil(text)?;
    let trimmed = trim_name(name.as_bytes());
    // A sigil alone is any name; a word that holds no one name a task can
    // hold is searched for as written.
    (name.is_empty() || holds_name(trimmed)).then(|| named(kind, trimmed))
}

/// The kind of name `text` opens as, a project for `+` and a context for
/// `@`, and what follows the sigil.
pub fn split_sigil(text: &str) -> Option<(Kind, &str)> {
    if let Some(rest) = text.strip_prefix('+') {
        return Some((Kind::Project, rest));
    }
    text.strip_prefix('@').map(|rest| (Kind::Context, rest))
}

/// Decodes the content of a quoted name, everything after the opening
/// `"`: `\"`, `\\` and `\xNN` (one byte that is not UTF-8) are escapes,
/// up to the closing `"`, which must end `body`.
pub(super) fn decode_quoted_name(body: &str) -> Result<Vec<u8>, Filter> {
    let bytes = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' if i + 1 == bytes.len() && !out.is_empty() => return Ok(out),
            b'"' if i + 1 == bytes.len() => return Err(Filter::EmptyName),
            b'"' => return Err(Filter::TextAfterName),
            b'\\' => {
                let (byte, used) =
                    escape(&bytes[i + 1..]).ok_or(Filter::BadEscape)?;
                out.push(byte);
                i += 1 + used;
            }
            _ => {
                let len = body[i..].chars().next().map_or(1, char::len_utf8);
                out.extend_from_slice(&bytes[i..i + len]);
                i += len;
            }
        }
    }
    Err(Filter::QuoteNotClosed)
}

/// The escape right after a `\`: the byte it stands for, and how many
/// bytes after the `\` it took. `\xNN` is only an escape for a byte that
/// is not ASCII: an ASCII byte already has a plain spelling.
fn escape(rest: &[u8]) -> Option<(u8, usize)> {
    match rest {
        [b'"', ..] => Some((b'"', 1)),
        [b'\\', ..] => Some((b'\\', 1)),
        [b'x', hi, lo, ..] => {
            let digit = |b: u8| (b as char).to_digit(16);
            let byte = u8::try_from(digit(*hi)? * 16 + digit(*lo)?).ok()?;
            (byte >= 0x80).then_some((byte, 3))
        }
        _ => None,
    }
}

/// Whether the plain form of `name`, a project or context, reads back in the
/// filter text as the same name.
fn reads_plain(name: &str) -> bool {
    // without these bytes only the marks at its end can change a name
    let odd = |b| {
        matches!(b, b' ' | b'\t' | b'\n' | b'`' | b'+' | b'@' | b'|' | b'"')
    };
    if name.bytes().any(odd) {
        return holds_name(name.as_bytes()) && !name.contains(['|', '"']);
    }
    trim_name(name.as_bytes()).len() == name.len()
}

/// What a project or context's `name` under `kind` is written as in the
/// filter text: the plain form when it reads back as the same name, the
/// quoted form otherwise.
pub fn write_name(kind: Kind, name: &[u8]) -> String {
    match str::from_utf8(name) {
        Ok(plain) if reads_plain(plain) => [sigil(kind), plain].concat(),
        _ => write_quoted(kind, name),
    }
}

/// The quoted form of `name` in the filter text: `"` and `\` escaped, a
/// byte that is not valid UTF-8 as `\xNN`.
fn write_quoted(kind: Kind, name: &[u8]) -> String {
    let mut out = String::with_capacity(name.len() + 3);
    out.push_str(sigil(kind));
    out.push('"');
    for chunk in name.utf8_chunks() {
        write_escaped(&mut out, chunk.valid());
        for &byte in chunk.invalid() {
            write!(out, "\\x{byte:02x}").ok();
        }
    }
    out.push('"');
    out
}

/// Writes `text` to `out` as the filter text has it between quotes, with its
/// `"` and `\` escaped.
pub fn write_escaped(out: &mut String, text: &str) {
    let mut from = 0;
    for (at, b) in text.bytes().enumerate() {
        if matches!(b, b'"' | b'\\') {
            out.push_str(&text[from..at]);
            out.push('\\');
            from = at;
        }
    }
    out.push_str(&text[from..]);
}

/// The key and value of an atom with exactly one colon and a key.
fn tag_form(text: &str) -> Option<(&str, &str)> {
    let colon = text.find(':')?;
    if !starts_key(text.as_bytes()) || text.matches(':').count() != 1 {
        return None;
    }
    Some((text.get(..colon)?, text.get(colon + 1..)?))
}

fn tag(key: &str, value: &str) -> Alt {
    Alt::new(Test::Tag {
        text: format!("{key}:{value}").into_bytes(),
        colon: key.len(),
        first: Key::single(key.as_bytes()).is_some(),
    })
}

fn cut_op(form: &str) -> (Op, &str) {
    for (text, op) in OPERATORS {
        if let Some(rest) = form.strip_prefix(text) {
            return (op, rest);
        }
    }
    (Op::Eq, form)
}

fn state(text: &str, word: &str) -> Result<Alt, Error> {
    let found = STATES
        .iter()
        .find(|s| s.word.strip_prefix("is:") == Some(word));
    let Some(&StateForm { test, category, .. }) = found else {
        let forms = STATES.map(|s| s.word);
        return Err(invalid(text, Filter::NotAState, &forms));
    };
    Ok(Alt {
        test: Test::State(test),
        category,
    })
}

fn priority(text: &str, form: &str) -> Result<Alt, Error> {
    match priority_range(form) {
        Some((lo, hi)) => Ok(Alt::new(Test::Priority { lo, hi })),
        None => Err(invalid(text, Filter::NotAPriority, &PRIORITY_FORMS)),
    }
}

/// The letters a priority form covers, or `None` when it is not one.
fn priority_range(form: &str) -> Option<(u8, u8)> {
    if form.is_empty() {
        return Some((b'A', b'Z'));
    }
    if let &[lo, b'-', hi] = form.as_bytes() {
        return (lo.is_ascii_uppercase()
            && hi.is_ascii_uppercase()
            && lo <= hi)
            .then_some((lo, hi));
    }
    let (op, rest) = cut_op(form);
    let &[c] = rest.as_bytes() else {
        return None;
    };
    c.is_ascii_uppercase().then(|| op_range(op, c))
}

fn op_range(op: Op, c: u8) -> (u8, u8) {
    match op {
        Op::Le => (b'A', c),
        Op::Lt => (b'A', c - 1),
        Op::Ge => (c, b'Z'),
        Op::Gt => (c + 1, b'Z'),
        Op::Eq => (c, c),
    }
}

fn field(key: &str) -> Option<Field> {
    match key {
        "due" => Some(Field::Due),
        "t" => Some(Field::Threshold),
        "started" => Some(Field::Started),
        "ended" => Some(Field::Ended),
        "created" => Some(Field::Created),
        "completed" => Some(Field::Completed),
        _ => None,
    }
}

fn date(text: &str, field: Field, form: &str) -> Result<Alt, Error> {
    if form.is_empty() {
        return Ok(Alt::new(Test::HasDate(field)));
    }
    let (op, value) = cut_op(form);
    if value.is_empty() {
        let problem = Filter::NoDateAfterOperator;
        return Err(invalid(text, problem, &DATE_FORMS));
    }
    let Some(fuzzy) = Fuzzy::parse(value) else {
        return Err(invalid(text, Filter::NotADate, &DATE_FORMS));
    };
    Ok(Alt::new(Test::Date {
        field,
        op,
        when: fuzzy,
    }))
}

//! The text of a new task before it becomes a line.

use crate::{
    errs::{Code, Error, Field, Msg, Result},
    todotxt::BREAKS,
};

pub(crate) const NEW_DONE: &str = "a new task can't start as done";

/// The message of an add without text.
pub(super) const NEEDS_TEXT: &str = "add needs text";

/// The text without surrounding whitespace. Empty text, a line break and
/// a leading done mark are refused.
pub(super) fn clean_text(raw: &str) -> Result<&str> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(Error::new(Code::Usage, NEEDS_TEXT));
    }
    refuse_break(
        text.as_bytes(),
        "a task",
        Msg::from("use ").lsty().then("addm for several tasks"),
    )?;
    if text.starts_with("x ") {
        return Err(invalid_text(
            NEW_DONE,
            Msg::from("add it, then use ").lsty().then("do"),
        ));
    }
    Ok(text)
}

/// A refusal when `text`, the new text of `what`, holds a line break.
pub(super) fn refuse_break(
    text: &[u8],
    what: &str,
    hint: impl Into<Msg>,
) -> Result<()> {
    if text.utf8_chunks().any(|c| c.valid().contains(BREAKS)) {
        return Err(invalid_text(&format!("{what} is one line"), hint));
    }
    Ok(())
}

/// An `invalid_value` error about the text of a new task.
pub(super) fn invalid_text(message: &str, hint: impl Into<Msg>) -> Error {
    Error::new(Code::InvalidValue, message)
        .with_field("field", Field::Str("text".to_owned()))
        .with_hint(hint)
}

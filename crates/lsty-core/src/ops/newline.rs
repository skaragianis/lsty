//! The text of a new task before it becomes a line.

use crate::{
    errs::{Code, Error, Fail, Field, Msg, Piece, Refusal, Result, Words},
    todotxt::BREAKS,
};

/// The message of an add without text.
pub(super) fn needs_text() -> Fail {
    Refusal::NeedsText("add".into()).into()
}

/// The text without surrounding whitespace. Empty text, a line break and
/// a leading done mark are refused.
pub(super) fn clean_text(raw: &str) -> Result<&str> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(Error::new(Code::Usage, needs_text()));
    }
    refuse_break(text.as_bytes(), Piece::Task, Some(Words::Addm))?;
    if text.starts_with("x ") {
        return Err(invalid_text(Refusal::NewDone.into(), Words::AddThenDo));
    }
    Ok(text)
}

/// A refusal when `text`, the new text of `what`, holds a line break.
pub(super) fn refuse_break(
    text: &[u8],
    what: Piece,
    hint: Option<Words>,
) -> Result<()> {
    if text.utf8_chunks().any(|c| c.valid().contains(BREAKS)) {
        let hint = hint.map_or_else(Msg::default, Msg::from);
        return Err(invalid_text(Refusal::OneLine(what).into(), hint));
    }
    Ok(())
}

/// An `invalid_value` error about the text of a new task.
pub(super) fn invalid_text(failed: Fail, hint: impl Into<Msg>) -> Error {
    Error::new(Code::InvalidValue, failed)
        .with_field("field", Field::Str("text".to_owned()))
        .with_hint(hint)
}

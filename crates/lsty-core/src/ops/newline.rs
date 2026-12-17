//! Line breaks in the text of a task, and the refusal of a new task's text.

use crate::{
    errs::{Code, Error, Fail, Field, Msg, Piece, Refusal, Result, Words},
    todotxt::BREAKS,
};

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

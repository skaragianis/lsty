//! Changes to the tokens of a line, with a stamp-like word refused.

use super::tx::Tx;
use crate::{
    errs::Result,
    list::TaskId,
    todotxt::{Kind, Line, TokenView, is_claim_key},
};

/// The index of the first tag with `key`.
pub(super) fn first_of_key(line: &Line, key: &[u8]) -> Option<usize> {
    line.tokens().position(|t| t.is_tag(key))
}

/// Whether `tok` is a `started:`, `ended:` or `owner:` tag.
pub(super) fn is_claim_tag(tok: &TokenView<'_>) -> bool {
    tok.kind == Kind::Tag && is_claim_key(tok.key)
}

/// What to do instead of writing `ended:` by hand.
pub(super) const ENDED_HINT: &str = "ended: is written by lsty do";

/// The texts of the `started:`, `ended:` and `owner:` tokens, sorted.
pub(super) fn claim_tokens(line: &Line) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = line
        .tokens()
        .filter(is_claim_tag)
        .map(|t| t.text.to_vec())
        .collect();
    out.sort();
    out
}

impl Tx {
    /// `line` with `token` appended; a token that would turn into a
    /// stamp is refused for task `id`.
    pub(super) fn append_tok(
        &self,
        id: TaskId,
        line: &Line,
        token: &[u8],
    ) -> Result<Line> {
        line.append_token(token)
            .map_err(|_| self.stamp_word_refusal(id))
    }

    /// `line` without every token `matches` accepts, and how many that
    /// were; removing one that would turn a word into a stamp is refused
    /// for task `id`.
    pub(super) fn remove_where(
        &self,
        id: TaskId,
        line: &Line,
        matches: impl Fn(&TokenView<'_>) -> bool,
    ) -> Result<(Line, usize)> {
        let cut = line.cut(&matches);
        if !line.same_stamps(&cut) {
            return Err(self.stamp_word_refusal(id));
        }
        Ok((cut, line.tokens().filter(matches).count()))
    }
}

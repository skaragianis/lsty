//! The parts of a raw line that a person cannot change in INSERT mode,
//! and where editing starts. Positions count bytes.

use std::ops::Range;

use lsty_core::{
    errs::lossy,
    todotxt::{Kind, Line},
};
use unicode_segmentation::UnicodeSegmentation;

use crate::field::Field;

/// Bytes of the done mark and its space.
const DONE_MARK: usize = 2;

/// The read-only ranges of a line, the first position the cursor may
/// take, and where the description begins.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Segments {
    pub(crate) ro: Vec<Range<usize>>,
    pub(crate) floor: usize,
    pub(crate) desc: usize,
}

impl Segments {
    /// The segments of `text`: the done mark is fixed, and so is the
    /// first `id:` tag when `lock_id`; the dates are text.
    pub(crate) fn of(text: &str, lock_id: bool) -> Self {
        let line = Line::parse(text);
        let mut ro = Vec::new();
        let mut floor = 0;
        if line.is_done() {
            ro.push(0..DONE_MARK);
            floor = DONE_MARK;
        }
        if lock_id && let Some(tok) = line.tokens().find(|t| t.is_tag(b"id")) {
            ro.push(tok.start..tok.start + tok.text.len());
        }
        Self {
            ro,
            floor,
            desc: line.head().len(),
        }
    }
}

/// The field of `text` with the cursor at `at`. Where that is against an
/// `id:` the field does not lock, a gap opens there, between the two.
pub(crate) fn line_field(text: &str, at: usize, lock_id: bool) -> Field {
    let mut seg = Segments::of(text, true);
    let at = at.max(seg.floor);
    // Only the `id:` of a twin is not locked, so there is one: the last.
    let id = seg.ro.pop_if(|_| !lock_id);
    let Some(id) = id.filter(|id| [id.start, id.end].contains(&at)) else {
        return Field::locked(text, &seg.ro, seg.floor, at);
    };
    let (before, after) = text.split_at(at);
    let at = at + usize::from(id.end == at);
    Field::locked(&format!("{before} {after}"), &seg.ro, seg.floor, at)
}

/// Where each cluster of `text` starts, and then where it ends, in
/// bytes.
pub(crate) fn cluster_edges(text: &str) -> Vec<usize> {
    let starts = text.grapheme_indices(true).map(|(b, _)| b);
    starts.chain([text.len()]).collect()
}

/// The field of `text` with the cursor at the end of its text, before
/// the gap and the `id:` that end it, and never before the head. Where
/// `append` would put text inside a cluster, as after a mark that
/// precedes the gap, the cursor goes before that cluster instead.
pub(crate) fn at_end(text: &str, lock_id: bool) -> Field {
    let end = Line::parse(text).append_at();
    let edges = cluster_edges(text);
    let at = edges.into_iter().rfind(|&at| at <= end).unwrap_or(0);
    line_field(text, at, lock_id)
}

/// The field of `text` with the cursor at the start of its description.
pub(crate) fn described(text: &str, lock_id: bool) -> Field {
    line_field(text, Segments::of(text, lock_id).desc, lock_id)
}

/// `text` without the free text of its description, and the position
/// where that text began. A space keeps the tags apart from it,
/// and a tag that touches the one before it stays against it.
pub(crate) fn cleared(text: &str) -> (String, usize) {
    let seg = Segments::of(text, true);
    let line = Line::parse(text);
    let head = &text[..seg.desc];
    let mut kept: Vec<String> = Vec::new();
    let (mut first, mut end) = (None, 0);
    for tok in line.tokens() {
        if tok.kind != Kind::Word {
            let text = lossy(tok.text);
            match kept.last_mut() {
                Some(last) if tok.start == end => last.push_str(&text),
                _ => kept.push(text),
            }
            end = tok.start + tok.text.len();
        } else if first.is_none() {
            first = Some(kept.len());
        }
    }
    let split = first.unwrap_or(0);
    let (before, after) = kept.split_at(split);
    let mut before = before.join(" ");
    let mut after = after.join(" ");
    if !before.is_empty() {
        before.push(' ');
    }
    if !after.is_empty() {
        after.insert(0, ' ');
    }
    let at = head.len() + before.len();
    (format!("{head}{before}{after}"), at)
}

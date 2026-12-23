//! Trimming white space off bytes that are not always UTF-8.

use std::ops::Range;

use super::is_gap;

/// The line breaks: line feed, vertical tab, form feed, carriage return,
/// next line, line and paragraph separator.
pub const BREAKS: [char; 7] = [
    '\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}',
];

/// `text` as one line: a tab and every line break (line feed, vertical
/// tab, form feed, carriage return, next line, line and paragraph
/// separator; a carriage return and line feed are one) is a space. Also
/// the number of line breaks it had.
pub fn one_line(text: &str) -> (String, usize) {
    let text = text.replace("\r\n", "\n");
    let breaks = text.matches(BREAKS).count();
    (text.replace(BREAKS, " ").replace('\t', " "), breaks)
}

/// `raw` as a word to put in a text: none when it is not UTF-8 or holds a
/// line break, as the word put there would be another, or be refused.
pub fn word_of(raw: &[u8]) -> Option<&str> {
    word_without(raw, |c| BREAKS.contains(&c))
}

/// [`word_of`] for a word of a command line, which no NUL byte can be in.
pub fn argument_of(raw: &[u8]) -> Option<&str> {
    word_without(raw, |c| c == '\0' || BREAKS.contains(&c))
}

/// `raw` as text, if it is UTF-8 with none of the `refused` characters:
/// line breaks and control characters before them.
fn word_without(raw: &[u8], refused: fn(char) -> bool) -> Option<&str> {
    // each of them has one of these bytes, and few words do; no early end
    #[expect(
        clippy::needless_bitwise_bool,
        reason = "with no jumps the compiler tests many bytes at once"
    )]
    let odd = raw.iter().fold(false, |any, b| {
        any | (*b <= b'\r') | (*b == 0xc2) | (*b == 0xe2)
    });
    let word = str::from_utf8(raw).ok()?;
    (!odd || !word.contains(refused)).then_some(word)
}

/// `bytes` without the spaces and tabs around its words. A carriage
/// return at the end is of the line end, not of the text.
pub(crate) fn trim_gaps(bytes: &[u8]) -> &[u8] {
    let kept = trim_gaps_end(bytes);
    let start = kept.iter().take_while(|b| is_gap(**b)).count();
    kept.get(start..).unwrap_or_default()
}

/// [`trim_gaps`] at the end only.
pub(crate) fn trim_gaps_end(bytes: &[u8]) -> &[u8] {
    let keep = bytes
        .iter()
        .rposition(|b| !is_gap(*b) && *b != b'\r')
        .map_or(0, |at| at + 1);
    bytes.get(..keep).unwrap_or_default()
}

/// The range of `bytes` without the Unicode white space at each end.
/// Bytes that are not UTF-8 are not white space: they stop the trimming
/// on their side.
pub fn trim_range(bytes: &[u8]) -> Range<usize> {
    let start = leading_white_space(bytes);
    let rest = bytes.get(start..).unwrap_or_default();
    start..bytes.len() - trailing_white_space(rest)
}

/// `bytes` without the Unicode white space at each end; see
/// [`trim_range`].
pub fn trim(bytes: &[u8]) -> &[u8] {
    bytes.get(trim_range(bytes)).unwrap_or_default()
}

fn leading_white_space(bytes: &[u8]) -> usize {
    let Some(first) = bytes.utf8_chunks().next() else {
        return 0;
    };
    let valid = first.valid();
    valid.len() - valid.trim_start().len()
}

fn trailing_white_space(bytes: &[u8]) -> usize {
    let Some(last) = bytes.utf8_chunks().last() else {
        return 0;
    };
    if !last.invalid().is_empty() {
        return 0;
    }
    let valid = last.valid();
    valid.len() - valid.trim_end().len()
}

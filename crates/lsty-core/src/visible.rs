//! Text that is safe to show on a terminal: every character a terminal
//! acts on is replaced by a one-cell picture, so that nothing in a file,
//! an argument or the environment can move the cursor, set the title,
//! recolour the screen or turn the text after it around.

use std::borrow::Cow;

/// Whether a terminal acts on `c`: a control character, a line or
/// paragraph separator, or a control that turns text around (U+202A to
/// U+202E, U+2066 to U+2069). Each is a grapheme cluster of its own.
pub const fn is_raw(c: char) -> bool {
    match c {
        '\0'..='\u{7e}' => c < ' ',
        '\u{7f}'..='\u{2027}' => c < '\u{a0}',
        _ => matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'),
    }
}

/// `c`, or its picture when it is raw: U+2400 plus its code for C0
/// (U+2421 for DEL), U+FFFD for any other.
fn shown(c: char) -> char {
    let picture = match c {
        '\0'..='\u{1f}' => char::from_u32(0x2400 + u32::from(c)),
        '\u{7f}' => Some('\u{2421}'),
        _ if is_raw(c) => None,
        _ => return c,
    };
    picture.unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// Whether `c` is drawn as a gap between words: white space, or the
/// picture of a control character that is white space (U+0009 to U+000D).
/// A break past ASCII is drawn as U+FFFD, so it is part of a word.
pub(crate) fn is_gap(c: char) -> bool {
    match c {
        ' ' | '\t'..='\r' | '\u{2409}'..='\u{240d}' => true,
        '\0'..='\u{7f}' => false,
        _ => c.is_whitespace() && !is_raw(c),
    }
}

/// Whether a raw character starts at the first of three bytes of UTF-8
/// that follow each other. No branch, so that [`raw_in_block`] runs on all
/// its places at once.
fn starts_raw(a: u8, b: u8, c: u8) -> bool {
    a.is_ascii_control()
        | (a == 0xc2) & (0x80..0xa0).contains(&b)
        | (a == 0xe2)
            & ((b == 0x80) & (0xa8..=0xae).contains(&c)
                | (b == 0x81) & (0xa6..=0xa9).contains(&c))
}

/// Whether a raw character starts at one of the first 16 bytes.
fn raw_in_block(block: &[u8; 18]) -> bool {
    (0..16).fold(false, |raw, at| {
        raw | starts_raw(block[at], block[at + 1], block[at + 2])
    })
}

/// Whether `text` holds a raw character. A text shorter than half a block
/// costs less a character at a time.
fn holds_raw(text: &str) -> bool {
    if text.len() < 8 {
        text.chars().any(is_raw)
    } else {
        raw_in_blocks(text.as_bytes())
    }
}

/// [`holds_raw`] by blocks of 16 bytes, at a cost that the length alone
/// sets. Out of line, so that a short text does not pay for its registers.
#[inline(never)]
fn raw_in_blocks(mut text: &[u8]) -> bool {
    while let Some(block) = text.first_chunk() {
        if raw_in_block(block) {
            return true;
        }
        text = &text[16..];
    }
    // 17 bytes at most; the last of them can be a raw character of one byte
    let mut block = [b' '; 18];
    block[..text.len()].copy_from_slice(text);
    raw_in_block(&block) || text.last().is_some_and(u8::is_ascii_control)
}

/// `text` with every raw character drawn as its picture, so that widths
/// agree with drawing. Text without one is returned as it is.
pub fn visible(text: Cow<'_, str>) -> Cow<'_, str> {
    if !holds_raw(&text) {
        return text;
    }
    Cow::Owned(text.chars().map(shown).collect())
}

/// Like [`visible`] for bytes, each byte that is not UTF-8 drawn as
/// U+FFFD. Bytes that need nothing are returned as they are. A line break
/// is drawn too: text of several lines is drawn line by line.
pub fn visible_bytes(text: &[u8]) -> Cow<'_, [u8]> {
    let plain = if text.is_ascii() {
        // no branch, so that the compiler runs a block of bytes at a time
        text.iter()
            .fold(true, |plain, b| plain & (b' '..=b'~').contains(b))
    } else {
        str::from_utf8(text).is_ok_and(|text| !holds_raw(text))
    };
    if plain {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for chunk in text.utf8_chunks() {
        out.extend(chunk.valid().chars().map(shown));
        out.extend(chunk.invalid().iter().map(|_| '\u{fffd}'));
    }
    Cow::Owned(out.into_bytes())
}

#[cfg(test)]
mod tests;

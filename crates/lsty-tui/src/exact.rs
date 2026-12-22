//! The text of a line in a field: every byte of the line, and nothing
//! else, so that a commit writes what the person did not touch as it was.

use lsty_core::theme::Slot;

use crate::text::Span;

/// The line breaks that are not control characters.
const LS: char = '\u{2028}';
const PS: char = '\u{2029}';

/// The byte `80` to `FF` that is not UTF-8 stands in a text as the
/// character this much past it, at the end of the last plane.
const BYTES: u32 = 0x10_ff00;

/// The first byte, in UTF-8, of every character that stands for one.
const LEAD: u8 = 0xf4;

/// The byte `c` stands for.
fn byte_of(c: char) -> Option<u8> {
    let low = u32::from(c).checked_sub(BYTES)?;
    u8::try_from(low).ok().filter(|b| *b >= 0x80)
}

/// `raw` as text: a byte that is not UTF-8, and each byte of a character
/// that stands for one, is the character that stands for it.
pub(crate) fn text_of(raw: &[u8]) -> String {
    if !raw.contains(&LEAD)
        && let Ok(text) = str::from_utf8(raw)
    {
        return text.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let stand = |b: &u8| char::from_u32(BYTES + u32::from(*b));
    for chunk in raw.utf8_chunks() {
        for c in chunk.valid().chars() {
            if byte_of(c).is_some() {
                let mut buf = [0; 4];
                let bytes = c.encode_utf8(&mut buf).as_bytes();
                out.extend(bytes.iter().filter_map(stand));
            } else {
                out.push(c);
            }
        }
        out.extend(chunk.invalid().iter().filter_map(stand));
    }
    out
}

/// The bytes `text` holds: `text_of` taken back.
pub(crate) fn raw_of(text: &str) -> Vec<u8> {
    if !text.as_bytes().contains(&LEAD) {
        return text.as_bytes().to_vec();
    }
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match byte_of(c) {
            Some(b) => out.push(b),
            None => out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

/// Whether a character goes in a field as typed: not a control, not a
/// line break, not one that stands for a byte.
pub(crate) fn typable(c: char) -> bool {
    !c.is_control() && (c < LS || c != LS && c != PS && byte_of(c).is_none())
}

/// `text` as a field draws it, in `slot`: each character as the list draws
/// it, but U+FFFD for a line separator or a byte that is not UTF-8.
pub(crate) fn drawn(text: String, slot: Option<Slot>) -> Span<'static> {
    let other = |c: char| !c.is_control() && !typable(c);
    let text = if text.contains(other) {
        text.replace(other, "\u{fffd}")
    } else {
        text
    };
    Span::new(text, slot)
}

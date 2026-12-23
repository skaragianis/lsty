//! The text of a line in a field: every byte of the line, and nothing
//! else, so that a commit writes what the person did not touch as it was.

use std::iter;

use lsty_core::theme::Slot;

use crate::text::Span;

/// The line breaks that are not control characters.
const LS: char = '\u{2028}';
const PS: char = '\u{2029}';

/// The byte `80` to `FF` that is not UTF-8 stands in a text as the
/// character this much past it, at the end of the last plane.
const BYTES: u32 = 0x10_ff00;

/// The mark after a character of the file that would be taken for a byte,
/// and after each mark of the file. It joins the character before it, so
/// the field moves over the two, and deletes them, as one.
const OWN: char = '\u{e01ef}';

/// The first byte, in UTF-8, of `OWN`; that of a character that stands for
/// a byte is higher.
const LEAD: u8 = 0xf3;

/// Whether a line of these bytes and its text are the same.
pub(crate) fn same(raw: &[u8]) -> bool {
    raw.iter().copied().max() < Some(LEAD)
}

/// `same` for a word of a few bytes, as the popup asks at each key: a
/// plain loop costs less there than the one that reads a line at once.
pub(crate) fn same_word(word: &str) -> bool {
    !word.bytes().any(|b| b >= LEAD)
}

/// The byte `c` stands for.
fn byte_of(c: char) -> Option<u8> {
    let low = u32::from(c).checked_sub(BYTES)?;
    u8::try_from(low).ok().filter(|b| *b >= 0x80)
}

/// `raw` as text: a byte that is not UTF-8 is the character that stands for
/// it, and a character that would be taken for one is marked `OWN`.
pub(crate) fn text_of(raw: &[u8]) -> String {
    if same(raw)
        && let Ok(text) = str::from_utf8(raw)
    {
        return text.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let stand = |b: &u8| char::from_u32(BYTES + u32::from(*b));
    for chunk in raw.utf8_chunks() {
        for c in chunk.valid().chars() {
            out.push(c);
            if c == OWN || byte_of(c).is_some() {
                out.push(OWN);
            }
        }
        out.extend(chunk.invalid().iter().filter_map(stand));
    }
    out
}

/// The characters of `text` without the marks `text_of` added, each with
/// the byte it stands for.
fn unmarked(text: &str) -> impl Iterator<Item = (char, Option<u8>)> {
    let mut chars = text.chars().peekable();
    iter::from_fn(move || {
        let c = chars.next()?;
        // The file's own marks are pairs, so an odd one is that of `c`.
        let marks = || chars.clone().take_while(|m| *m == OWN).count();
        let own = c == OWN || byte_of(c).is_some() && marks() % 2 == 1;
        if own {
            chars.next_if_eq(&OWN);
        }
        Some((c, byte_of(c).filter(|_| !own)))
    })
}

/// The bytes `text` holds: `text_of` taken back.
pub(crate) fn raw_of(text: &str) -> Vec<u8> {
    if same(text.as_bytes()) {
        return text.as_bytes().to_vec();
    }
    let mut out = Vec::with_capacity(text.len());
    for (c, byte) in unmarked(text) {
        match byte {
            Some(b) => out.push(b),
            None => out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

/// Whether a character goes in a field as typed: not a control, not a
/// line break, not one that stands for a byte.
pub(crate) fn typable(c: char) -> bool {
    !c.is_control()
        && (c < LS || ![LS, PS, OWN].contains(&c) && byte_of(c).is_none())
}

/// `text` as a field draws it, in `slot`: each character of the file as the
/// list draws it, but U+FFFD for a byte that is not UTF-8. It is as wide as
/// `text`: a second U+E01EF after the first changes no width.
pub(crate) fn drawn(text: String, slot: Option<Slot>) -> Span<'static> {
    let byte = |c| byte_of(c).is_some();
    let text = if text.contains(byte) || text.contains(OWN) {
        let shown = |(c, b): (_, Option<_>)| b.map_or(c, |_| '\u{fffd}');
        unmarked(&text).map(shown).collect()
    } else {
        text
    };
    Span::new(text, slot)
}

//! Text that is safe to show on a terminal: every character a terminal
//! acts on is replaced by a one-cell picture, so that nothing in a file,
//! an argument or the environment can move the cursor, set the title,
//! recolour the screen or turn the text after it around.

use std::{borrow::Cow, io};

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
const fn shown(c: char) -> char {
    let picture = match c {
        '\0'..='\u{1f}' => char::from_u32(0x2400 + c as u32),
        '\u{7f}' => Some('\u{2421}'),
        _ if is_raw(c) => None,
        _ => return c,
    };
    match picture {
        Some(picture) => picture,
        None => char::REPLACEMENT_CHARACTER,
    }
}

/// Whether `c` is drawn as a gap between words: white space, or the
/// picture of a control character that is white space (U+0009 to U+000D).
/// A break past ASCII is drawn as U+FFFD, so it is part of a word.
pub(crate) const fn is_gap(c: char) -> bool {
    match c {
        ' ' | '\t'..='\r' | '\u{2409}'..='\u{240d}' => true,
        '\0'..='\u{7f}' => false,
        _ => c.is_whitespace() && !is_raw(c),
    }
}

/// Whether a raw character starts at the first of three bytes of UTF-8
/// that follow each other. No branch, so that [`raw_in_block`] runs on all
/// its places at once.
fn starts_raw([a, b, c]: [u8; 3]) -> bool {
    a.is_ascii_control()
        | (a == 0xc2) & (0x80..0xa0).contains(&b)
        | (a == 0xe2)
            & ((b == 0x80) & (0xa8..=0xae).contains(&c)
                | (b == 0x81) & (0xa6..=0xa9).contains(&c))
}

/// Whether a raw character starts at one of the first 16 bytes.
fn raw_in_block(block: &[u8; 18]) -> bool {
    (0..16).fold(false, |raw, at| {
        raw | starts_raw([block[at], block[at + 1], block[at + 2]])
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

/// How many bytes of a text are drawn at once, and with those that a
/// character at the last of them can have more, or a run of letters.
const BLOCK: usize = 64;
const AHEAD: usize = BLOCK + 7;

/// The room to draw a block in, behind the byte before it: more than three
/// times as long, and no index of one byte leaves it, nor eight bytes there.
const ROOM: usize = 256 + 8;

/// The room for the blocks that are written at once.
const PART: usize = 768;

/// What a character is drawn as: the low bytes of a word, and how many.
type Drawn<Word = u32> = (Word, u8);

const GAP: Drawn = drawn(' ');
const BAD: Drawn = drawn(char::REPLACEMENT_CHARACTER);

/// `c` as it is, three bytes at most.
const fn drawn(c: char) -> Drawn {
    let mut to = [0; 4];
    let len = c.encode_utf8(&mut to).len();
    (u32::from_le_bytes(to), len.to_le_bytes()[0])
}

/// What each byte is drawn as by itself: [`shown`], a gap as a space, and
/// past ASCII as one that is not UTF-8. The second row is for `OWN`: there
/// each raw character that is no gap is as it is.
static ALONE: [[Drawn; 256]; 2] = [alone(false), alone(true)];

const fn alone(own: bool) -> [Drawn; 256] {
    let mut alone = [BAD; 256];
    let mut b = 0_u8;
    while b.is_ascii() {
        let seen = if own { b as char } else { shown(b as char) };
        alone[b as usize] = if is_gap(seen) { GAP } else { drawn(seen) };
        b += 1;
    }
    alone
}

/// Gives `write` the parts of `text` as a person sees it, which is the one
/// form a guard is printed and compared in: each run of gaps one space, none
/// at either end, each raw character its picture and each byte that is not
/// UTF-8 U+FFFD. Drawn as it is written, so that no text is held twice.
pub(crate) fn write_seen(
    text: &[u8],
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    if is_squashed(text) {
        return write(text);
    }
    write_squashed::<false>(text, write).map(|_| ())
}

/// [`write_seen`] for a text that is not squashed. With `OWN` each raw
/// character that is no gap stays as it is, as the JSON gives it, and the
/// answer is how many bytes more the text has as a person sees it, `None` when
/// there was no such character. Without `OWN` the answer is always `None`.
pub(crate) fn write_squashed<const OWN: bool>(
    mut text: &[u8],
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<Option<usize>> {
    let mut more = None;
    // the first byte is the one written last: at the start a space, behind
    // which no gap is drawn
    let mut out = [b' '; PART];
    let mut len = 1;
    loop {
        while !text.is_empty()
            && let Some(to) =
                out.get_mut(len - 1..).and_then(<[u8]>::first_chunk_mut)
        {
            // the spaces behind the end of the text are a gap at its end
            let mut last = [b' '; AHEAD];
            let block = text.first_chunk().unwrap_or_else(|| {
                last[..text.len()].copy_from_slice(text);
                &last
            });
            let (taken, size) = draw::<OWN>(block, to, &mut more);
            text = text.get(taken..).unwrap_or_default();
            len += size;
        }
        // a space at the end waits for what follows it
        let drawn = out.get(..len).unwrap_or_default();
        let seen = drawn.strip_suffix(b" ").unwrap_or(drawn);
        write(seen.get(1..).unwrap_or_default())?;
        if text.is_empty() {
            return Ok(more);
        }
        len = len - seen.len() + 1;
        [out[0], out[1]] = [seen.last().copied().unwrap_or(b' '), b' '];
    }
}

/// Whether `text` is ASCII and seen as it is: nothing raw in it, and no gap
/// but one space between two words. No branch, so that the compiler runs a
/// block of bytes at a time.
pub(crate) fn is_squashed(text: &[u8]) -> bool {
    let plain = |plain, b: &u8| plain & (b' '..=b'~').contains(b);
    let twice = |twice, pair: &[u8; 2]| twice | is_double(*pair);
    text.is_ascii()
        && text.iter().fold(true, plain)
        && !text.array_windows().fold(false, twice)
        && text.first() != Some(&b' ')
        && text.last() != Some(&b' ')
}

/// Whether both are spaces. No branch, as [`is_squashed`].
#[expect(
    clippy::needless_bitwise_bool,
    reason = "a branch keeps the compiler from a block of bytes at a time"
)]
fn is_double([a, b]: [u8; 2]) -> bool {
    (a == b' ') & (b == b' ')
}

/// Draws a block in `to` behind its first byte, which is the one before, and
/// says how many bytes that took and how many it gave.
#[inline]
fn draw<const OWN: bool>(
    block: &[u8; AHEAD],
    to: &mut [u8; ROOM],
    more: &mut Option<usize>,
) -> (usize, usize) {
    let bytes = &block[..BLOCK];
    let longer = |any, b: &u8| any | (0xc2..=0xf4).contains(b);
    if bytes.iter().fold(false, longer) {
        return draw_each::<OWN>(block, to, more);
    }
    for (to, b) in to[1..].iter_mut().zip(bytes) {
        *to = if (b'\t'..=b'\r').contains(b) {
            b' '
        } else {
            *b
        };
    }
    let (mut odd, mut twice) = (false, false);
    for pair in to[..=BLOCK].array_windows() {
        odd |= !(b' '..=b'~').contains(&pair[1]);
        twice |= is_double(*pair);
    }
    if twice {
        return draw_each::<OWN>(block, to, more);
    }
    if !odd {
        return (BLOCK, BLOCK);
    }
    // no gap is odd here: each is a space by now
    let count = |n, b: &u8| n + u8::from(b.is_ascii_control());
    let raw = 2 * usize::from(to[1..=BLOCK].iter().fold(0, count));
    *more = OWN.then(|| more.unwrap_or_default() + raw);
    let alone = &ALONE[usize::from(OWN)];
    let mut end = 1_u8;
    for b in bytes {
        let (word, size) = alone[usize::from(*b)];
        let at = usize::from(end);
        to[at..at + 4].copy_from_slice(&word.to_le_bytes());
        end = end.wrapping_add(size);
    }
    (BLOCK, usize::from(end) - 1)
}

/// Like [`draw`], a character at a time: for characters of more bytes, and
/// for a gap behind a gap.
fn draw_each<const OWN: bool>(
    block: &[u8; AHEAD],
    to: &mut [u8; ROOM],
    more: &mut Option<usize>,
) -> (usize, usize) {
    let (mut taken, mut end) = (0, 1_u8);
    while let Some(next) = block[taken..].first_chunk() {
        let (seen, len) = first::<OWN>(next, more);
        taken += len;
        let (word, size) = seen.unwrap_or_else(|| {
            let before = to[usize::from(end.wrapping_sub(1))];
            (GAP.0.into(), u8::from(before != b' '))
        });
        let at = usize::from(end);
        to[at..at + 8].copy_from_slice(&word.to_le_bytes());
        end = end.wrapping_add(size);
    }
    (taken, usize::from(end) - 1)
}

/// What the first of `next` is drawn as, `None` for a gap, and how many bytes
/// it has: a run of letters, a character, or a byte that is not UTF-8.
#[inline]
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "a copy is taken apart and put together again"
)]
#[expect(
    clippy::match_same_arms,
    reason = "text in a language is told by the fewest questions"
)]
fn first<const OWN: bool>(
    next: &[u8; 8],
    more: &mut Option<usize>,
) -> (Option<Drawn<u64>>, usize) {
    let as_it_is =
        |len: u8| (Some((u64::from_le_bytes(*next), len)), usize::from(len));
    let bad = |len| (Some((BAD.0.into(), BAD.1)), len);
    let mut raw = |len: u8| {
        if OWN {
            let longer = usize::from(BAD.1 - len);
            *more = Some(more.unwrap_or_default() + longer);
            as_it_is(len)
        } else {
            bad(len.into())
        }
    };
    match *next {
        [b @ ..0x80, ..] => {
            if OWN && b <= b' ' {
                return match *next {
                    [b' ', b' ', ..] => {
                        (None, alike([*next, [b' '; 8]]).into())
                    }
                    [b' ' | b'\t'..=b'\r', ..] => (None, 1),
                    _ => raw(1),
                };
            }
            let letters = letters(*next);
            if letters > 0 {
                return as_it_is(letters);
            }
            // only DEL is left
            if OWN {
                return raw(1);
            }
            let (word, size) = ALONE[0][usize::from(b)];
            ((word != GAP.0).then_some((word.into(), size)), 1)
        }
        // `is_raw`, then `is_gap`
        [0xc2, 0x80..0xa0, ..] => raw(2),
        [0xc2, 0xa0, ..] => (None, 2),
        // no first byte, or a character cut short; two arms take fewer
        // questions than one
        [..0xc2, ..] => bad(1),
        [_, ..0x80 | 0xc0.., ..] => bad(1),
        [..0xe0, ..] => as_it_is(2),
        [_, _, ..0x80 | 0xc0..=0xff, ..] => bad(1),
        // each other that `is_gap`
        [0xe1, 0x9a, 0x80, ..]
        | [0xe2, 0x80, 0x80..=0x8a | 0xaf, ..]
        | [0xe2, 0x81, 0x9f, ..]
        | [0xe2, 0x90, 0x89..=0x8d, ..]
        | [0xe3, 0x80, 0x80, ..] => (None, 3),
        // each other that `is_raw`
        [0xe2, 0x80, 0xa8..=0xae, ..] | [0xe2, 0x81, 0xa6..=0xa9, ..] => {
            raw(3)
        }
        // longer than it has to be, or half of a pair
        [0xe0, ..0xa0, ..] | [0xed, 0xa0..=0xff, ..] => bad(1),
        [..0xf0, ..] => as_it_is(3),
        [0xf0, 0x90..=0xff, _, 0x80..0xc0, ..]
        | [0xf1..=0xf3, _, _, 0x80..0xc0, ..]
        | [0xf4, ..0x90, _, 0x80..0xc0, ..] => as_it_is(4),
        _ => bad(1),
    }
}

/// A one in each byte.
const EACH: u64 = u64::MAX / 0xff;

/// How many of `bytes`, up to the first other, are ASCII drawn as it is, and
/// no space.
fn letters(bytes: [u8; 8]) -> u8 {
    let all = u64::from_le_bytes(bytes);
    // each other byte has its high bit in one of the two, and what a byte
    // carries goes only to those behind it
    let past = all.wrapping_add(EACH);
    let short = all.wrapping_sub(EACH * 0x21);
    let other = (past | short) & (EACH * 0x80);
    alike([other.to_le_bytes(), [0; 8]])
}

/// How many bytes, up to the first other, the two share.
fn alike(two: [[u8; 8]; 2]) -> u8 {
    let [one, other] = two.map(u64::from_le_bytes);
    (one ^ other).trailing_zeros().to_le_bytes()[0] / 8
}

#[cfg(test)]
mod tests;

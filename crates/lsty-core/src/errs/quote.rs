use std::{
    fmt::Write as _,
    io::{self, Write},
};

use super::quote_table::NOT_PRINTABLE;
use crate::visible::{is_raw, write_seen};

/// Whether `c` is printed as itself inside a quoted string.
fn is_printable(c: char) -> bool {
    let n = u32::from(c);
    let at = NOT_PRINTABLE.partition_point(|&(_, last)| last < n);
    NOT_PRINTABLE.get(at).is_none_or(|&(first, _)| n < first)
}

/// `text` in double quotes, with C-style escapes for quotes, backslashes,
/// control characters and every character that is not printable. Each byte
/// that is not part of valid UTF-8 becomes `\xNN`, one byte at a time.
pub fn quote(text: impl AsRef<[u8]>) -> String {
    let mut out = String::from("\"");
    for chunk in text.as_ref().utf8_chunks() {
        chunk.valid().chars().for_each(|c| push_char(&mut out, c));
        for b in chunk.invalid() {
            write!(out, "\\x{b:02x}").ok();
        }
    }
    out.push('"');
    out
}

/// `words`, each and a space, as bash, zsh, fish and sh read them back:
/// bare when a word holds nothing a shell reads apart, else quoted, as one
/// that starts with `%` is: fish reads `%self` as its process id. Unless
/// `raw`, which JSON escapes, a word with a raw character is printed by
/// `printf` (in fish since 3.4). `None` when one ends in a newline, which a
/// command substitution drops.
pub(super) fn shell_words(words: &[String], raw: bool) -> Option<String> {
    let safe = |c: char| c.is_ascii_alphanumeric() || "_./:@+-,%".contains(c);
    let mut out = String::new();
    for word in words {
        if !raw && word.contains(is_raw) {
            if word.ends_with('\n') {
                return None;
            }
            push_printf(&mut out, word);
        } else if word.starts_with(|c| c != '%') && word.chars().all(safe) {
            out.push_str(word);
        } else {
            out.push_str(&quoted(word));
        }
        out.push(' ');
    }
    Some(out)
}

/// `word` in single quotes, each `'` and `\` outside them: fish reads `\'`
/// and `\\` inside.
fn quoted(word: &str) -> String {
    let mut out = Vec::with_capacity(word.len() + 2);
    out.push(b'\'');
    SHELL.write(word.as_bytes(), &mut out).ok();
    out.push(b'\'');
    String::from_utf8(out).unwrap_or_default()
}

/// A text between the single quotes of a shell.
pub static SHELL: Escapes<2> =
    Escapes::new([(b'\'', br"'\''"), (b'\\', br"'\\'")]);

/// The text of a line that a hint quotes to guard its task: as the line
/// holds it, and drawn only as it is written, for it can be long.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guard(pub Vec<u8>);

impl Guard {
    /// Writes the text as a person sees it, nothing raw in it, with
    /// `escapes`.
    pub fn write<const N: usize>(
        &self,
        escapes: &Escapes<N>,
        w: &mut impl Write,
    ) -> io::Result<()> {
        write_seen(&self.0, |part| escapes.write(part, w))
    }
}

/// How many bytes of a text are looked at, and written, at a time.
const PART: usize = 128;

/// How many of those are written with an index held in a byte.
const BLOCK: usize = 32;

/// The room a block is written in: any size a byte counts, and a word.
const ROOM: usize = 256 + 8;

/// How a few bytes of ASCII are written in a text.
#[derive(Debug)]
pub struct Escapes<const N: usize> {
    of: [u8; N],
    /// What each byte is written as, and how long that is.
    words: [[u8; 8]; 256],
    sizes: [u8; 256],
}

impl<const N: usize> Escapes<N> {
    /// Each byte with what is written for it, seven bytes at most.
    pub const fn new(texts: [(u8, &[u8]); N]) -> Self {
        let mut of = [0; N];
        let mut words = [[0; 8]; 256];
        let mut sizes = [1; 256];
        let mut b = 0_usize;
        while b < words.len() {
            words[b][0] = b.to_le_bytes()[0];
            b += 1;
        }
        let mut i = 0;
        while i < N {
            let (byte, text) = texts[i];
            of[i] = byte;
            let word = &mut words[byte as usize];
            word.split_at_mut(text.len()).0.copy_from_slice(text);
            sizes[byte as usize] = text.len().to_le_bytes()[0];
            i += 1;
        }
        Self { of, words, sizes }
    }

    /// Writes `text` to `w`: at once what holds none of the bytes, the rest
    /// a part at a time, so that a long text is never held as it is written.
    pub fn write(&self, text: &[u8], w: &mut impl Write) -> io::Result<()> {
        // room for a block after a whole part too, whose rest is empty
        let mut written = [0; PART * 8 + ROOM];
        let mut from = 0;
        for (i, part) in text.chunks(PART).enumerate() {
            if !self.is_in(part) {
                continue;
            }
            w.write_all(text.get(from..i * PART).unwrap_or_default())?;
            from = i * PART + part.len();
            // blocks of one size, whose loop the compiler unrolls
            let (blocks, rest) = part.as_chunks::<BLOCK>();
            let mut end = 0;
            for block in blocks {
                end += self.escape(block, written.get_mut(end..));
            }
            end += self.escape(rest, written.get_mut(end..));
            w.write_all(written.get(..end).unwrap_or_default())?;
        }
        w.write_all(text.get(from..).unwrap_or_default())
    }

    /// Whether `part` holds one of the bytes.
    #[expect(
        clippy::needless_bitwise_bool,
        reason = "with no jumps the compiler tests many bytes at once"
    )]
    fn is_in(&self, part: &[u8]) -> bool {
        let of = self.of;
        let holds = |part: &[u8]| {
            part.iter().fold(false, |any, b| {
                of.iter().fold(any, |any, byte| any | (b == byte))
            })
        };
        // of a size the compiler knows, but for the last
        part.as_array::<PART>()
            .map_or_else(|| holds(part), |part| holds(part))
    }

    /// Writes `block` to the start of `to`, which has room for one, and says
    /// how long it is.
    #[inline]
    fn escape(&self, block: &[u8], to: Option<&mut [u8]>) -> usize {
        let mut size = 0_u8;
        let to = to.and_then(|to| to.first_chunk_mut::<ROOM>());
        let Some(to) = to else { return 0 };
        // a whole word each time, of which the next keeps its size
        for &b in block {
            let at = usize::from(size);
            to[at..at + 8].copy_from_slice(&self.words[usize::from(b)]);
            size = size.wrapping_add(self.sizes[usize::from(b)]);
        }
        size.into()
    }
}

/// Puts the `printf` of `word` after `out`: in octal each raw character and
/// each that its format, its quotes or a history would read.
fn push_printf(out: &mut String, word: &str) {
    let octal = |c| is_raw(c) || "'\\%!".contains(c);
    out.push_str("\"$(printf '");
    for (at, c) in word.char_indices() {
        if octal(c) || (at, c) == (0, '-') {
            for b in c.encode_utf8(&mut [0; 4]).bytes() {
                write!(out, "\\{b:03o}").ok();
            }
        } else {
            out.push(c);
        }
    }
    out.push_str("')\"");
}

/// A config key as a message prints it: escaped like a quoted string,
/// without the quotes.
pub fn shown(key: &str) -> String {
    let quoted = quote(key);
    quoted[1..quoted.len() - 1].to_owned()
}

fn push_char(out: &mut String, c: char) {
    match c {
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\u{7}' => out.push_str("\\a"),
        '\u{8}' => out.push_str("\\b"),
        '\u{c}' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{b}' => out.push_str("\\v"),
        c if is_printable(c) => out.push(c),
        c => escape(out, c),
    }
}

fn escape(out: &mut String, c: char) {
    let n = u32::from(c);
    match n {
        ..0x80 => write!(out, "\\x{n:02x}"),
        0x80..0x1_0000 => write!(out, "\\u{n:04x}"),
        _ => write!(out, "\\U{n:08x}"),
    }
    .ok();
}

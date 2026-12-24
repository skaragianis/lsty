use std::fmt::Write as _;

use super::quote_table::NOT_PRINTABLE;
use crate::visible::is_raw;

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
pub(crate) fn quoted(word: &str) -> String {
    let mut out = String::from("'");
    for c in word.chars() {
        if matches!(c, '\'' | '\\') {
            out.extend(["'\\", c.encode_utf8(&mut [0; 4]), "'"]);
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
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

//! The txtar archive format: a comment, then `-- name --` sections.

use std::io::Write as _;

/// A parsed archive; the sections are bytes, for data that is not text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Archive {
    /// Everything before the first section: the script.
    pub comment: String,
    /// The sections, in order: name and contents.
    pub files: Vec<(String, Vec<u8>)>,
}

impl Archive {
    /// Parses `bytes`. The comment is text, so a comment that is not is an
    /// error; a marker line is text too. A name twice is an error.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let mut archive = Self::default();
        let mut comment = Vec::new();

        for line in bytes.split_inclusive(|&b| b == b'\n') {
            let name = std::str::from_utf8(line).ok().and_then(marker);
            let Some(name) = name else {
                let data = archive.files.last_mut().map(|(_, data)| data);
                data.unwrap_or(&mut comment).extend_from_slice(line);
                continue;
            };
            if archive.files.iter().any(|(seen, _)| seen == name) {
                return Err(format!("script: section \"{name}\" twice"));
            }
            archive.files.push((name.to_owned(), Vec::new()));
        }
        if let Some((_, data)) = archive.files.last_mut() {
            end_line(data);
        }
        archive.comment =
            String::from_utf8(comment).map_err(|e| format!("script: {e}"))?;
        Ok(archive)
    }

    /// The archive as bytes.
    pub fn format(&self) -> Vec<u8> {
        let mut out = self.comment.clone().into_bytes();
        end_line(&mut out);
        for (name, data) in &self.files {
            writeln!(out, "-- {name} --").ok();
            out.extend_from_slice(data);
            end_line(&mut out);
        }
        out
    }
}

/// Ends the last line, unless there is none.
fn end_line(out: &mut Vec<u8>) {
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.push(b'\n');
    }
}

/// The name of a `-- name --` line.
fn marker(line: &str) -> Option<&str> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let name = line.strip_prefix("-- ")?.strip_suffix(" --")?.trim();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format() {
        let raw = b"exec lsty 0\n\n-- a.txt --\none\n-- b/c --\n-- d --\nlast";
        let archive = Archive::parse(raw).unwrap();
        assert_eq!(archive.comment, "exec lsty 0\n\n");
        assert_eq!(
            archive.files,
            [
                ("a.txt".to_owned(), b"one\n".to_vec()),
                ("b/c".to_owned(), Vec::new()),
                ("d".to_owned(), b"last\n".to_vec()),
            ]
        );
        let mut want = raw.to_vec();
        want.push(b'\n');
        assert_eq!(archive.format(), want);
    }

    #[test]
    fn bytes_that_are_not_text_survive() {
        let mut raw = b"frame f\n-- todo.txt --\ncaf".to_vec();
        raw.extend_from_slice(&[0xe9, 0xff, b'\n']);
        let archive = Archive::parse(&raw).unwrap();
        assert_eq!(archive.comment, "frame f\n");
        assert_eq!(archive.files[0].1, [b'c', b'a', b'f', 0xe9, 0xff, b'\n']);
        assert_eq!(archive.format(), raw);
    }

    #[test]
    fn a_comment_that_is_not_text_and_a_name_twice_are_refused() {
        assert!(Archive::parse(b"exec \xff\n").is_err());
        let twice = Archive::parse(b"x\n-- a --\n1\n-- b --\n-- a --\n2\n");
        assert_eq!(twice, Err("script: section \"a\" twice".to_owned()));
    }

    #[test]
    fn marker_needs_both_dashes() {
        assert_eq!(marker("-- x --\n"), Some("x"));
        assert_eq!(marker("-- x\n"), None);
        assert_eq!(marker("--  --\n"), None);
    }
}

use std::{io, process::Command};

use super::quote::{quote, shell_words};
use crate::visible::is_raw;

/// Text, quoted.
const ROWS: &[(&str, &str)] = &[
    ("plain", "\"plain\""),
    ("a b", "\"a b\""),
    ("a\"b\\c", "\"a\\\"b\\\\c\""),
    ("\u{7}\u{8}\u{c}\n\r\t\u{b}", "\"\\a\\b\\f\\n\\r\\t\\v\""),
    ("\u{1}\u{7f}", "\"\\x01\\x7f\""),
    ("\u{80}\u{9f}", "\"\\u0080\\u009f\""),
    ("é日本😀", "\"é日本😀\""),
    // No-break space and other separators.
    (
        "\u{a0}\u{2003}\u{3000}\u{2028}",
        "\"\\u00a0\\u2003\\u3000\\u2028\"",
    ),
    // Soft hyphen, zero-width space and joiner, marks, BOM, bidi controls.
    ("\u{ad}", "\"\\u00ad\""),
    ("\u{200b}\u{200d}\u{200e}", "\"\\u200b\\u200d\\u200e\""),
    ("\u{feff}\u{2066}\u{202e}", "\"\\ufeff\\u2066\\u202e\""),
    // Private use: the three planes.
    ("\u{e000}\u{f8ff}", "\"\\ue000\\uf8ff\""),
    ("\u{f0000}\u{10fffd}", "\"\\U000f0000\\U0010fffd\""),
    // Unassigned and noncharacters.
    ("\u{378}\u{fdd0}\u{ffff}", "\"\\u0378\\ufdd0\\uffff\""),
    ("\u{e0000}\u{10ffff}", "\"\\U000e0000\\U0010ffff\""),
    // Tag characters.
    ("\u{e0001}", "\"\\U000e0001\""),
    // Printable neighbours of the escaped ones.
    ("\u{a1}\u{ac}\u{ae}", "\"¡¬®\""),
];

#[test]
fn quotes_as_a_quoted_string_does() {
    for &(text, want) in ROWS {
        assert_eq!(quote(text), want, "{text:?}");
    }
}

#[test]
fn the_table_is_sorted_and_apart() {
    use super::quote_table::NOT_PRINTABLE;
    for pair in NOT_PRINTABLE.windows(2) {
        let [(_, last), (first, _)] = pair else {
            continue;
        };
        assert!(last + 1 < *first, "{last:x} {first:x}");
    }
    assert!(NOT_PRINTABLE.iter().all(|(first, last)| first <= last));
}

#[test]
fn invalid_bytes_are_escaped_one_at_a_time() {
    let rows: &[(&[u8], &str)] = &[
        (b"Caf\xe9 x", "\"Caf\\xe9 x\""),
        (b"\xe2\x82", "\"\\xe2\\x82\""),
        (b"\xff\xfe\"", "\"\\xff\\xfe\\\"\""),
    ];
    for &(bytes, want) in rows {
        assert_eq!(quote(bytes), want, "{bytes:?}");
    }
}

/// Words, and each in a command printed on a terminal.
const WORDS: &[(&str, &str)] = &[
    ("my/a-b_c.txt", "my/a-b_c.txt"),
    ("-x", "-x"),
    ("100%", "100%"),
    ("%self", "'%self'"),
    ("a%self", "a%self"),
    ("", "''"),
    ("a b", "'a b'"),
    ("it's", r"'it'\''s'"),
    ("say \"so\"", "'say \"so\"'"),
    (r"a\b", r"'a'\\'b'"),
    (r"a\\'", r"'a'\\''\\''\'''"),
    (r"a\", r"'a'\\''"),
    ("!hi!", "'!hi!'"),
    ("$HOME `id`", "'$HOME `id`'"),
    ("~a*?[b]{c,d}#;&|<>()", "'~a*?[b]{c,d}#;&|<>()'"),
    ("caf\u{e9}\u{fffd}", "'caf\u{e9}\u{fffd}'"),
    // raw
    ("a\tlist.txt", r#""$(printf 'a\011list.txt')""#),
    ("\t11", r#""$(printf '\01111')""#),
    ("a\nb", r#""$(printf 'a\012b')""#),
    ("a\u{202e}b", r#""$(printf 'a\342\200\256b')""#),
    ("\u{1b}[31m\u{85}", r#""$(printf '\033[31m\302\205')""#),
    ("-\t-", r#""$(printf '\055\011-')""#),
    (
        r"%s\n'!\0	\",
        r#""$(printf '\045s\134n\047\041\1340\011\134')""#,
    ),
    ("$HOME `id` \")(\t", r#""$(printf '$HOME `id` ")(\011')""#),
    ("caf\u{e9}\t", "\"$(printf 'caf\u{e9}\\011')\""),
];

/// The shells a printed command is read back in, those installed.
const SHELLS: &[&[&str]] = &[
    &["sh"],
    &["bash", "--norc"],
    &["zsh", "-f"],
    &["fish", "--no-config"],
];

/// The words `shell` reads from `line`, a NUL after each; `None` when a
/// shell other than `sh` is not installed.
fn read_back(shell: &[&str], line: &str) -> Option<String> {
    let script = format!("printf '%s\\0' {line}");
    let mut call = Command::new(shell[0]);
    match call.args(&shell[1..]).args(["-c", &script]).output() {
        Err(e) if e.kind() == io::ErrorKind::NotFound && shell != ["sh"] => {
            None
        }
        ran => Some(String::from_utf8(ran.unwrap().stdout).unwrap()),
    }
}

#[test]
fn a_shell_reads_a_printed_word_back() {
    // longer than what is written at a time, a character across its end,
    // and nothing but quotes for longer than that
    let [a, b, q] =
        [("a", 127), ("b", 300), ("'", 300)].map(|(s, n)| s.repeat(n));
    let r = r"'\''".repeat(300);
    let long = (
        format!(r"{a}é{b}'x\{a}{q}é"),
        format!(r"'{a}é{b}'\''x'\\'{a}{r}é'"),
    );
    let rows = WORDS.iter().map(|w| (w.0.into(), w.1.into()));
    let (words, want): (Vec<String>, Vec<String>) = rows.chain([long]).unzip();
    let newline = ["a\n".to_owned()];
    let printed = shell_words(&words, false).unwrap();
    assert_eq!(printed, want.join(" ") + " ");
    assert!(!printed.contains(is_raw));
    // a command substitution would drop it; JSON holds it as it is
    assert_eq!(shell_words(&newline, false), None);
    let all = [&words[..], &newline].concat();
    let json = shell_words(&all, true).unwrap();
    for (words, line) in [(&words, printed), (&all, json)] {
        let want: String = words.iter().map(|w| w.clone() + "\0").collect();
        for shell in SHELLS {
            if let Some(got) = read_back(shell, &line) {
                assert_eq!(got, want, "{shell:?}: {line}");
            }
        }
    }
}

use std::borrow::Cow;

use super::{is_raw, visible, visible_bytes};

/// Text, and what `visible` and `visible_bytes` make of it.
const ROWS: [(&str, &str); 15] = [
    ("plain", "plain"),
    ("a\u{0}b", "a\u{2400}b"),
    ("\u{1b}[31m", "\u{241b}[31m"),
    ("\u{7}", "\u{2407}"),
    ("\u{7f}", "\u{2421}"),
    ("\u{80}\u{9b}\u{9f}", "\u{fffd}\u{fffd}\u{fffd}"),
    ("a\tb", "a\u{2409}b"),
    ("a\nb", "a\u{240a}b"),
    ("a\r\n", "a\u{240d}\u{240a}"),
    ("買\u{1}", "買\u{2401}"),
    ("e\u{301}", "e\u{301}"),
    ("a\u{2028}\u{202e}b", "a\u{fffd}\u{fffd}b"),
    (
        "\u{2027}\u{202f}\u{2065}\u{206a}",
        "\u{2027}\u{202f}\u{2065}\u{206a}",
    ),
    ("\u{a0}\u{a1}\u{c2}", "\u{a0}\u{a1}\u{c2}"),
    // the raw one after others that start as it does
    ("£“£\u{2028}", "£“£\u{fffd}"),
];

#[test]
fn a_control_character_becomes_a_picture() {
    for (text, want) in ROWS {
        assert_eq!(visible(Cow::Borrowed(text)), want, "{text:?}");
    }
    assert!(matches!(visible("plain".into()), Cow::Borrowed(_)));
}

#[test]
fn bytes_draw_their_line_breaks_and_their_invalid_bytes() {
    for (text, want) in ROWS {
        let got = visible_bytes(text.as_bytes());
        assert_eq!(got, want.as_bytes(), "{text:?}");
    }
    assert!(matches!(visible_bytes(b"plain"), Cow::Borrowed(_)));
    assert!(matches!(visible_bytes("é買".as_bytes()), Cow::Borrowed(_)));
    // a cut character is one picture for each of its bytes
    let got = visible_bytes(b"caf\xe9\x1b\x9b\xff\n\xe2\x80");
    assert_eq!(
        got,
        "caf\u{fffd}\u{241b}\u{fffd}\u{fffd}\u{240a}\u{fffd}\u{fffd}"
            .as_bytes()
    );
}

#[test]
fn a_raw_character_is_found_at_any_place_of_a_line() {
    // lines short of eight bytes, of eight and of more, in ASCII and not
    for (before, first) in (0..40).flat_map(|n| [(n, ""), (n, "é")]) {
        for after in [0, 1, 7, 8, 60] {
            let line = |c: &str| {
                let (before, after) = ("a".repeat(before), "a".repeat(after));
                format!("{first}{before}{c}{after}")
            };
            for c in ["\0", "\u{1f}", "\u{7f}", "\u{80}", "\u{2028}"] {
                let line = line(c);
                let got = visible_bytes(line.as_bytes());
                assert!(matches!(got, Cow::Owned(_)), "{line:?}");
                assert!(
                    !str::from_utf8(&got).unwrap().contains(c),
                    "{line:?}"
                );
            }
            for c in [" ", "~", "£", "“"] {
                let line = line(c);
                let got = visible_bytes(line.as_bytes());
                assert!(matches!(got, Cow::Borrowed(_)), "{line:?}");
            }
        }
    }
}

#[test]
fn every_raw_character_is_found_and_no_other() {
    for c in '\0'..='\u{ffff}' {
        // short of eight bytes, and more
        for text in [format!("{c}"), format!("ab{c}"), format!("買買{c}買")]
        {
            let drawn = visible_bytes(text.as_bytes());
            assert_eq!(matches!(drawn, Cow::Owned(_)), is_raw(c), "{text:?}");
            assert_eq!(*drawn, *visible((&*text).into()).as_bytes());
        }
    }
}

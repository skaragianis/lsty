use lsty_core::theme::Slot;

use super::{spaced, wrap_words};
use crate::{
    model::Model,
    test_util::{plain, workdir_model},
    text::Span,
};

/// Name, the words, the width and the lines.
type Wrap = (
    &'static str,
    &'static [&'static str],
    usize,
    &'static [&'static str],
);

const WRAPS: &[Wrap] = &[
    ("words join on a line", &["ab", "cd"], 8, &["ab cd"]),
    ("a line may fill the width", &["ab", "cd"], 5, &["ab cd"]),
    (
        "the break space is dropped",
        &["ab", "cd"],
        4,
        &["ab", "cd"],
    ),
    (
        "a word as wide as the line",
        &["abcd", "ef"],
        4,
        &["abcd", "ef"],
    ),
    (
        "a long word is cut",
        &["abcdefghij"],
        4,
        &["abcd", "efgh", "ij"],
    ),
    (
        "the cut rest takes a word",
        &["abcde", "f"],
        4,
        &["abcd", "e f"],
    ),
    (
        "wide clusters are not split",
        &["日本語"],
        4,
        &["日本", "語"],
    ),
    (
        "a wide cluster in one cell",
        &["日", "本"],
        1,
        &["日", "本"],
    ),
    (
        "a wide cluster in no cells",
        &["日", "本"],
        0,
        &["日", "本"],
    ),
    // each cluster counts alone as it does in its word
    ("flags", &["🇧🇪🇳🇱🇩🇪"], 4, &["🇧🇪🇳🇱", "🇩🇪"]),
    (
        "joined emoji",
        &["👩\u{200d}💻👩\u{200d}💻👩\u{200d}💻"],
        4,
        &["👩\u{200d}💻👩\u{200d}💻", "👩\u{200d}💻"],
    ),
    (
        "joined Hangul letters",
        &["\u{1100}\u{1161}\u{11a8}\u{1100}\u{1161}\u{11a8}가"],
        4,
        &["\u{1100}\u{1161}\u{11a8}\u{1100}\u{1161}\u{11a8}", "가"],
    ),
    (
        "a mark after a separator",
        &["a\u{2028}\u{301}bc"],
        3,
        &["a\u{fffd}\u{301}b", "c"],
    ),
    ("no words", &[], 4, &[]),
];

#[test]
fn words_break_into_lines_of_the_width() {
    for (name, words, w, want) in WRAPS {
        let words: Vec<_> =
            words.iter().map(|w| Span::new(*w, None)).collect();
        let lines: Vec<String> = wrap_words(&spaced(words), |_| *w)
            .iter()
            .map(|line| line.iter().map(|s| s.text.as_ref()).collect())
            .collect();
        assert_eq!(&lines, want, "{name}");
    }
}

#[test]
fn a_word_cut_over_lines_keeps_its_slot() {
    let words = vec![
        Span::new("abcdef", Some(Slot::Muted)),
        Span::new("g", Some(Slot::Text)),
    ];
    let lines = wrap_words(&spaced(words), |_| 4);
    let got: Vec<Vec<_>> = lines
        .iter()
        .map(|l| l.iter().map(|s| (s.text.as_ref(), s.slot)).collect())
        .collect();
    let (m, t) = (Some(Slot::Muted), Some(Slot::Text));
    assert_eq!(
        got,
        [vec![("abcd", m)], vec![("ef", m), (" ", t), ("g", t)]]
    );
}

#[test]
fn the_title_names_the_id_only_when_it_fits_whole() {
    let todo = "A id:65f9\nB\n";
    let (_dir, m) = workdir_model(todo, plain());
    let title = |m: &Model, w| {
        let spans = m.title_spans(w);
        let text: String = spans.iter().map(|s| s.text.as_ref()).collect();
        let id = spans.iter().find(|s| s.slot == Some(Slot::Id));
        (text, id.map(|s| s.text.to_string()))
    };
    let plain_title = "[2]─Detail";
    let named = ("[2]─Detail \"id:65f9\"".into(), Some("id:65f9".into()));
    assert_eq!(title(&m, 22), named);
    assert_eq!(title(&m, 21).0, plain_title);
}

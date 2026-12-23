use std::{
    io, iter,
    ops::Range,
    time::{Duration, Instant},
};

use lsty_core::{
    errs::lossy,
    keys::{Action, Mods, Named, Stroke},
    theme::Parts,
};
use lsty_scripttest::holds;

use super::{
    Field, Stop,
    fuzz::{field_property, tokens},
};
use crate::{
    exact::{raw_of, text_of},
    segments::{Segments, cleared, cluster_edges, line_field},
    text::{Span, width_of},
    wrap::Cell,
};

/// A flag, a skin tone and a family between two letters, then a letter
/// with an accent: 1, 2, 2, 5, 1 and 2 characters.
const CLUSTERS: &str = "a\u{1F1E7}\u{1F1EC}\u{1F44D}\u{1F3FD}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}be\u{301}";

/// An id that ends in a joiner, a space and an emoji.
const ZWJ: &str = "id:\u{1F469}\u{200D} \u{1F467}";

const E: &str = "(A) 2026-09-20 Call client +work id:c1 due:2026-10-01";

/// What a row of the editing table does to the field.
#[derive(Clone, Copy, Debug)]
enum Do {
    Backspace,
    Delete,
    Act(Action),
    Paste(&'static str),
    Type(char),
    /// A click at the position.
    Put(usize),
    /// A replacement of the places from the first up to the second.
    Splice(usize, usize, &'static str),
    /// One, then the other.
    Then(&'static Self, &'static Self),
}

/// Puts the cursor at the cluster edge at or before character `at`, or
/// the first place it may take after.
fn put(field: &mut Field, at: usize) {
    let text = field.text();
    let edges = cluster_edges(text).into_iter();
    let edge = edges
        .take_while(|&e| text[..e].chars().count() <= at)
        .last();
    field.place(field.byte_stop(edge.unwrap_or(0)));
}

fn apply(field: &mut Field, what: Do) {
    match what {
        Do::Backspace => field.typed(Stroke::named(Named::Bs)),
        Do::Delete => field.typed(Stroke::named(Named::Del)),
        Do::Act(action) => field.act(action),
        Do::Paste(text) => field.paste(text),
        Do::Type(c) => field.typed(Stroke::char(c)),
        Do::Put(at) => put(field, at),
        Do::Splice(from, to, with) => field.splice(Stop(from)..Stop(to), with),
        Do::Then(first, then) => {
            apply(field, *first);
            apply(field, *then);
        }
    }
}

/// Name, the line, where the cursor starts, what is done how many
/// times, the text after and where the cursor ends.
type Row = (
    &'static str,
    &'static str,
    usize,
    Do,
    usize,
    &'static str,
    usize,
);

const ROWS: &[Row] = &[
    (
        "a pasted break is a space, the line's own stays",
        "a\u{2028}b",
        3,
        Do::Paste("\u{2028}c"),
        1,
        "a\u{2028}b c",
        5,
    ),
    (
        "a press left of a break types there",
        "Call me\u{2028}id:abcd",
        0,
        Do::Then(&Do::Put(4), &Do::Type('Z')),
        1,
        "CallZ me\u{2028}id:abcd",
        5,
    ),
    (
        "after a break an id is a word like any other",
        "Call me\u{2028}id:abcd",
        0,
        Do::Then(&Do::Put(10), &Do::Type('Z')),
        1,
        "Call me\u{2028}idZ:abcd",
        11,
    ),
    (
        "a paste leaves out what cannot be typed",
        "x",
        1,
        Do::Paste("\u{10ffe9}\u{7}y"),
        1,
        "xy",
        2,
    ),
    (
        "backspace reaches the priority and the date",
        E,
        15,
        Do::Backspace,
        20,
        "Call client +work id:c1 due:2026-10-01",
        0,
    ),
    (
        "delete the priority field",
        E,
        0,
        Do::Delete,
        4,
        "2026-09-20 Call client +work id:c1 due:2026-10-01",
        0,
    ),
    (
        "delete reaches into the date",
        E,
        0,
        Do::Delete,
        9,
        "09-20 Call client +work id:c1 due:2026-10-01",
        0,
    ),
    (
        "delete to the start of the text after the id",
        E,
        53,
        Do::Act(Action::DeleteToStart),
        1,
        "(A) 2026-09-20 Call client +work id:c1",
        38,
    ),
    (
        "delete word back stops at the id",
        E,
        38,
        Do::Act(Action::DeleteWordBack),
        3,
        E,
        38,
    ),
    (
        "right jumps over the id",
        E,
        33,
        Do::Act(Action::CursorRight),
        1,
        E,
        38,
    ),
    (
        "left jumps over the id",
        E,
        38,
        Do::Act(Action::CursorLeft),
        1,
        E,
        33,
    ),
    (
        "backspace after the id keeps it",
        E,
        38,
        Do::Backspace,
        1,
        E,
        38,
    ),
    ("delete before the id keeps it", E, 33, Do::Delete, 1, E, 33),
    // The emoji after the space would join the one that ends the id.
    ("<BS> keeps a ZWJ id", ZWJ, 6, Do::Backspace, 1, ZWJ, 5),
    ("<Del> keeps a ZWJ id", ZWJ, 5, Do::Delete, 1, ZWJ, 5),
    (
        "the done mark can't be reached",
        "x 2026-09-28 Fix",
        13,
        Do::Act(Action::CursorLeft),
        20,
        "x 2026-09-28 Fix",
        2,
    ),
    (
        "a replacement before the floor starts at it",
        "x \u{301}foo",
        0,
        Do::Splice(0, 0, "a"),
        1,
        "x \u{301}afoo",
        4,
    ),
    (
        "home goes to the first place",
        "x 2026-09-28 Fix",
        16,
        Do::Act(Action::LineStart),
        1,
        "x 2026-09-28 Fix",
        2,
    ),
    (
        "text typed before an id moves it on",
        "id:a Buy",
        0,
        Do::Paste("hi"),
        1,
        "hi id:a Buy",
        2,
    ),
    (
        "a paste ending in a gap before an id adds no second one",
        "a id:1",
        2,
        Do::Paste("b\t"),
        1,
        "a b id:1",
        4,
    ),
    (
        "a space typed against the token after its gap adds none",
        "a b id:1",
        4,
        Do::Type(' '),
        1,
        "a b id:1",
        4,
    ),
    (
        "a paste of a word and a space before the gap of an id adds no gap",
        "a id:1",
        1,
        Do::Paste("b "),
        1,
        "ab id:1",
        3,
    ),
    (
        "a pasted space before the gap of an id steps over it",
        "a id:1",
        1,
        Do::Paste(" "),
        1,
        "a id:1",
        2,
    ),
    (
        "a pasted space against an id adds no gap",
        "a id:1",
        2,
        Do::Paste(" "),
        1,
        "a id:1",
        2,
    ),
    (
        "a space typed after the done mark of a task that starts with an id adds no gap",
        "x id:1",
        2,
        Do::Type(' '),
        1,
        "x id:1",
        2,
    ),
    (
        "backspace on a letter typed after the gap takes the gap it brought",
        "a id:1",
        2,
        Do::Then(&Do::Type('z'), &Do::Backspace),
        1,
        "a id:1",
        2,
    ),
    (
        "delete on a letter before the gap takes the gap with it",
        "a b c id:1",
        4,
        Do::Delete,
        1,
        "a b id:1",
        4,
    ),
    (
        "a word deleted back before the gap takes the gap with it",
        "a b c id:1",
        5,
        Do::Act(Action::DeleteWordBack),
        1,
        "a b id:1",
        4,
    ),
    (
        "delete on a letter before the gap keeps one after two loaded gaps",
        "a  b c id:1",
        5,
        Do::Delete,
        1,
        "a  b id:1",
        5,
    ),
    (
        "a word deleted forward from inside two gaps leaves one before an id",
        "a  b id:1",
        2,
        Do::Act(Action::DeleteWordForward),
        1,
        "a id:1",
        2,
    ),
    (
        "a word deleted back before two loaded gaps leaves them",
        "a b  id:1",
        3,
        Do::Act(Action::DeleteWordBack),
        1,
        "a  id:1",
        2,
    ),
    (
        "a space typed between two words still types",
        "a b id:1",
        1,
        Do::Type(' '),
        1,
        "a  b id:1",
        2,
    ),
    (
        "backspace after a space typed before the gap of an id steps back",
        "a b id:1",
        3,
        Do::Then(&Do::Type(' '), &Do::Backspace),
        1,
        "a b id:1",
        3,
    ),
    (
        "a letter after an id is set apart from it",
        "Buy id:c1",
        9,
        Do::Type('2'),
        1,
        "Buy id:c1 2",
        11,
    ),
    (
        "a letter before an id is set apart from it",
        "id:a Buy",
        0,
        Do::Type('x'),
        1,
        "x id:a Buy",
        1,
    ),
    (
        "a space next to an id is kept as typed",
        "Buy id:c1",
        9,
        Do::Type(' '),
        1,
        "Buy id:c1 ",
        10,
    ),
    (
        "backspace before an id keeps it apart and steps back over the gap",
        "Call id:c1",
        5,
        Do::Backspace,
        1,
        "Call id:c1",
        4,
    ),
    (
        "backspace keeps a tab before an id and steps back over it",
        "Call\tid:c1",
        5,
        Do::Backspace,
        1,
        "Call\tid:c1",
        4,
    ),
    (
        "delete keeps a tab before an id",
        "Call\tid:c1",
        4,
        Do::Delete,
        1,
        "Call\tid:c1",
        4,
    ),
    (
        "delete char keeps a tab before an id",
        "Call\tid:c1",
        4,
        Do::Act(Action::DeleteChar),
        1,
        "Call\tid:c1",
        4,
    ),
    (
        "a word deleted forward keeps the tab before an id",
        "Call\t\tid:c1",
        4,
        Do::Act(Action::DeleteWordForward),
        1,
        "Call\tid:c1",
        4,
    ),
    (
        "deleting to the end keeps the tab before an id",
        "Call xy\tid:c1",
        4,
        Do::Act(Action::DeleteToEnd),
        1,
        "Call\tid:c1",
        4,
    ),
    (
        "delete before an id keeps it apart from the text",
        "Buy x id:c1",
        5,
        Do::Delete,
        1,
        "Buy x id:c1",
        5,
    ),
    (
        "delete after an id keeps it apart from the text",
        "Buy id:c1 more",
        9,
        Do::Delete,
        1,
        "Buy id:c1 more",
        9,
    ),
    (
        "delete to start after an id keeps a space",
        "Buy id:c1 more",
        10,
        Do::Act(Action::DeleteToStart),
        1,
        "Buy id:c1 more",
        9,
    ),
    (
        "delete word back after an id keeps a space",
        "Buy id:c1 more",
        10,
        Do::Act(Action::DeleteWordBack),
        1,
        "Buy id:c1 more",
        9,
    ),
    (
        "right steps into a date",
        "x 2026-09-28 2026-09-20 Fix",
        2,
        Do::Act(Action::CursorRight),
        1,
        "x 2026-09-28 2026-09-20 Fix",
        3,
    ),
    (
        "left steps between two dates",
        "x 2026-09-28 2026-09-20 Fix",
        13,
        Do::Act(Action::CursorLeft),
        1,
        "x 2026-09-28 2026-09-20 Fix",
        12,
    ),
    (
        "backspace deletes the completion date, not the done mark",
        "x 2026-10-14 2026-10-01 Fix",
        13,
        Do::Backspace,
        20,
        "x 2026-10-01 Fix",
        2,
    ),
    (
        "backspace in a date changes it",
        "2026-10-01 Fix",
        10,
        Do::Backspace,
        2,
        "2026-10- Fix",
        8,
    ),
    (
        "a date typed over becomes text",
        "2026-10-01 Fix",
        10,
        Do::Type('x'),
        1,
        "2026-10-01x Fix",
        11,
    ),
    (
        "a date typed onto a line without one",
        "Fix",
        0,
        Do::Paste("2026-10-01 "),
        1,
        "2026-10-01 Fix",
        11,
    ),
    (
        "a paste turns breaks into spaces",
        "",
        0,
        Do::Paste("one\r\ntwo"),
        1,
        "one two",
        7,
    ),
    (
        "a paste turns the other line breaks into spaces",
        "",
        0,
        Do::Paste("a\u{85}b\u{2028}c\u{2029}d\u{c}e\u{1}f"),
        1,
        "a b c d ef",
        10,
    ),
    (
        "a typed line break is dropped",
        "",
        0,
        Do::Then(&Do::Type('\u{2028}'), &Do::Type('\u{2029}')),
        1,
        "",
        0,
    ),
    (
        "a paste turns a tab into a space",
        "",
        0,
        Do::Paste("a\tb"),
        1,
        "a b",
        3,
    ),
    (
        "wide characters step by one",
        "日本語",
        3,
        Do::Act(Action::CursorLeft),
        2,
        "日本語",
        1,
    ),
    (
        "right moves onto the end",
        "abc",
        2,
        Do::Act(Action::CursorRight),
        1,
        "abc",
        3,
    ),
    (
        "right stops at the end",
        "abc",
        3,
        Do::Act(Action::CursorRight),
        1,
        "abc",
        3,
    ),
    (
        "word back goes to the start of the word",
        E,
        26,
        Do::Act(Action::WordBack),
        1,
        E,
        20,
    ),
    (
        "word back moves over the id",
        E,
        39,
        Do::Act(Action::WordBack),
        1,
        E,
        33,
    ),
    (
        "word back stops at the done mark",
        "x 2026-09-28 Fix",
        16,
        Do::Act(Action::WordBack),
        3,
        "x 2026-09-28 Fix",
        2,
    ),
    (
        "word forward goes to the end of the next word",
        E,
        15,
        Do::Act(Action::WordForward),
        2,
        E,
        26,
    ),
    (
        "word forward moves over the id",
        E,
        32,
        Do::Act(Action::WordForward),
        1,
        E,
        38,
    ),
    (
        "word forward stops at the end",
        "abc",
        0,
        Do::Act(Action::WordForward),
        2,
        "abc",
        3,
    ),
    (
        "delete char deletes under the cursor",
        "abc",
        1,
        Do::Act(Action::DeleteChar),
        1,
        "ac",
        1,
    ),
    (
        "delete char on an empty line changes nothing",
        "",
        0,
        Do::Act(Action::DeleteChar),
        1,
        "",
        0,
    ),
    (
        "delete char keeps the id",
        E,
        33,
        Do::Act(Action::DeleteChar),
        1,
        E,
        33,
    ),
    (
        "delete word after deletes to the end of the next word",
        E,
        19,
        Do::Act(Action::DeleteWordForward),
        1,
        "(A) 2026-09-20 Call +work id:c1 due:2026-10-01",
        19,
    ),
    (
        "delete word after stops at the id",
        E,
        27,
        Do::Act(Action::DeleteWordForward),
        3,
        "(A) 2026-09-20 Call client id:c1 due:2026-10-01",
        27,
    ),
    (
        "delete to end stops at the id",
        E,
        20,
        Do::Act(Action::DeleteToEnd),
        1,
        "(A) 2026-09-20 Call id:c1 due:2026-10-01",
        20,
    ),
    (
        "delete to end after the id",
        E,
        39,
        Do::Act(Action::DeleteToEnd),
        1,
        "(A) 2026-09-20 Call client +work id:c1 ",
        39,
    ),
    (
        "delete to end keeps the id apart from the text",
        "Call id:c1",
        2,
        Do::Act(Action::DeleteToEnd),
        1,
        "Ca id:c1",
        2,
    ),
    (
        "left steps over a family",
        CLUSTERS,
        10,
        Do::Act(Action::CursorLeft),
        1,
        CLUSTERS,
        5,
    ),
    (
        "left steps over a skin tone",
        CLUSTERS,
        5,
        Do::Act(Action::CursorLeft),
        1,
        CLUSTERS,
        3,
    ),
    (
        "left steps over a flag",
        CLUSTERS,
        3,
        Do::Act(Action::CursorLeft),
        1,
        CLUSTERS,
        1,
    ),
    (
        "right steps over a flag",
        CLUSTERS,
        1,
        Do::Act(Action::CursorRight),
        1,
        CLUSTERS,
        3,
    ),
    (
        "right steps over a family",
        CLUSTERS,
        5,
        Do::Act(Action::CursorRight),
        1,
        CLUSTERS,
        10,
    ),
    (
        "backspace takes a flag",
        CLUSTERS,
        3,
        Do::Backspace,
        1,
        "a\u{1F44D}\u{1F3FD}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}be\u{301}",
        1,
    ),
    (
        "delete takes a skin tone",
        CLUSTERS,
        3,
        Do::Delete,
        1,
        "a\u{1F1E7}\u{1F1EC}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}be\u{301}",
        3,
    ),
    (
        "backspace takes a family",
        CLUSTERS,
        10,
        Do::Backspace,
        1,
        "a\u{1F1E7}\u{1F1EC}\u{1F44D}\u{1F3FD}be\u{301}",
        5,
    ),
    (
        "a click inside a flag rests before it",
        CLUSTERS,
        0,
        Do::Put(2),
        1,
        CLUSTERS,
        1,
    ),
    (
        "backspace takes a letter and its accent",
        CLUSTERS,
        13,
        Do::Backspace,
        1,
        "a\u{1F1E7}\u{1F1EC}\u{1F44D}\u{1F3FD}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}b",
        11,
    ),
    (
        "a word motion does not rest between a space and its mark",
        "ab \u{301}cd",
        6,
        Do::Act(Action::WordBack),
        1,
        "ab \u{301}cd",
        2,
    ),
    (
        "a click inside a cluster after a lock rests after it",
        "x \u{301}foo",
        7,
        Do::Put(2),
        1,
        "x \u{301}foo",
        3,
    ),
    (
        "backspace takes a mark typed after a locked space",
        "x \u{301}foo",
        3,
        Do::Backspace,
        1,
        "x foo",
        2,
    ),
    (
        "home rests after the cluster that holds a locked space",
        "x \u{301}foo",
        7,
        Do::Act(Action::LineStart),
        1,
        "x \u{301}foo",
        3,
    ),
    (
        "a word back rests after it too",
        "x \u{301}foo",
        7,
        Do::Act(Action::WordBack),
        1,
        "x \u{301}foo",
        3,
    ),
    (
        "delete to the end from home keeps the cluster",
        "x \u{301}foo",
        7,
        Do::Then(&Do::Act(Action::LineStart), &Do::Act(Action::DeleteToEnd)),
        1,
        "x \u{301}",
        3,
    ),
    (
        "delete to the start takes the editable part",
        "x \u{301}foo",
        7,
        Do::Act(Action::DeleteToStart),
        1,
        "x ",
        2,
    ),
    (
        "a pasted flag goes in before the flag it meets",
        "\u{1F1FA}\u{1F1F8}",
        0,
        Do::Paste("\u{1F1E7}\u{1F1EC}"),
        1,
        "\u{1F1E7}\u{1F1EC}\u{1F1FA}\u{1F1F8}",
        2,
    ),
    (
        "a pasted joiner and emoji go in before the one they meet",
        "\u{1F468}\u{1F466}",
        1,
        Do::Paste("\u{200D}\u{1F469}"),
        1,
        "\u{1F468}\u{200D}\u{1F469}\u{1F466}",
        3,
    ),
    (
        "delete to the end after a click inside a locked cluster",
        "x \u{301}foo",
        7,
        Do::Then(&Do::Put(2), &Do::Act(Action::DeleteToEnd)),
        1,
        "x \u{301}",
        3,
    ),
    (
        "backspace takes the cluster a joiner made",
        "\u{1F468}\u{1F469}",
        1,
        Do::Then(&Do::Type('\u{200D}'), &Do::Backspace),
        1,
        "",
        0,
    ),
    (
        "a flag typed before a flag is drawn after the flag it made",
        "\u{1F1FA}\u{1F1F8}",
        0,
        Do::Type('\u{1F1E7}'),
        1,
        "\u{1F1E7}\u{1F1FA}\u{1F1F8}",
        2,
    ),
    (
        "a joiner typed between emoji leaves the cursor after the cluster",
        "\u{1F468}\u{1F469}",
        1,
        Do::Type('\u{200D}'),
        1,
        "\u{1F468}\u{200D}\u{1F469}",
        3,
    ),
    (
        "a key after a joiner goes in after the cluster it made",
        "\u{1F468}\u{1F469}",
        1,
        Do::Then(&Do::Type('\u{200D}'), &Do::Type('x')),
        1,
        "\u{1F468}\u{200D}\u{1F469}x",
        4,
    ),
    (
        "a paste after a joiner goes in after the cluster it made",
        "\u{1F468}\u{1F469}",
        1,
        Do::Then(&Do::Type('\u{200D}'), &Do::Paste("x")),
        1,
        "\u{1F468}\u{200D}\u{1F469}x",
        4,
    ),
    (
        "delete after a joiner changes nothing",
        "\u{1F468}\u{1F469}",
        1,
        Do::Then(&Do::Type('\u{200D}'), &Do::Delete),
        1,
        "\u{1F468}\u{200D}\u{1F469}",
        3,
    ),
    (
        "delete at the end changes nothing",
        "abc",
        3,
        Do::Delete,
        1,
        "abc",
        3,
    ),
];

// Every byte string is the text of a field and back.
#[test]
fn the_text_of_a_line_gives_its_bytes_back() {
    let pairs = (0..=u16::MAX).map(|n| n.to_be_bytes().to_vec());
    let more = [
        "a\u{10ff80}b\u{10ffff}\u{10ff7f}\u{2028}".as_bytes(),
        b"caf\xe9 \xf4\x8f\xbf",
        b"\xf4\x8f\xbf\xbf\xed\xa0\x80",
    ];
    for raw in pairs.chain(more.map(<[u8]>::to_vec)) {
        assert_eq!(raw_of(&text_of(&raw)), raw, "{}", raw.escape_ascii());
    }
    // Real characters that stand for bytes, the mark itself and bad bytes
    // beside them, whole and cut where the cursor can go.
    let pieces: [&[u8]; 7] = [
        b"a",
        b"\xa9",
        b"\xf4\x8f",
        "\u{10ffa9}".as_bytes(),
        "\u{10ffff}".as_bytes(),
        "\u{e01ef}".as_bytes(),
        b"\x07",
    ];
    let mut runs = vec![Vec::new()];
    for _ in 0..4 {
        runs = runs
            .iter()
            .flat_map(|run| pieces.map(|p| [run.as_slice(), p].concat()))
            .collect();
        for raw in &runs {
            let text = text_of(raw);
            for at in cluster_edges(&text) {
                let (head, tail) = text.split_at(at);
                let back = [raw_of(head), raw_of(tail)].concat();
                assert_eq!(&back, raw, "{} at {at}", raw.escape_ascii());
            }
        }
    }
}

#[test]
fn a_field_edits_around_its_read_only_parts() {
    for (name, raw, at, what, times, want, cursor) in ROWS {
        let mut field = line_field(raw, 0, true);
        put(&mut field, *at);
        for _ in 0..*times {
            apply(&mut field, *what);
        }
        assert_eq!(field.text(), *want, "{name}");
        assert_eq!(field.chars(field.cursor), *cursor, "{name}");
        let drawn = field.layout(99).cell(field.cursor).col;
        assert_eq!(field.cells(), drawn, "{name}");
    }
}

/// Name, the line and what is read-only, the floor and where the
/// description begins.
type Seg = (
    &'static str,
    &'static str,
    &'static [(usize, usize)],
    usize,
    usize,
);

const SEGMENTS: &[Seg] = &[
    ("open task", E, &[(33, 38)], 0, 15),
    ("done task", "x 2026-09-28 Fix", &[(0, 2)], 2, 13),
    (
        "done with two dates and a priority",
        "x (A) 2026-09-28 2026-09-20 Fix",
        &[(0, 2)],
        2,
        28,
    ),
    ("no stamps", "Buy milk", &[], 0, 0),
    ("id first", "id:a Buy", &[(0, 4)], 0, 0),
    ("only the first id", "Buy id:a id:b", &[(4, 8)], 0, 0),
    ("wide text before the id", "日本 id:a", &[(7, 11)], 0, 0),
];

#[test]
fn a_line_has_segments_that_cannot_be_changed() {
    for (name, raw, ro, floor, desc) in SEGMENTS {
        let want = Segments {
            ro: ro.iter().map(|&(a, b)| a..b).collect(),
            floor: *floor,
            desc: *desc,
        };
        assert_eq!(Segments::of(raw, true), want, "{name}");
    }
}

/// Name, the line, the line without its text and where that began.
type Cleared = (&'static str, &'static str, &'static str, usize);

const CLEARED: &[Cleared] = &[
    (
        "the text goes, the tags stay",
        E,
        "(A) 2026-09-20  +work id:c1 due:2026-10-01",
        15,
    ),
    ("text after a tag", "+a Call", "+a ", 3),
    ("text between tags", "+a Call +b", "+a  +b", 3),
    ("nothing but text", "Buy milk", "", 0),
    (
        "a split word stays whole",
        "Call +a@b +c soon",
        " +a@b +c",
        0,
    ),
    ("text between split names", "+a@b Call @c", "+a@b  @c", 5),
    (
        "a done task keeps its stamps",
        "x 2026-09-28 Fix +w",
        "x 2026-09-28  +w",
        13,
    ),
];

#[test]
fn clearing_a_line_keeps_what_is_not_text() {
    for (name, raw, want, at) in CLEARED {
        assert_eq!(cleared(raw), ((*want).to_owned(), *at), "{name}");
    }
}

/// Name, the text, the width of a row, the number of rows and the cell
/// after the last character.
type Wrap = (&'static str, &'static str, usize, usize, (usize, usize));

const WRAPS: &[Wrap] = &[
    ("fits", "abc", 10, 1, (0, 3)),
    ("empty", "", 10, 1, (0, 0)),
    ("wraps", "abcdefgh", 3, 3, (2, 2)),
    ("fills row", "abcdef", 3, 3, (2, 0)),
    ("wide characters count two cells", "日本語", 5, 2, (1, 2)),
    ("a word one short of the row stays", "ab cd", 6, 1, (0, 5)),
    ("a mark stays on its space", " \u{301}ab", 2, 3, (2, 0)),
    (
        "a word after a marked space wraps whole",
        "abcd \u{301}efgh",
        6,
        2,
        (1, 4),
    ),
    (
        "a word that fills the row moves down",
        "ab cdef",
        6,
        2,
        (1, 4),
    ),
    (
        "the break space ends the upper row",
        "abcde f",
        6,
        2,
        (1, 1),
    ),
    (
        "a space at the last cell opens a row",
        "abcde ",
        6,
        2,
        (1, 0),
    ),
    ("spaces that do not fit go on", "abcde   f", 6, 2, (1, 3)),
    (
        "a word longer than a row is cut",
        "ab cdefghij",
        6,
        3,
        (2, 2),
    ),
    (
        "a long word starts on a fresh row",
        "a bcdefghi",
        4,
        4,
        (3, 0),
    ),
    (
        "a wide character at the edge moves",
        "abc 日本",
        5,
        2,
        (1, 4),
    ),
    ("a combining mark stays", "abcd\u{301}", 5, 1, (0, 4)),
    (
        "a cluster takes the cells it is drawn in",
        "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{1F44D}\u{1F3FD}\u{1F1EB}\u{1F1F7}b",
        20,
        1,
        (0, 8),
    ),
    (
        "a space after a word as wide as the row starts the next",
        "abcdef gh",
        6,
        2,
        (1, 3),
    ),
    (
        "a mark after the last cell stays with its word",
        "abcde\u{301}",
        5,
        2,
        (1, 0),
    ),
    (
        "a mark alone after a space moves down",
        "abcd \u{301}",
        5,
        2,
        (1, 0),
    ),
    (
        "a zero-width space after a full row moves",
        "abc\u{200b}",
        3,
        2,
        (1, 0),
    ),
    (
        "a zero-width joiner after a tab moves",
        "ab\t\u{200d}",
        3,
        2,
        (1, 0),
    ),
    ("one cell", "a b", 1, 4, (3, 0)),
    ("two cells", "ab c", 2, 3, (2, 1)),
    ("no cells", "a b", 0, 4, (3, 0)),
];

#[test]
fn a_field_wraps_at_the_width_of_its_rows() {
    for (name, text, width, rows, (row, col)) in WRAPS {
        let field = Field::new(text);
        let layout = field.layout(*width);
        let end = layout.cell(field.end());
        assert_eq!(layout.rows, *rows, "{name}");
        assert_eq!(
            end,
            Cell {
                row: *row,
                col: *col
            },
            "{name}"
        );
        let inside = layout.at.iter().all(|c| c.col < (*width).max(1));
        assert!(inside, "{name}: a cell is drawn past the width");
    }
}

/// Name, the text, the cursor, the moves (true for up) and where the
/// cursor ends.
type Vertical = (&'static str, &'static str, usize, &'static [bool], usize);

const VERTICAL: &[Vertical] = &[
    ("up keeps the column", "abcdefghij", 9, &[true], 5),
    (
        "up on the first row does nothing",
        "abcdefghij",
        2,
        &[true],
        2,
    ),
    (
        "down on the last row does nothing",
        "abcdefghij",
        9,
        &[false],
        9,
    ),
    (
        "up does not land inside a flag",
        "\u{1F1E7}\u{1F1EC}cdefghij",
        12,
        &[true],
        2,
    ),
    (
        "the column is kept over a short row",
        "abcdefghi",
        9,
        &[true, true, false, false],
        9,
    ),
];

#[test]
fn the_cursor_moves_between_wrapped_rows() {
    for (name, text, cursor, moves, want) in VERTICAL {
        let mut field = Field::locked(text, &[], 0, *cursor);
        for up in *moves {
            field.vertical(4, *up);
        }
        assert_eq!(field.chars(field.cursor), *want, "{name}");
    }
}

#[test]
fn the_cursor_moves_between_rows_broken_at_spaces() {
    // Rows of 8: "one two " / "three " / "fourfive" / "six".
    let mut field = Field::locked("one two three fourfivesix", &[], 0, 25);
    field.vertical(8, true);
    assert_eq!(field.layout(8).cell(field.cursor).row, 2);
    field.vertical(8, true);
    assert_eq!(field.chars(field.cursor), 11);
    field.vertical(8, true);
    assert_eq!(field.chars(field.cursor), 3);
    field.vertical(8, false);
    assert_eq!(field.chars(field.cursor), 8 + 3);
}

#[test]
fn the_cursor_passes_a_token_over_many_rows_at_once() {
    // A token of 60000 cells at width 1 is 60000 rows with no place; a
    // scan of every place for each of them takes tens of seconds.
    let text = format!("{}{}b", "a".repeat(5000), "T".repeat(60000));
    let mut field = Field::locked(&text, &one(5000, 65000), 0, 65000);
    let start = Instant::now();
    field.vertical(1, true);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(field.chars(field.cursor), 5000);
}

#[test]
fn a_cursor_past_the_text_stops_at_its_end() {
    let field = Field::locked("ab", &[], 0, 99);
    assert_eq!(field.cursor(), field.end());
}

#[test]
fn a_splice_forgets_the_column() {
    let mut field = Field::locked("abcdefghij", &[], 0, 9);
    field.vertical(4, true);
    field.splice(field.cursor..field.cursor, "x");
    field.vertical(4, true);
    assert_eq!(field.chars(field.cursor), 2);
}

#[test]
fn only_text_and_the_editing_keys_are_typed() {
    let mut field = Field::new("");
    let ctrl = Mods::NONE.with(Mods::CTRL);
    for stroke in [
        Stroke::char('a'),
        Stroke::char('b'),
        Stroke::named(Named::Bs),
        Stroke::named(Named::Tab),
        Stroke::char('c').with_mods(ctrl),
        Stroke::char('h').with_mods(Mods::NONE.with(Mods::ALT)),
        Stroke::char('d'),
    ] {
        field.typed(stroke);
    }
    assert_eq!(field.text(), "ad");
    field.typed(Stroke::char('h').with_mods(ctrl));
    assert_eq!(field.text(), "a");
    // No line separator, and no character that stands for a byte; the one
    // just before those is a character like any other.
    let refused = ['\u{2028}', '\u{2029}', '\u{10ff80}', '\u{10ffff}'];
    // Nor the mark `text_of` puts after such a character.
    for c in refused.into_iter().chain(['\u{e01ef}']) {
        field.typed(Stroke::char(c));
    }
    field.typed(Stroke::char('\u{10ff7f}'));
    assert_eq!(field.text(), "a\u{10ff7f}");
}

/// One locked range, from `from` up to, not including, `to`.
fn one(from: usize, to: usize) -> Vec<Range<usize>> {
    iter::once(from..to).collect()
}

#[test]
fn a_backspace_next_to_a_token_keeps_its_place() {
    let mut field = Field::locked("xtok", &one(1, 4), 0, 1);
    field.typed(Stroke::named(Named::Bs));
    assert_eq!(field.text(), "tok");
    assert_eq!(field.chars(field.cursor), 0);
    // A lock that ends inside a character reaches its edge.
    let mut field = Field::locked("\u{e9}a", &one(0, 1), 0, 3);
    field.typed(Stroke::char('z'));
    assert_eq!(field.text(), "\u{e9}az");
    assert_eq!(tokens(&field), one(0, 2));
    // An edit that would run text into the mark a lock starts with, or
    // one lock into the next, is refused.
    let text = "a\u{200b}\u{301}";
    let mut field = Field::locked(text, &one(4, 6), 0, 4);
    field.typed(Stroke::named(Named::Bs));
    assert_eq!((field.text(), tokens(&field)), (text, one(4, 6)));
    let text = "A\u{200b}\u{301}";
    let mut field = Field::locked(text, &[0..1, 4..6], 0, 4);
    field.typed(Stroke::named(Named::Bs));
    assert_eq!((field.text(), tokens(&field)), (text, vec![0..1, 4..6]));
    // An empty range locks nothing: both Backspaces cut.
    let mut field = Field::locked("a\u{301}", &one(1, 1), 0, 3);
    field.typed(Stroke::named(Named::Bs));
    field.typed(Stroke::named(Named::Bs));
    assert_eq!(field.text(), "");
    // Ranges out of order and overlapping are one token.
    let mut field = Field::locked("abcdef", &[2..6, 0..4], 0, 4);
    assert_eq!(tokens(&field), one(0, 6));
    field.typed(Stroke::char('X'));
    assert_eq!(field.text(), "abcdef X");
}

#[test]
fn a_backspace_before_spaces_stays_where_it_cut() {
    let mut field = Field::locked("a   tok", &one(4, 7), 0, 3);
    field.typed(Stroke::named(Named::Bs));
    assert_eq!(field.text(), "a  tok");
    assert_eq!(field.chars(field.cursor), 2);
}

#[test]
fn a_word_is_not_deleted_back_over_a_token() {
    let mut field = Field::locked("ab cd", &one(0, 3), 0, 3);
    field.act(Action::DeleteWordBack);
    assert_eq!(field.text(), "ab cd");
    assert_eq!(field.chars(field.cursor), 3);
}

#[test]
fn replacing_a_word_moves_the_read_only_part() {
    let mut field = Field::locked("A +w id:c1", &one(5, 10), 0, 0);
    field.splice(field.byte_stop(2)..field.byte_stop(4), "+work");
    assert_eq!(field.text(), "A +work id:c1");
    assert_eq!(tokens(&field), one(8, 13));
    // Two tokens never touch: what is between them going leaves a gap.
    let mut field = Field::locked("id:1 gap id:2", &[0..4, 9..13], 0, 5);
    field.splice(field.byte_stop(4)..field.byte_stop(9), "");
    assert_eq!(field.text(), "id:1 id:2");
}

/// The bytes of a line that `text_of` changes, and the cells they take.
const MARKED: &[(&[u8], usize)] = &[
    (b"a\xe9b", 3),
    ("a\u{10ffa9}b".as_bytes(), 3),
    ("a\u{e01ef}b".as_bytes(), 2),
    ("a\u{e01ef}\u{e01ef}b".as_bytes(), 2),
    ("\u{2764}\u{e01ef}\u{fe0f}abc".as_bytes(), 4),
    ("\u{2764}\u{fe0f}\u{e01ef}a".as_bytes(), 3),
    (b"\xe9\xf3\xa0\x87\xafa", 2),
    (b"\xf3\xa0\x87\xaf\xe9a", 2),
    ("\u{10ffa9}\u{e01ef}a".as_bytes(), 2),
    ("\u{6f22}\u{e01ef}a".as_bytes(), 3),
    ("\u{1f468}\u{e01ef}\u{200d}\u{1f469}a".as_bytes(), 5),
    // the mark after the joiner parts the two
    ("\u{1f468}\u{200d}\u{e01ef}\u{1f469}a".as_bytes(), 5),
];

#[test]
fn a_row_is_drawn_in_one_span_for_each_run_of_one_style() {
    use lsty_core::{
        dates::Date,
        theme::{Slot, Today},
    };
    let field = Field::locked("A +w id:c1 B", &one(5, 10), 0, 0);
    let rows = field.lines(40, Parts::default());
    assert_eq!(rows.len(), 1);
    let spans: Vec<_> =
        rows[0].iter().map(|s| (s.text.as_ref(), s.slot)).collect();
    let (text, muted) = (Some(Slot::Text), Some(Slot::Muted));
    let project = Some(Slot::Project);
    // A character that cannot be typed is drawn as one cell, as wide as it
    // is counted. A mark with no pair, as the prompt's history can hold, is
    // drawn.
    let held = "a\u{2028}b\u{2029}\u{10ff80}\u{10ffff}\u{85}\u{7}\u{e01ef}c";
    let pictured = Field::new(held);
    let row = pictured.lines(40, Parts::default()).remove(0);
    let shown: String = row.iter().map(|s| s.text.as_ref()).collect();
    assert_eq!(
        shown,
        "a\u{fffd}b\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{2407}\u{e01ef}c"
    );
    let col = pictured.layout(40).cell(pictured.cursor()).col;
    assert_eq!((pictured.cells(), col, width_of(&shown)), (9, 9, 9));
    // The bytes of a line are drawn as a row of the list draws them, and
    // the cells counted are those of what is drawn.
    for (raw, cells) in MARKED {
        let marked = Field::new(&text_of(raw));
        let row = marked.lines(40, Parts::default()).remove(0);
        let shown: String = row.iter().map(|s| s.text.as_ref()).collect();
        let listed = Span::new(lossy(raw), None).text;
        let got = (shown.as_str(), marked.cells(), width_of(&shown));
        assert_eq!(got, (&*listed, *cells, *cells), "{}", raw.escape_ascii());
    }
    let want = [
        ("A ", text),
        ("+w", project),
        (" ", text),
        ("id:c1", muted),
        (" B", text),
    ];
    assert_eq!(spans, want);
    let marked = line_field("x \u{301}y", 0, true).lines(9, Parts::default());
    assert_eq!(marked[0][0].text, "x \u{301}", "a cluster is one span");
    // a done task shows no overdue date
    let date = Date::parse("2026-01-01").expect("date");
    let parts = Parts {
        today: Some(Today { date, soon: 3 }),
        ..Parts::default()
    };
    for (text, want) in [
        ("A due:2020-01-01", Slot::DueOverdue),
        ("x 2025-12-31 A due:2020-01-01", Slot::Text),
    ] {
        let rows = Field::locked(text, &[], 0, 0).lines(60, parts);
        let due = rows[0].iter().find(|s| s.text.contains("due:"));
        assert_eq!(due.and_then(|s| s.slot), Some(want), "{text}");
    }
}

/// Edits, clicks, row moves and completions over text heavy with
/// clusters, each step against the rules of a field, over the seeds of
/// the fuzz target.
#[test]
fn every_step_of_a_seed_keeps_the_rules_of_a_field() -> io::Result<()> {
    holds("field_ops", 24, field_property)
}

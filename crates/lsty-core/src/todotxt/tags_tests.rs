use std::borrow::Cow;

use jiff::Timestamp;

use super::{Line, Priority, RecUnit};

fn texts(toks: &[super::TokenView<'_>]) -> Vec<String> {
    toks.iter()
        .map(|t| String::from_utf8_lossy(t.text).into_owned())
        .collect()
}

fn strs<'a>(parts: &[&'a [u8]]) -> Vec<&'a str> {
    parts
        .iter()
        .map(|b| std::str::from_utf8(b).unwrap())
        .collect()
}

/// Name, line, `id`, `dep:` values, extra tokens.
type IdRow = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static [&'static str],
    &'static [&'static str],
);
fn pri(letter: u8) -> Option<Priority> {
    Priority::new(letter)
}

struct Row {
    name: &'static str,
    raw: &'static str,
    due: Option<&'static str>,
    threshold: Option<&'static str>,
    extra: &'static [&'static str],
    invalid: &'static [&'static str],
}

const fn row(name: &'static str, raw: &'static str) -> Row {
    Row {
        name,
        raw,
        due: None,
        threshold: None,
        extra: &[],
        invalid: &[],
    }
}

#[test]
fn due_and_threshold() {
    let rows = [
        Row {
            due: Some("2026-09-29"),
            threshold: Some("2026-09-27"),
            ..row("due and threshold", "Call due:2026-09-29 t:2026-09-27")
        },
        Row {
            invalid: &["due:2026-02-30"],
            ..row("impossible date", "Call due:2026-02-30")
        },
        Row {
            invalid: &["due:soon"],
            ..row("word value", "Call due:soon")
        },
        Row {
            invalid: &["due:2026-9-1"],
            ..row("unpadded date", "Call due:2026-9-1")
        },
        Row {
            due: Some("2026-10-01"),
            extra: &["due:2026-11-01"],
            ..row("first due counts", "Call due:2026-10-01 due:2026-11-01")
        },
        Row {
            extra: &["due:2026-10-01"],
            invalid: &["due:soon"],
            ..row("bad first due counts", "Call due:soon due:2026-10-01")
        },
        row("key is case sensitive", "Call Due:2026-10-01"),
        Row {
            threshold: Some("2024-02-29"),
            ..row("leap day", "Call t:2024-02-29")
        },
        Row {
            invalid: &["t:2025-02-29"],
            ..row("not a leap day", "Call t:2025-02-29")
        },
    ];
    for r in rows {
        let line = Line::parse(r.raw);
        let got = line.tags();
        assert_eq!(got.due, r.due, "{} due", r.name);
        assert_eq!(got.threshold, r.threshold, "{} threshold", r.name);
        assert_eq!(texts(&line.repeats()), r.extra, "{} extra", r.name);
        assert_eq!(texts(&got.invalid), r.invalid, "{} invalid", r.name);
    }
}

#[test]
fn rec() {
    let ok = |strict, n, unit| Some((strict, n, unit));
    let rows = [
        ("1w", "rec:1w", ok(false, 1, RecUnit::Week)),
        ("strict", "rec:+1w", ok(true, 1, RecUnit::Week)),
        ("business", "rec:3b", ok(false, 3, RecUnit::Business)),
        ("12m", "rec:12m", ok(false, 12, RecUnit::Month)),
        ("1y", "rec:1y", ok(false, 1, RecUnit::Year)),
        ("max", "rec:9999d", ok(false, 9999, RecUnit::Day)),
        ("zero", "rec:0d", None),
        ("no number", "rec:w", None),
        ("bad unit", "rec:1x", None),
        ("negative", "rec:-1w", None),
        ("leading 0", "rec:01d", None),
        ("upper unit", "rec:1W", None),
        ("too big", "rec:10000d", None),
        ("plus only", "rec:+", None),
        ("plus no number", "rec:+d", None),
        ("double plus", "rec:++1d", None),
        ("long number", "rec:99999999999999999999d", None),
    ];
    for (name, raw, want) in rows {
        let line = Line::parse(raw);
        let got = line.tags();
        assert_eq!(got.rec.map(|r| (r.strict, r.n, r.unit)), want, "{name}");
        assert_eq!(got.invalid.len(), usize::from(want.is_none()), "{name}");
    }
}

#[test]
fn rec_units_write_their_letter() {
    let letters: Vec<u8> = [
        RecUnit::Day,
        RecUnit::Week,
        RecUnit::Month,
        RecUnit::Year,
        RecUnit::Business,
    ]
    .map(RecUnit::letter)
    .to_vec();
    assert_eq!(letters, b"dwmyb");
}

#[test]
fn effective_priority() {
    let rows = [
        ("done uses pri tag", "x 2026-09-28 Fix pri:B", pri(b'B'), 0),
        ("open uses field", "(A) Fix pri:B", pri(b'A'), 0),
        (
            "done field wins",
            "x (A) 2026-09-28 Fix pri:B",
            pri(b'A'),
            0,
        ),
        ("lowercase", "x 2026-09-28 Fix pri:b", None, 1),
        ("two letters", "x 2026-09-28 Fix pri:AB", None, 1),
        ("open pri tag is ordinary", "Fix pri:B", None, 0),
        ("first pri counts", "x Fix pri:C pri:D", pri(b'C'), 0),
    ];
    for (name, raw, want, invalid) in rows {
        let line = Line::parse(raw);
        assert_eq!(line.effective_priority(), want, "{name}");
        assert_eq!(line.tags().invalid.len(), invalid, "{name}");
    }
}

/// Name, line, `started` (RFC 3339), underway, owner, invalid tokens.
type ClaimRow = (
    &'static str,
    &'static str,
    Option<&'static str>,
    bool,
    Option<&'static str>,
    usize,
);

const CLAIM_ROWS: &[ClaimRow] = &[
    (
        "started and owner",
        "Add started:2026-09-28T1305Z owner:agent1",
        Some("2026-09-28T13:05:00Z"),
        true,
        Some("agent1"),
        0,
    ),
    (
        "two colons is a word",
        "Add started:2026-09-28T13:05Z",
        None,
        false,
        None,
        0,
    ),
    ("not a time", "Add started:yes", None, true, None, 1),
    (
        "impossible time",
        "Add started:2026-09-28T2505Z",
        None,
        true,
        None,
        1,
    ),
    (
        "one-digit hour",
        "Add started:2026-09-28T905Z",
        None,
        true,
        None,
        1,
    ),
    (
        "impossible date",
        "Add started:2026-02-30T0905Z",
        None,
        true,
        None,
        1,
    ),
    (
        "minute 60",
        "Add started:2026-09-28T1360Z",
        None,
        true,
        None,
        1,
    ),
    (
        "no zone letter",
        "Add started:2026-09-28T1305X",
        None,
        true,
        None,
        1,
    ),
    (
        "non-digit",
        "Add started:2026-09-28T13a5Z",
        None,
        true,
        None,
        1,
    ),
];

#[test]
fn started_and_owner() {
    for &(name, raw, started, underway, owner, invalid) in CLAIM_ROWS {
        let started: Option<Timestamp> = started.map(|s| s.parse().unwrap());
        let line = Line::parse(raw);
        let got = line.tags();
        assert_eq!(got.started, started, "{name} started");
        assert_eq!(got.underway, underway, "{name} underway");
        assert_eq!(got.owner, owner.map(str::as_bytes), "{name} owner");
        assert_eq!(got.invalid.len(), invalid, "{name} invalid");
    }
}

/// Name, line, `ended` (RFC 3339), underway, invalid tokens.
type EndRow = (
    &'static str,
    &'static str,
    Option<&'static str>,
    bool,
    usize,
);

const END_ROWS: &[EndRow] = &[
    (
        "valid",
        "x Add started:2026-09-28T1305Z ended:2026-09-28T1405Z",
        Some("2026-09-28T14:05:00Z"),
        true,
        0,
    ),
    (
        "alone it is no start",
        "Add ended:2026-09-28T1405Z",
        Some("2026-09-28T14:05:00Z"),
        false,
        0,
    ),
    ("not a time", "Add ended:yes", None, false, 1),
    (
        "the first of two counts",
        "Add ended:2026-09-28T1405Z ended:2026-09-29T1405Z",
        Some("2026-09-28T14:05:00Z"),
        false,
        0,
    ),
];

#[test]
fn ended() {
    for &(name, raw, ended, underway, invalid) in END_ROWS {
        let ended: Option<Timestamp> = ended.map(|s| s.parse().unwrap());
        let line = Line::parse(raw);
        let got = line.tags();
        assert_eq!(got.ended, ended, "{name} ended");
        assert_eq!(got.underway, underway, "{name} underway");
        assert_eq!(got.invalid.len(), invalid, "{name} invalid");
    }
}

#[test]
fn deps_and_id() {
    let rows: [IdRow; 4] = [
        (
            "deps deduplicated",
            "Add dep:a dep:b dep:a",
            None,
            &["a", "b"],
            &[],
        ),
        (
            "many deps kept as read past the eighth",
            "Add dep:a dep:b dep:a dep:c dep:d dep:e dep:f dep:g dep:h dep:i dep:b dep:i",
            None,
            &["a", "b", "c", "d", "e", "f", "g", "h", "i", "b", "i"],
            &[],
        ),
        (
            "first id counts",
            "Add id:k3f9 id:x1",
            Some("k3f9"),
            &[],
            &["x1"],
        ),
        (
            "foreign id kept",
            "Add id:a,b dep:a,b",
            Some("a,b"),
            &["a,b"],
            &[],
        ),
    ];
    for (name, raw, id, deps, extra) in rows {
        let line = Line::parse(raw);
        let got = line.tags();
        assert_eq!(got.id, id.map(str::as_bytes), "{name} id");
        assert_eq!(strs(&got.deps), deps, "{name} deps");
        assert_eq!(strs(&got.extra_ids), extra, "{name} extra ids");
        // a few are handed out as read, many are copied without repeats
        let few = matches!(got.distinct_deps(), Cow::Borrowed(_));
        assert_eq!(few, deps.len() <= 8, "{name} borrowed");
    }
}

#[test]
fn untyped_tags_stay_tokens() {
    // `jfv` meets `color` where keys are looked up, and has an even hash.
    let line = Line::parse("Review color:red jfv:1 color:blue file:a file:b");
    let got = line.tags();
    assert!(got.invalid.is_empty() && got.extra_ids.is_empty());
    let repeats: Vec<_> = line.repeats().iter().map(|t| t.text).collect();
    assert_eq!(repeats, [b"color:blue"]);
    assert_eq!(line.tokens().len(), 6);
    // The same at any number of tags: each key once, then each again, and
    // every key the start of the ones before it.
    for n in [1, 16, 17, 70] {
        let key = |i: usize| "k".repeat(n - i);
        let tags = |v| (0..n).map(move |i| format!("{}:{v}", key(i)));
        let raw = tags("a").chain(tags("b")).collect::<Vec<_>>().join(" ");
        let got = texts(&Line::parse(raw).repeats());
        assert!(got.into_iter().eq(tags("b")), "{n} keys");
    }
}

#[test]
fn single_valued_keys() {
    for key in ["due", "t", "rec", "id", "owner", "Due", "color", "wontdo"] {
        assert!(super::is_single_valued(key.as_bytes()), "{key}");
    }
    for key in ["dep", "file"] {
        assert!(!super::is_single_valued(key.as_bytes()), "{key}");
    }
}

#[test]
fn structural_keys() {
    for key in ["due", "id", "dep", "file"] {
        assert!(super::is_structural(key.as_bytes(), false), "{key}");
    }
    assert!(!super::is_structural(b"pri", false));
    assert!(super::is_structural(b"pri", true));
    assert!(!super::is_structural(b"color", true));
}

#[test]
fn done_and_blank_lines_have_tags() {
    let line = Line::parse("x 2026-09-28 Fix due:2026-10-01 owner:bob");
    let got = line.tags();
    assert_eq!(got.due, Some("2026-10-01"));
    assert_eq!(got.owner, Some(b"bob".as_slice()));
    assert_eq!(Line::parse("   ").tags(), super::Tags::default());
}

#[test]
fn a_claim_key_is_a_single_valued_key() {
    for key in super::tags::CLAIM_KEYS {
        assert!(super::is_claim_key(key.as_bytes()), "{key}");
        assert!(super::is_single_valued(key.as_bytes()), "{key}");
    }
    assert!(!super::is_claim_key(b"id"));
    assert!(!super::is_claim_key(b"started:"));
}

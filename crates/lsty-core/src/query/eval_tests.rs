use jiff::tz::TimeZone;

use super::{
    Category, Context, Query,
    test_util::{admits, date, hits, hits_bytes, hits_on, parse},
};
use crate::{
    list::test_util::{clock, snapshot},
    todotxt::Kind,
};

/// Name, query, line, expected.
type Row = (&'static str, &'static str, &'static str, bool);

const NAMES: &[Row] = &[
    ("empty", "", "Anything", true),
    ("exact", "+work", "A +work", true),
    ("dotted child", "+work", "A +work.acme", true),
    ("slash child", "+work", "A +work/q3", true),
    ("full stop after it", "+work", "A +work.", true),
    ("full stop after a child", "+work", "A +work.acme.", true),
    ("full stop in the filter", "+work.", "A +work", true),
    ("comma after a context", "@phone", "A @phone,", true),
    ("comma in the context filter", "@phone,", "A @phone", true),
    ("no phantom child", "+work.", "A +work.acme", true),
    ("a run of punctuation", "+work", "A +work.!", true),
    ("punctuation only is the word", "+.", "A +.", true),
    ("punctuation only, no project", "+.", "A +work", false),
    (
        "a tab or a backtick span in a name is the word",
        "+a`b`\t",
        "A +a`b`\t",
        true,
    ),
    ("case", "+work", "A +Work", false),
    ("longer name", "+work", "A +workshop", false),
    ("dash", "+work", "A +work-q3", false),
    ("context", "+work", "A @work", false),
    ("any project", "+", "Call +work", true),
    ("any project none", "+", "Call", false),
    ("no project", "-+", "Call +work", false),
    ("no project none", "-+", "Call", true),
    ("and, one", "+ @", "Call +work", false),
    ("and, both", "+ @", "Call +work @phone", true),
    ("or, one", "+|@", "Call +work", true),
    ("or, both", "+|@", "Call +work @phone", true),
    ("negated context", "+work -@waiting", "A +work", true),
    ("negated hit", "+work -@waiting", "A +work @waiting", false),
    ("phone", "-@phone|@errand", "A @phone", false),
    ("errand", "-@phone|@errand", "A @errand", false),
    ("home", "-@phone|@errand", "A @home", true),
    ("context prefix", "@home", "A @home.kitchen", true),
    ("quoted project", "+p", "A `+p` b", false),
    ("quoted context", "@c", "A `@c`", false),
    ("quoted tag", "k:v", "A `k:v` b", false),
    ("quoted due", "due:2026-01-01", "A `due:2026-01-01`", false),
    ("touching tag", "k:v", "A pre`k:v`", false),
    ("quoted project beside a real one", "+p", "`+p` +p", true),
    ("quoted text as a word", "k:v", "A `k:v`", false),
    ("plain word in quote", "milk", "A `buy milk` b", true),
    ("project-like word in quote", "-+", "A `+p`", true),
    (
        "spaces between",
        "  +work   @phone ",
        "A +work @phone",
        true,
    ),
    (
        "in range",
        "pri:A|pri:B due:<=+3d",
        "(A) X due:2026-10-02",
        true,
    ),
    (
        "wrong pri",
        "pri:A|pri:B due:<=+3d",
        "(C) X due:2026-10-02",
        false,
    ),
    (
        "too late",
        "pri:A|pri:B due:<=+3d",
        "(B) X due:2026-10-03",
        false,
    ),
    ("no due", "pri:A|pri:B due:<=+3d", "(A) X", false),
    ("done pri tag", "pri:B", "x 2026-09-28 Fix pri:B", true),
    ("pri: with", "pri:", "(C) X", true),
    ("pri: without", "pri:", "X", false),
];

const DATES: &[Row] = &[
    ("today", "due:today", "X due:2026-09-29", true),
    ("today other", "due:today", "X due:2026-10-02", false),
    ("weekday", "due:fri", "X due:2026-10-02", true),
    ("weekday other", "due:fri", "X due:2026-09-29", false),
    ("iso", "due:2026-10-02", "X due:2026-10-02", true),
    ("before", "due:<today", "X due:2026-09-28", true),
    ("no field", "due:<today", "X", false),
    ("bad value", "due:<today", "X due:soon", false),
    ("negated no field", "-due:<today", "X", true),
    ("created in", "created:>=-7d", "2026-09-22 X", true),
    ("created out", "created:>=-7d", "2026-09-21 X", false),
    ("created none", "created:>=-7d", "X", false),
    ("completed", "completed:=yesterday", "x 2026-09-28 X", true),
    (
        "completed today",
        "completed:=yesterday",
        "x 2026-09-29 X",
        false,
    ),
    ("completed none", "completed:=yesterday", "x X", false),
    (
        "started before",
        "is:doing started:<-2d",
        "X started:2026-09-26T0900Z",
        true,
    ),
    (
        "started after",
        "is:doing started:<-2d",
        "X started:2026-09-28T0900Z",
        false,
    ),
    (
        "owner",
        "owner:agent1",
        "X started:2026-09-29T0800Z owner:agent1",
        true,
    ),
    (
        "owner any",
        "owner:",
        "X started:2026-09-29T0800Z owner:agent1",
        true,
    ),
    (
        "started any",
        "started:",
        "X started:2026-09-29T0800Z owner:agent1",
        true,
    ),
    (
        "owner case",
        "owner:Agent1",
        "X started:2026-09-29T0800Z owner:agent1",
        false,
    ),
    ("started bad", "started:", "X started:soon", false),
    ("created any", "created:", "2026-09-22 X", true),
    ("threshold", "t:<=today", "X t:2026-09-29", true),
    ("greater", "due:>today", "X due:2026-09-30", true),
    ("greater equal", "due:>=today", "X due:2026-09-29", true),
    ("any dep", "dep:b", "X dep:a dep:b", true),
    ("a url is no tag", "http://a.b", "X http://a.b", false),
    ("any class", "class:b", "X class:a class:b", true),
    ("no class", "-class:b", "X class:a class:b", false),
    ("non-ascii key", "é:2", "X é:1 é:2", true),
    (
        "first wontdo counts",
        "wontdo:true",
        "x X wontdo:false wontdo:true",
        false,
    ),
    (
        "first counts",
        "due:2026-10-01",
        "X due:2026-11-01 due:2026-10-01",
        false,
    ),
    (
        "owner before due",
        "due:today",
        "X owner:a due:2026-09-29",
        true,
    ),
    ("key with colons", "a:b:c", "X a:b:c", true),
    ("not a real date", "due:", "X due:2026-02-30", false),
    ("far future", "due:>7980y", "X due:2026-10-02", false),
    ("far future below", "due:<7980y", "X due:2026-10-02", false),
    (
        "far future negated",
        "-due:>7980y",
        "X due:2026-10-02",
        true,
    ),
    ("far past", "due:>-2027y", "X due:2026-10-02", false),
    ("far past in range", "due:>-2001y", "X due:2026-10-02", true),
    ("far past below", "due:<-2001y", "X due:0020-01-01", true),
    (
        "far past below none",
        "due:<-2001y",
        "X due:2026-10-02",
        false,
    ),
    ("huge offset", "due:<9999y", "X due:2026-10-02", false),
    (
        "last day bound",
        "due:<9999-12-31",
        "X due:2026-10-01",
        true,
    ),
    (
        "last day bound above",
        "due:>9999-12-30",
        "X due:2026-10-01",
        false,
    ),
];

const WORDS: &[Row] = &[
    ("smartcase lower", "invoice", "Send Invoice", true),
    ("other", "invoice", "Send bill", false),
    ("upper on lower", "Invoice", "Send invoice", false),
    ("upper on upper", "Invoice", "Send Invoice", true),
    ("phrase", "\"two words\"", "one two words", true),
    ("phrase spacing", "\"two words\"", "two  words", false),
    ("tag text", "k3f9", "X id:k3f9", true),
    ("fri is a word", "fri", "X due:2026-10-02", false),
    ("quoted dash", "\"-3d\"", "move -3d", true),
    ("quoted project", "\"+work\"", "X +work", true),
    ("quoted project none", "\"+work\"", "X", false),
    ("substring", "voic", "Send invoice", true),
    ("phrase alternative", "\"a b\"|zzz", "x a b", true),
    ("negated phrase", "-\"a b\"", "x a b", false),
    ("unicode case", "émile", "Call Émile", true),
    ("description has dates", "2026", "2026-09-22 X", false),
    ("description has tags", "due:", "X due:2026-10-02", true),
    ("a time is a word", "10:30", "Meet 10:30", true),
    ("a time is no tag", "10:30", "Meet 10:45", false),
    ("done mark is not described", "x", "x 2026-09-28 Fib", false),
    ("negated dash word", "--3d", "move -3d", false),
    ("negated dash word, none", "--3d", "X", true),
    ("replacement char", "\u{fffd}", "X \u{fffd}", true),
    ("title-case letter", "ǅ", "X ǅ", true),
    ("title-case folds", "ǆ", "X ǅ", true),
];

fn run(rows: &[Row]) {
    for &(name, query, line, want) in rows {
        let got = hits(&parse(query), line);
        assert_eq!(got, want, "{name}: {query:?} on {line:?}");
    }
}

#[test]
fn names_and_priorities() {
    run(NAMES);
}

#[test]
fn dates() {
    run(DATES);
}

#[test]
fn words() {
    run(WORDS);
}

const PRIORITIES: &[(&str, &str)] = &[
    ("pri:A-C", "ABC"),
    ("pri:<=B", "AB"),
    ("pri:>B", "CD"),
    ("pri:>=B", "BCD"),
    ("pri:", "ABCD"),
    ("pri:=C", "C"),
    ("pri:<C", "AB"),
    ("pri:>=C", "CD"),
    ("pri:<A", ""),
    ("pri:D", "D"),
    ("pri:>Z", ""),
    ("pri:C-C", "C"),
];

#[test]
fn priority_ranges() {
    for &(query, want) in PRIORITIES {
        let q = parse(query);
        let got: String = ['A', 'B', 'C', 'D']
            .into_iter()
            .filter(|p| hits(&q, &format!("({p}) X")))
            .collect();
        assert_eq!(got, want, "{query}");
    }
}

#[test]
fn started_uses_the_local_date() {
    let zone = TimeZone::get("Australia/Sydney").expect("zone");
    let q = parse("started:today");
    let line = "X started:2026-09-29T1500Z";
    assert!(hits_on(&q, line, date(2026, 9, 30), &zone), "sydney");
    assert!(
        !hits_on(&q, line, date(2026, 9, 30), &TimeZone::UTC),
        "utc is the 29th"
    );
}

#[test]
fn ended_is_a_date_field_like_started() {
    let zone = TimeZone::get("Australia/Sydney").expect("zone");
    let line = "x X started:2026-09-29T0800Z ended:2026-09-29T1500Z";
    let today = date(2026, 9, 30);
    let rows = [
        ("ended:today", true),
        ("ended:yesterday", false),
        ("ended:", true),
        ("ended:>=2026-09-30", true),
        ("ended:<today", false),
        ("started:today", false),
        ("-ended:", false),
    ];
    for (query, want) in rows {
        let got = hits_on(&parse(query), line, today, &zone);
        assert_eq!(got, want, "{query}");
    }
    let utc = TimeZone::UTC;
    assert!(
        !hits_on(&parse("ended:today"), line, today, &utc),
        "utc 29th"
    );
    for open in ["X", "X started:2026-09-29T0800Z", "X ended:soon"] {
        assert!(!hits_on(&parse("ended:"), open, today, &zone), "{open}");
    }
}

#[test]
fn a_saved_filter_follows_the_calendar() {
    let q = parse("due:today");
    let line = "X due:2026-09-30";
    assert!(!hits(&q, line), "29th");
    assert!(hits_on(&q, line, date(2026, 9, 30), &TimeZone::UTC), "30th");
}

const TODO: &[&str] = &[
    "Plain",
    "Pre id:pre",
    "Blocked dep:pre",
    "Later t:2026-10-05",
    "Over due:2026-09-28",
    "Dangling dep:nope",
    "Agent started:2026-09-29T0100Z owner:agent1",
    "Doing started:2026-09-29T0800Z",
    "x 2026-09-28 Finished",
];

const STATES: &[(&str, &str)] = &[
    ("is:open", "Plain"),
    ("is:done", "Finished"),
    ("is:doing", "Doing"),
    ("is:blocked", "Blocked"),
    ("is:later", "Later"),
    ("is:overdue", "Over"),
    ("is:archived", "Archived"),
    ("is:dangling", "Dangling"),
    ("is:stale", "Agent"),
];

#[test]
fn states_match_their_own_task() {
    let snap = snapshot(TODO, &["Archived"]);
    let clock = clock();
    let ctx = Context::from_clock(&clock);
    let named = |name: &str| {
        snap.tasks().iter().find(|task| {
            snap.line(task).description().starts_with(name.as_bytes())
        })
    };
    let plain = named("Plain").expect("plain");
    for &(query, own) in STATES {
        let q = parse(query);
        let task = named(own).expect("task");
        assert!(q.matches(&snap, task, &ctx), "{query} on {own}");
        let on_plain = q.matches(&snap, plain, &ctx);
        assert_eq!(on_plain, own == "Plain", "{query} on Plain");
    }
}

/// The todo and done file, and whether `is:wontdo` and `is:done` match.
type WontdoRow =
    (&'static [&'static str], &'static [&'static str], bool, bool);
const WONTDO: &[WontdoRow] = &[
    (&["x 2026-09-28 A wontdo:true"], &[], true, true),
    (&["x 2026-09-28 A"], &[], false, true),
    (&["x 2026-09-28 A wontdo:false"], &[], false, true),
    (
        &["x 2026-09-28 A wontdo:true wontdo:false"],
        &[],
        true,
        true,
    ),
    (
        &["x 2026-09-28 A wontdo:false wontdo:true"],
        &[],
        false,
        true,
    ),
    (&["x 2026-09-28 A `wontdo:true`"], &[], false, true),
    (&["A wontdo:true"], &[], false, false),
    (&[], &["x 2026-09-28 A wontdo:true"], true, true),
    (&[], &["A wontdo:true"], true, true),
    (&[], &["A"], false, true),
];

#[test]
fn is_wontdo_is_the_done_state_with_the_tag() {
    let clock = clock();
    let ctx = Context::from_clock(&clock);
    for &(todo, done, wontdo, finished) in WONTDO {
        let snap = snapshot(todo, done);
        let task = snap.tasks().first().expect("task");
        let at = format!("{todo:?} {done:?}");
        assert_eq!(
            parse("is:wontdo").matches(&snap, task, &ctx),
            wontdo,
            "{at}"
        );
        assert_eq!(
            parse("is:done").matches(&snap, task, &ctx),
            finished,
            "{at}"
        );
    }
}

const OVERRIDES: &[(&str, &[Category])] = &[
    ("is:later +work", &[Category::Later]),
    ("-is:later", &[]),
    ("pri:A|is:done", &[Category::Done]),
    ("is:wontdo", &[Category::Done]),
    (
        "is:archived is:blocked",
        &[Category::Archived, Category::Blocked],
    ),
    ("is:open is:doing is:overdue", &[]),
];

#[test]
fn overrides_name_the_categories_asked_for() {
    for &(query, want) in OVERRIDES {
        assert_eq!(parse(query).overrides(), want, "{query}");
    }
}

#[test]
fn asks_for_ignores_negated_terms() {
    let rows = [
        ("is:later", Category::Later, true),
        ("-is:later", Category::Later, false),
        ("pri:A|is:done", Category::Done, true),
        ("is:done", Category::Later, false),
        ("+work", Category::Archived, false),
    ];
    for (query, cat, want) in rows {
        assert_eq!(parse(query).asks_for(cat), want, "{query}");
    }
}

#[test]
fn and_needs_every_query() {
    let q = Query::and([parse("+work"), parse("is:later"), Query::default()]);
    assert_eq!(q.overrides(), [Category::Later]);
    assert!(!hits(&q, "A +work"));
    assert!(hits(&Query::and([]), "A"));
    // query, line, whether it matches, whether its negated terms alone
    // let the line by, whether it has a term that is not negated
    let rows = [
        ("", "A @h", true, true, false),
        ("+work", "A", false, true, true),
        ("-@h", "A", true, true, false),
        ("-@h", "A @h", false, false, false),
        ("+work -@h", "A", false, true, true),
        ("+work -@h", "A +work @h", false, false, true),
        ("-@h -+x|+y", "A +y", false, false, false),
        ("pri:A -is:later", "A t:2026-10-05", false, false, true),
    ];
    for (query, line, all, negated, narrows) in rows {
        let q = parse(query);
        let got = (hits(&q, line), admits(&q, line), q.narrows());
        assert_eq!(got, (all, negated, narrows), "{query} on {line}");
    }
}

#[test]
fn names_hold_for_any_of_them_or_for_none() {
    let names = |negated| {
        let names = [b"a".as_slice(), b"b|c"];
        Query::names(Kind::Project, names, negated)
    };
    let rows = [("X +a", true), ("X +b|c", true), ("X +b", false)];
    for (line, want) in rows {
        assert_eq!(hits(&names(false), line), want, "{line}");
        assert_eq!(hits(&names(true), line), !want, "not {line}");
    }
}

#[test]
fn word_and_name_queries() {
    let rows = [
        (parse(r#""+work""#), "X +work", true),
        (parse(r#""due:today""#), "X due:2026-09-29", false),
        (parse(r#""Inv""#), "Send invoice", false),
        (parse(r#""inv""#), "Send Invoice", true),
        (Query::name(Kind::Project, b"work"), "X +work.acme", true),
        (Query::name(Kind::Context, b"work"), "X +work", false),
        (Query::name(Kind::Project, b"a|b"), "X +a|b", true),
    ];
    for (q, line, want) in rows {
        assert_eq!(hits(&q, line), want, "{line}");
    }
}

#[test]
fn a_description_that_is_not_utf8_still_matches() {
    let mut line = b"Send ".to_vec();
    line.push(0xff);
    line.extend_from_slice(b" Invoice\n");
    assert!(hits_bytes(&parse("invoice"), &line));
    assert!(hits_bytes(&parse("Invoice"), &line));
    assert!(!hits_bytes(&parse("bill"), &line));
}

#[test]
fn an_instant_before_the_calendar_is_before_every_date() {
    let zone = TimeZone::get("America/New_York").expect("zone");
    let line = "X started:0000-01-01T0000Z";
    let today = date(2026, 9, 29);
    let rows = [
        ("started:", true),
        ("started:<today", true),
        ("started:<=0000-01-01", true),
        ("started:>today", false),
        ("started:today", false),
        ("-started:<today", false),
    ];
    for (query, want) in rows {
        assert_eq!(
            hits_on(&parse(query), line, today, &zone),
            want,
            "{query}"
        );
    }
}

#[test]
fn a_not_utf8_byte_is_one_replacement_character() {
    let mut line = b"Send ".to_vec();
    line.extend_from_slice(&[0xe2, 0x82, b' ', b'x', b'\n']);
    assert!(hits_bytes(&parse("\"send \u{fffd}\u{fffd} x\""), &line));
    assert!(!hits_bytes(&parse("\"send \u{fffd} x\""), &line));
}

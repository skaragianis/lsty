use super::{Line, Parts, Priority, Stamp, build, exact};

const fn p(letter: u8) -> Option<Priority> {
    Priority::new(letter)
}

const BLANK: Parts<'static> = Parts {
    done: false,
    priority: None,
    completed: None,
    created: None,
    description: b"",
};

/// Name, parts, the line built, and whether it reads back with them.
type BuildRow = (&'static str, Parts<'static>, &'static str, bool);

const BUILD_ROWS: &[BuildRow] = &[
    (
        "priority and created",
        Parts {
            priority: p(b'B'),
            created: Some(Stamp(*b"2026-09-20")),
            description: b"Buy milk",
            ..BLANK
        },
        "(B) 2026-09-20 Buy milk",
        true,
    ),
    (
        "description only",
        Parts {
            description: b"Buy milk",
            ..BLANK
        },
        "Buy milk",
        true,
    ),
    (
        "done with no dates",
        Parts {
            done: true,
            description: b"Fix bug",
            ..BLANK
        },
        "x Fix bug",
        true,
    ),
    (
        "done with completion date",
        Parts {
            done: true,
            completed: Some(Stamp(*b"2026-09-28")),
            description: b"Fix bug",
            ..BLANK
        },
        "x 2026-09-28 Fix bug",
        true,
    ),
    (
        "done with both dates",
        Parts {
            done: true,
            completed: Some(Stamp(*b"2026-09-28")),
            created: Some(Stamp(*b"2026-09-20")),
            description: b"Fix bug",
            ..BLANK
        },
        "x 2026-09-28 2026-09-20 Fix bug",
        true,
    ),
    (
        "done with priority carries it after the x",
        Parts {
            done: true,
            priority: p(b'A'),
            completed: Some(Stamp(*b"2016-05-20")),
            created: Some(Stamp(*b"2016-04-30")),
            description: b"measure space",
        },
        "x (A) 2016-05-20 2016-04-30 measure space",
        true,
    ),
    (
        "open priority only",
        Parts {
            priority: p(b'A'),
            description: b"Buy",
            ..BLANK
        },
        "(A) Buy",
        true,
    ),
    (
        "leading space in description is kept",
        Parts {
            priority: p(b'A'),
            description: b" Buy",
            ..BLANK
        },
        "(A)  Buy",
        true,
    ),
    (
        "a done line's created date reads as its completion date",
        Parts {
            done: true,
            created: Some(Stamp(*b"2026-01-02")),
            description: b"2026-01-03 New",
            ..BLANK
        },
        "x 2026-01-02 2026-01-03 New",
        false,
    ),
    ("empty parts build a blank line", BLANK, "", true),
];

#[test]
fn build_rows() {
    for (name, parts, want, reads_back) in BUILD_ROWS {
        assert_eq!(build(parts), want.as_bytes(), "{name}");
        let line = exact(parts);
        let want = reads_back.then(|| want.as_bytes().to_vec());
        assert_eq!(line, want, "{name}");
    }
}

#[test]
fn build_of_parsed_line_restores_it() {
    let rows = [
        "(A) 2026-09-20 Call client +work @phone due:2026-09-29",
        "x 2026-09-28 2026-09-20 Fix bug +work pri:B",
        "x 2026-09-28 Fix bug",
        "x Fix bug",
        "x (A) 2016-05-20 2016-04-30 measure space",
        "Buy milk",
        "(A)  Buy",
        "Buy milk 2026-09-29",
        "(A) ",
        "x 2026-09-28 ",
    ];
    for raw in rows {
        let line = Line::parse(raw);
        assert_eq!(build(&line.parts()), raw.as_bytes(), "{raw:?}");
    }
}

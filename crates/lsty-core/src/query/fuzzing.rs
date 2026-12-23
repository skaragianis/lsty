//! The property the fuzz target checks, behind the `fuzzing` feature.
#![expect(clippy::panic, reason = "a property fails by panicking")]

use std::sync::OnceLock;

use super::{Context, Query, write_name};
use crate::{
    errs::Code,
    list::{
        Params, Snapshot,
        test_util::{params, snapshot_of},
    },
    todotxt::{Kind, Line},
};

const LINE: &[u8] =
    b"(A) 2026-09-22 Call +work @phone due:2026-10-02 started:2026-09-29T0800Z\n";

fn build() -> (Snapshot, Params) {
    (snapshot_of(LINE), params())
}

fn matching(q: &Query, snap: &Snapshot, ctx: &Context<'_>) -> Vec<bool> {
    snap.tasks()
        .iter()
        .map(|i| q.matches(snap, i, ctx))
        .collect()
}

/// Text reads the same as its terms given as arguments.
fn check_args(text: &str, q: &Query, snap: &Snapshot, ctx: &Context<'_>) {
    let words = super::parse::term_texts(text).unwrap_or_else(|e| {
        panic!("parse accepted {text:?} but cannot split it: {e:?}")
    });
    let from_args = Query::parse_args(&words).unwrap_or_else(|e| {
        panic!("parse accepted {text:?} but its arguments are refused: {e:?}")
    });
    assert_eq!(matching(q, snap, ctx), matching(&from_args, snap, ctx));
}

fn check(text: &str, (snap, params): &(Snapshot, Params)) {
    let ctx = Context::from_clock(&params.clock);
    match Query::parse(text) {
        Ok(q) => {
            matching(&q, snap, &ctx);
            q.overrides();
            check_args(text, &q, snap, &ctx);
        }
        Err(e) => {
            assert_eq!(e.code(), Code::InvalidValue);
            assert_eq!(e.text("field"), Some("filter"));
        }
    }
}

fn snapshot() -> &'static (Snapshot, Params) {
    static SNAPSHOT: OnceLock<(Snapshot, Params)> = OnceLock::new();
    SNAPSHOT.get_or_init(build)
}

/// Whether a line with the project `name` alone holds that one name.
fn a_line_holds(name: &[u8]) -> bool {
    let line = Line::parse([b"+", name].concat());
    !name.contains(&b'\n')
        && matches!(&line.tokens().collect::<Vec<_>>()[..],
            [t] if t.kind == Kind::Project && t.value == name)
}

/// Any text either parses as a query or is refused as an invalid `filter`
/// value, and a parsed query can be evaluated.
///
/// # Panics
///
/// When the property fails.
pub fn query_property(data: &[u8]) {
    if !data.is_empty() {
        let written = write_name(Kind::Project, data);
        let parsed = Query::parse(&written).map(|q| {
            let found = q.names_of(Kind::Project)?;
            let names = found.names.into_iter().map(<[u8]>::to_vec);
            Some((found.negated, names.collect()))
        });
        if a_line_holds(data) {
            assert_eq!(
                parsed.ok().flatten(),
                Some((false, vec![data.to_vec()]))
            );
        } else {
            assert!(
                parsed.is_err(),
                "{written} names nothing a task can hold"
            );
        }
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    check(text, snapshot());
    drop(Query::parse_args(&[text]));
}

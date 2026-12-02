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
    todotxt::Kind,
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

/// Text without a quote reads the same as its words given as arguments.
fn check_args(text: &str, q: &Query, snap: &Snapshot, ctx: &Context<'_>) {
    if text.contains('"') {
        return;
    }
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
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

/// Any text either parses as a query or is refused as an invalid `filter`
/// value, and a parsed query can be evaluated.
///
/// # Panics
///
/// When the property fails.
pub fn query_property(data: &[u8]) {
    if !data.is_empty() {
        let written = write_name(Kind::Project, data);
        let parsed = Query::parse(&written).ok().and_then(|q| {
            let (negated, names) = q.names_of(Kind::Project)?;
            Some((negated, names.into_iter().map(<[u8]>::to_vec).collect()))
        });
        assert_eq!(parsed, Some((false, vec![data.to_vec()])));
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    check(text, snapshot());
    drop(Query::parse_args(&[text]));
}

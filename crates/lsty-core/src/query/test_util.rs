use jiff::tz::TimeZone;

use super::{Context, Query};
use crate::{
    dates::Date,
    list::test_util::{clock, snapshot, snapshot_of},
};

pub(super) fn date(y: u16, m: u8, d: u8) -> Date {
    Date::new(y, m, d).expect("date")
}

pub(super) fn parse(text: &str) -> Query {
    Query::parse(text).expect("parse")
}

/// Whether `query` matches the one task `line`, on the test clock's day.
pub(super) fn hits(query: &Query, line: &str) -> bool {
    hits_bytes(query, line.as_bytes())
}

/// Whether the negated terms of `query` let the one task `line` by.
pub(super) fn admits(query: &Query, line: &str) -> bool {
    let snap = snapshot(&[line], &[]);
    let task = snap.tasks().first().expect("task");
    query.admits(&snap, task, &Context::from_clock(&clock()))
}

pub(super) fn hits_on(
    query: &Query,
    line: &str,
    today: Date,
    zone: &TimeZone,
) -> bool {
    let snap = snapshot(&[line], &[]);
    let task = snap.tasks().first().expect("task");
    query.matches(&snap, task, &Context { today, zone })
}

/// Whether `query` matches a one-line todo file holding exactly `bytes`.
pub(super) fn hits_bytes(query: &Query, bytes: &[u8]) -> bool {
    let snap = snapshot_of(bytes);
    let task = snap.tasks().first().expect("task");
    let clock = clock();
    query.matches(&snap, task, &Context::from_clock(&clock))
}

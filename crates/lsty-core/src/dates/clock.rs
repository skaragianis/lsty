use std::{os::unix::ffi::OsStrExt as _, sync::OnceLock};

use jiff::{
    Timestamp,
    tz::{Offset, TimeZone},
};

use super::date::Date;
use crate::{
    Vars,
    errs::{Accepted, Error, Field, Invalid, Result, lossy},
    todotxt::{Stamp, parse_stamp},
};

const ENV_NOW: &str = "LSTY_NOW";
const ENV_TODAY: &str = "LSTY_TODAY";
const NOON: i8 = 12;

#[cfg(test)]
thread_local! {
    /// How many times a clock's stamp was formatted, so that a test can
    /// hold a write to one.
    pub(crate) static FORMATTED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// The single reading of time for one action.
#[derive(Clone, Debug)]
pub struct Clock {
    now: Timestamp,
    today: Date,
    today_stamp: Stamp,
    /// [`Clock::stamp`], formatted when first asked for.
    stamp: OnceLock<String>,
    zone: TimeZone,
    fixed: bool,
}

impl Clock {
    /// Reads the `LSTY_NOW` and `LSTY_TODAY` overrides through `var` and
    /// falls back to `real`. `zone` is the local zone. An empty variable
    /// counts as unset.
    pub fn new(
        var: &Vars<'_>,
        real: Timestamp,
        zone: TimeZone,
    ) -> Result<Self> {
        let value = |name| {
            var(name)
                .filter(|v| !v.is_empty())
                .map(|v| lossy(v.as_bytes()))
        };
        let now_var = value(ENV_NOW);
        let today_var = value(ENV_TODAY);

        let today_text = today_var.as_deref().unwrap_or_default();
        let now_text = now_var.as_deref().unwrap_or_default();

        let today_given = today_var
            .as_deref()
            .map(|v| {
                Date::parse(v)
                    .ok_or_else(|| invalid(ENV_TODAY, v, Accepted::Day))
            })
            .transpose()?;
        let now_given = now_var.as_deref().map(parse_now).transpose()?;

        let now = match (now_given, today_given) {
            (Some(now), _) => now,
            (None, Some(day)) => noon(day, &zone).ok_or_else(|| {
                out_of_range(ENV_TODAY, today_text, Accepted::Noon)
            })?,
            (None, None) => real,
        };
        let (today, today_stamp) = Date::local(now, &zone)
            .and_then(|d| Some((d, Stamp::parse(d.to_string().as_bytes())?)))
            .ok_or_else(|| {
                out_of_range(ENV_NOW, now_text, Accepted::LocalDate)
            })?;
        if let (Some(_), Some(day)) = (now_given, today_given)
            && day != today
        {
            return Err(invalid(ENV_TODAY, today_text, Accepted::Day));
        }
        let fixed = now_var.is_some() || today_var.is_some();
        Ok(Self {
            now,
            today,
            today_stamp,
            stamp: OnceLock::new(),
            zone,
            fixed,
        })
    }

    /// The clock's instant.
    pub fn now(&self) -> Timestamp {
        self.now
    }

    /// The local date of [`Clock::now`].
    pub fn today(&self) -> Date {
        self.today
    }

    /// Whether `at` falls on [`Clock::today`] in the clock's zone.
    pub fn is_today(&self, at: Timestamp) -> bool {
        Date::local(at, &self.zone) == Some(self.today)
    }

    /// [`Clock::today`] as a stamp.
    pub(crate) const fn today_stamp(&self) -> Stamp {
        self.today_stamp
    }

    /// [`Clock::now`] as `YYYY-MM-DDTHHMMZ`, truncated to the minute,
    /// formatted once however many tasks it stamps.
    pub(crate) fn stamp(&self) -> &str {
        self.stamp.get_or_init(|| {
            #[cfg(test)]
            FORMATTED.with(|n| n.set(n.get() + 1));
            self.now.strftime("%Y-%m-%dT%H%MZ").to_string()
        })
    }

    /// [`Clock::now`] in the local zone as `YYYY-MM-DDTHH:MM:SS`.
    pub fn local_stamp(&self) -> String {
        let local = self.now.to_zoned(self.zone.clone());
        local.strftime("%Y-%m-%dT%H:%M:%S").to_string()
    }

    /// Whether `LSTY_NOW` or `LSTY_TODAY` fixed the instant.
    pub const fn is_fixed(&self) -> bool {
        self.fixed
    }

    /// The local zone of the clock.
    pub fn zone(&self) -> &TimeZone {
        &self.zone
    }
}

fn noon(day: Date, zone: &TimeZone) -> Option<Timestamp> {
    zone.to_timestamp(day.civil().at(NOON, 0, 0, 0)).ok()
}

/// Parses `YYYY-MM-DDTHHMMZ`; a well-formed instant that `Timestamp`
/// cannot hold is out of range.
fn parse_now(s: &str) -> Result<Timestamp> {
    let time = parse_stamp(s.as_bytes())
        .ok_or_else(|| invalid(ENV_NOW, s, Accepted::Stamp))?;
    Offset::UTC
        .to_timestamp(time)
        .map_err(|_| out_of_range(ENV_NOW, s, Accepted::Instant))
}

fn invalid(field: &'static str, value: &str, form: Accepted) -> Error {
    let failed = Invalid::NotOfForm(field.into(), form, value.into());
    Error::invalid_named(failed, value, &[form.words()])
        .with_field("field", Field::Str(field.to_owned()))
}

/// A well-formed override the clock cannot represent.
fn out_of_range(
    field: &'static str,
    value: &str,
    accepted: Accepted,
) -> Error {
    let failed = Invalid::OutOfRange(field.into(), value.into()).into();
    Error::invalid_value(failed, value, &[accepted])
        .with_field("field", Field::Str(field.to_owned()))
}

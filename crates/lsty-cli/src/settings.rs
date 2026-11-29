//! What the variables of todo.sh, from the environment or its config file,
//! set in lsty's config.

use lsty_core::{
    Vars,
    config::{Config, Warning},
    errs::{self, Result},
    fsio::non_empty,
    todosh::Todosh,
};

use crate::parse::{self, NO_N};

/// A variable of todo.sh and where its value came from.
struct Setting {
    value: String,
    source: String,
    line: Option<usize>,
}

impl Setting {
    /// `name` from the environment, else from the config file.
    fn of(todosh: &Todosh, vars: &Vars<'_>, name: &str) -> Option<Self> {
        let env = non_empty(vars, name);
        if let Some(value) = env {
            return Some(Self {
                value: errs::lossy_path(value),
                source: "the environment".to_owned(),
                line: None,
            });
        }
        let (value, line) = todosh.get(name)?;
        Some(Self {
            value: value.to_owned(),
            source: todosh.source.clone(),
            line: Some(line),
        })
    }

    /// The warning that `name` is not `wanted`.
    fn warning(&self, name: &str, wanted: &str) -> Warning {
        let line = self.line.map_or_default(|n| format!("line {n}: "));
        let message =
            format!("{line}{name}: expected {wanted}, not \"{}\"", self.value);
        Warning::new(&self.source, message)
    }

    fn place(&self) -> String {
        match self.line {
            Some(line) => format!("line {line} of {}", self.source),
            None => self.source.clone(),
        }
    }
}

/// What the variables of todo.sh ask of the output.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Printing {
    /// `TODOTXT_PLAIN=1`: colour is off unless asked for.
    pub plain: bool,
    /// `TODOTXT_VERBOSE` not above 0: only what was asked for is printed.
    pub quiet: bool,
}

/// Puts `TODOTXT_AUTO_ARCHIVE` and `TODOTXT_DATE_ON_ADD` in `config`. A
/// flag that is neither `0` nor `1`, or a `TODOTXT_VERBOSE` that is not an
/// integer, is a warning. The result is those warnings and what the
/// variables ask of the output.
///
/// # Errors
///
/// `TODOTXT_PRESERVE_LINE_NUMBERS=0`, which is `-n`.
pub(crate) fn apply(
    config: &mut Config,
    todosh: &Todosh,
    vars: &Vars<'_>,
) -> Result<(Vec<Warning>, Printing)> {
    let mut warnings = Vec::new();
    let mut flag = |name: &str| {
        let set = Setting::of(todosh, vars, name)?;
        match set.value.as_str() {
            "1" => Some((true, set)),
            "0" => Some((false, set)),
            _ => {
                warnings.push(set.warning(name, "0 or 1"));
                None
            }
        }
    };
    if let Some((on, _)) = flag("TODOTXT_AUTO_ARCHIVE") {
        config.auto_archive = on;
    }
    if let Some((on, _)) = flag("TODOTXT_DATE_ON_ADD") {
        config.include_creation = on;
    }
    let plain = flag("TODOTXT_PLAIN").is_some_and(|(on, _)| on);
    if let Some((false, set)) = flag("TODOTXT_PRESERVE_LINE_NUMBERS") {
        let message = format!(
            "{NO_N} (TODOTXT_PRESERVE_LINE_NUMBERS=0 in {})",
            set.place()
        );
        return Err(parse::usage(message));
    }
    // As todo.sh's `-gt 0`: set and not above zero is quiet.
    let quiet =
        Setting::of(todosh, vars, "TODOTXT_VERBOSE").is_some_and(|set| {
            let level = set.value.parse::<i64>().ok();
            if level.is_none() {
                warnings.push(set.warning("TODOTXT_VERBOSE", "an integer"));
            }
            level.is_none_or(|level| level <= 0)
        });
    Ok((warnings, Printing { plain, quiet }))
}

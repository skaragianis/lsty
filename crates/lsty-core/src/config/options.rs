//! The scalar options: how each one reads a TOML value.

use std::ops::RangeBounds;

use super::{Config, DetailPosition, Hidden, LineNumbers, Value};
use crate::{
    dates,
    errs::{Fail, Invalid},
    sortfield::SortField,
    todotxt::Priority,
};

/// Why a value was not taken: one reason per problem.
pub(super) type Problems = Vec<Fail>;

/// Reads one option into the config; the problems are worded without the
/// option's name.
type Setter = fn(&mut Config, &Value) -> Result<(), Problems>;

/// The reader of the scalar option `name`, if there is one.
fn setter(name: &str) -> Option<Setter> {
    let setter: Setter = match name {
        "theme" => |c, v| text(v).map(|s| s.clone_into(&mut c.theme)),
        "leader" => |c, v| text(v).map(|s| s.clone_into(&mut c.leader)),
        "include_creation" => |c, v| flag(v).map(|b| c.include_creation = b),
        "auto_archive" => |c, v| flag(v).map(|b| c.auto_archive = b),
        "keep_priority" => |c, v| flag(v).map(|b| c.keep_priority = b),
        "keep_adding" => |c, v| flag(v).map(|b| c.keep_adding = b),
        "inherit_project" => |c, v| flag(v).map(|b| c.inherit_project = b),
        "inherit_context" => |c, v| flag(v).map(|b| c.inherit_context = b),
        "mouse" => |c, v| flag(v).map(|b| c.mouse = b),
        "default_priority" => default_priority,
        "priority_range" => |c, v| letter(v).map(|l| c.priority_range = l),
        "upcoming_days" => {
            |c, v| bounded(v, 1, 9999).map(|n| c.upcoming_days = n)
        }
        "hidden_tasks" => hidden_tasks,
        "sort" => |c, v| sort(v).map(|f| c.sort = f),
        "show_sidebar" => |c, v| flag(v).map(|b| c.show_sidebar = b),
        "sidebar_min_width" => {
            |c, v| number(v, 0).map(|n| c.sidebar_min_width = n)
        }
        "show_detail" => |c, v| flag(v).map(|b| c.show_detail = b),
        "list_lines" => |c, v| number(v, 1).map(|n| c.list_lines = n),
        "show_ids" => |c, v| flag(v).map(|b| c.show_ids = b),
        "detail_min_width" => {
            |c, v| number(v, 0).map(|n| c.detail_min_width = n)
        }
        "detail_position" => |c, v| {
            choice(v, DetailPosition::ALL, DetailPosition::as_str)
                .map(|p| c.detail_position = p)
        },
        "line_numbers" => |c, v| {
            choice(v, LineNumbers::ALL, LineNumbers::as_str)
                .map(|m| c.line_numbers = m)
        },
        "lock_timeout" => |c, v| duration(v).map(|d| c.lock_timeout = d),
        "claim_stale_after" => {
            |c, v| duration(v).map(|d| c.claim_stale_after = d)
        }
        "start_filter" => |c, v| optional(v).map(|s| c.start_filter = s),
        "paste_command" => |c, v| optional(v).map(|s| c.paste_command = s),
        "copy_command" => |c, v| optional(v).map(|s| c.copy_command = s),
        "default_file" => |c, v| optional(v).map(|s| c.default_file = s),
        _ => return None,
    };
    Some(setter)
}

/// Reads the scalar option `name` into `cfg`. `None` when `name` is not
/// a scalar option; otherwise the problems, worded without the name.
fn apply(cfg: &mut Config, name: &str, value: &Value) -> Option<Problems> {
    let set = setter(name)?;
    Some(set(cfg, value).err().unwrap_or_default())
}

/// Tells whether `name` is an option of `config.toml`.
pub fn is_option(name: &str) -> bool {
    setter(name).is_some() || super::load::is_table_option(name)
}

/// Returns `cfg` with one option changed as `config.toml` would read it.
/// When the value is not accepted, the reasons come back instead, each
/// naming the option, except for an unknown option, whose reason is
/// that it is unknown.
pub fn set(
    cfg: &Config,
    name: &str,
    value: &Value,
) -> Result<Config, Problems> {
    let mut changed = cfg.clone();
    match named(&mut changed, name, value) {
        problems if problems.is_empty() => Ok(changed),
        problems => Err(problems),
    }
}

/// Each option that has a new name, by its old name: the new name and
/// whether the old name still counts. `wrap` was a flag, which says
/// nothing of a number of lines.
const OLD_NAMES: &[(&str, &str, bool)] = &[
    ("wrap", "list_lines", false),
    ("list_rows", "list_lines", true),
];

/// What the option `old` is called now and whether `old` still counts, when
/// it was renamed.
pub(super) fn renamed(old: &str) -> Option<(&'static str, bool)> {
    let found = OLD_NAMES.iter().find(|(name, ..)| *name == old);
    found.map(|&(_, new, counts)| (new, counts))
}

/// Reads the option `name` into `cfg`: the problems, each naming the
/// option, or that it is unknown.
pub(super) fn named(cfg: &mut Config, name: &str, value: &Value) -> Problems {
    if let Some((new, _)) = renamed(name) {
        return vec![Invalid::Renamed(name.into(), new).into()];
    }
    let Some(problems) = apply(cfg, name, value) else {
        return vec![Invalid::UnknownSetting(name.into()).into()];
    };
    problems.into_iter().map(|p| Fail::at(name, p)).collect()
}

fn problem<T>(failed: Fail) -> Result<T, Problems> {
    Err(vec![failed])
}

fn text(value: &Value) -> Result<&str, Problems> {
    let Value::Str(s) = value else {
        return problem(Invalid::ExpectedString.into());
    };
    Ok(s)
}

/// A string where the empty string counts as unset.
fn optional(value: &Value) -> Result<Option<String>, Problems> {
    text(value).map(|s| Some(s.to_owned()).filter(|s| !s.is_empty()))
}

fn flag(value: &Value) -> Result<bool, Problems> {
    let Value::Bool(b) = value else {
        return problem(Invalid::ExpectedBool.into());
    };
    Ok(*b)
}

/// An integer within `range`, from its least, to its most when it has one.
fn integer(
    value: &Value,
    range: impl RangeBounds<u64>,
    (least, most): (u64, Option<u64>),
) -> Result<u64, Problems> {
    let Value::Int(n) = value else {
        return problem(Invalid::ExpectedInteger.into());
    };
    match u64::try_from(*n) {
        Ok(n) if range.contains(&n) => Ok(n),
        _ => problem(Invalid::OutOfBounds(*n, least, most).into()),
    }
}

fn number(value: &Value, minimum: u64) -> Result<u64, Problems> {
    integer(value, minimum.., (minimum, None))
}

/// A number from `minimum` to `maximum`, inclusive, one message for the
/// whole range on either side of it.
fn bounded(
    value: &Value,
    minimum: u64,
    maximum: u64,
) -> Result<u64, Problems> {
    integer(value, minimum..=maximum, (minimum, Some(maximum)))
}

/// The one of `all` whose spelling `value` is.
fn choice<T: Copy, const N: usize>(
    value: &Value,
    all: [T; N],
    name: fn(T) -> &'static str,
) -> Result<T, Problems> {
    let s = text(value)?;
    all.into_iter()
        .find(|&c| name(c) == s)
        .map_or_else(|| not_one_of(s, &all.map(name)), Ok)
}

fn not_one_of<T>(s: &str, names: &[&str]) -> Result<T, Problems> {
    let names = names.iter().map(|&n| n.into()).collect();
    problem(Invalid::NotOneOf(s.into(), names).into())
}

/// One ASCII letter, uppercased.
fn letter(value: &Value) -> Result<Priority, Problems> {
    let s = text(value)?;
    Priority::parse(s)
        .map_or_else(|| problem(Invalid::NotOneLetter(s.into()).into()), Ok)
}

fn sort(value: &Value) -> Result<SortField, Problems> {
    let s = text(value)?;
    SortField::parse(s).map_or_else(|| not_one_of(s, &SortField::NAMES), Ok)
}

fn default_priority(cfg: &mut Config, value: &Value) -> Result<(), Problems> {
    if matches!(value, Value::Str(s) if s.is_empty()) {
        cfg.default_priority = None;
        return Ok(());
    }
    letter(value).map(|l| cfg.default_priority = Some(l))
}

fn duration(value: &Value) -> Result<std::time::Duration, Problems> {
    let s = text(value)?;
    dates::parse_duration(s)
        .or_else(|_| problem(Invalid::NotADurationSuchAs(s.into()).into()))
}

/// The strings of a list, or `None` when the value is anything else.
pub(super) fn string_list(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::List(values) => Some(values.clone()),
        Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Other => None,
    }
}

fn hidden_tasks(cfg: &mut Config, value: &Value) -> Result<(), Problems> {
    let Some(values) = string_list(value) else {
        return problem(Invalid::ExpectedList.into());
    };
    let mut problems = Vec::new();
    let mut kept: Vec<Hidden> = Vec::new();
    for word in &values {
        match Hidden::ALL.into_iter().find(|h| h.as_str() == word) {
            None => problems.push(Invalid::UnknownValue(word.clone()).into()),
            Some(kind) if !kept.contains(&kind) => kept.push(kind),
            Some(_) => {}
        }
    }
    cfg.hidden_tasks = kept;
    problems.is_empty().then_some(()).ok_or(problems)
}

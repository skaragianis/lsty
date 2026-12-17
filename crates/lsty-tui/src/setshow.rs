//! How `:set NAME?` shows an option.

use std::time::Duration;

use lsty_core::config::{Config, LineNumbers};

use crate::{
    setform::{Kind, NO},
    store::quoted,
    themes::Edit,
};

/// Whether `nu` and `rnu` are on for the line numbers `mode`.
pub(crate) const fn number_flags(mode: LineNumbers) -> (bool, bool) {
    match mode {
        LineNumbers::Hybrid => (true, true),
        LineNumbers::Absolute => (true, false),
        LineNumbers::Relative => (false, true),
        LineNumbers::Off => (false, false),
    }
}

/// The line numbers mode that shows `nu` and `rnu` as given.
pub(crate) const fn number_mode(nu: bool, rnu: bool) -> LineNumbers {
    match (nu, rnu) {
        (true, true) => LineNumbers::Hybrid,
        (true, false) => LineNumbers::Absolute,
        (false, true) => LineNumbers::Relative,
        (false, false) => LineNumbers::Off,
    }
}

fn flag(name: &str, on: bool) -> String {
    if on {
        name.to_owned()
    } else {
        format!("{NO}{name}")
    }
}

/// What `:set NAME?` says about the option `name`.
pub(crate) fn value_text(cfg: &Config, name: &str) -> String {
    let (nu, rnu) = number_flags(cfg.line_numbers);
    let value = match name {
        "nu" => return flag(name, nu),
        "rnu" => return flag(name, rnu),
        "show_sidebar" => return flag(name, cfg.show_sidebar),
        "show_detail" => return flag(name, cfg.show_detail),
        "show_ids" => return flag(name, cfg.show_ids),
        "auto_archive" => return flag(name, cfg.auto_archive),
        "keep_priority" => return flag(name, cfg.keep_priority),
        "keep_adding" => return flag(name, cfg.keep_adding),
        "inherit_project" => return flag(name, cfg.inherit_project),
        "inherit_context" => return flag(name, cfg.inherit_context),
        "mouse" => return flag(name, cfg.mouse),
        "include_creation" => return flag(name, cfg.include_creation),
        "priority_range" => cfg.priority_range.to_string(),
        "default_priority" => {
            cfg.default_priority.map_or_default(|p| p.to_string())
        }
        "upcoming_days" => cfg.upcoming_days.to_string(),
        "line_numbers" => cfg.line_numbers.as_str().to_owned(),
        "detail_position" => cfg.detail_position.as_str().to_owned(),
        "sort" => cfg.sort.as_str().to_owned(),
        "start_filter" => cfg.start_filter.clone().unwrap_or_default(),
        "claim_stale_after" => duration_text(cfg.claim_stale_after),
        "lock_timeout" => duration_text(cfg.lock_timeout),
        "sidebar_min_width" => cfg.sidebar_min_width.to_string(),
        "detail_min_width" => cfg.detail_min_width.to_string(),
        "list_lines" => cfg.list_lines.to_string(),
        "hidden_tasks" => cfg
            .hidden_tasks
            .iter()
            .map(|h| h.as_str())
            .collect::<Vec<_>>()
            .join(","),
        _ => String::new(),
    };
    format!("{name}={value}")
}

/// The key of `config.toml` that `:set!` writes for the option `name`, of
/// `kind`, and its value as TOML text.
pub(crate) fn saved<'a>(cfg: &Config, name: &'a str, kind: Kind) -> Edit<'a> {
    let text = value_text(cfg, name);
    let value = text.split_once('=').map_or("", |(_, v)| v);
    let edit = |key, value| Edit { key, value };
    match kind {
        _ if name == "nu" || name == "rnu" => {
            edit("line_numbers", quoted(cfg.line_numbers.as_str()))
        }
        Kind::Flag => edit(name, (text == name).to_string()),
        Kind::Number => edit(name, value.to_owned()),
        Kind::Value => edit(name, quoted(value)),
        Kind::List => {
            let names: Vec<String> = value
                .split(',')
                .filter(|v| !v.is_empty())
                .map(quoted)
                .collect();
            edit(name, format!("[{}]", names.join(", ")))
        }
    }
}

/// A duration as a short text that `:set` takes back: `2s`, `1m30s`, `4h`,
/// `1500ms`.
pub(crate) fn duration_text(d: Duration) -> String {
    let mut text = precise(d);
    if text.ends_with("m0s") {
        text.truncate(text.len() - 2);
    }
    if text.ends_with("h0m") {
        text.truncate(text.len() - 2);
    }
    text
}

/// The text of `d` in hours, minutes and seconds, or in milliseconds
/// when it is under a second or not whole seconds. Options hold whole
/// milliseconds.
fn precise(d: Duration) -> String {
    let secs = d.as_secs();
    if secs == 0 || d.subsec_millis() != 0 {
        return format!("{}ms", d.as_millis());
    }
    let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
    let mut out = String::new();
    if hours > 0 {
        out += &hours.to_string();
        out += "h";
    }
    if hours > 0 || minutes > 0 {
        out += &minutes.to_string();
        out += "m";
    }
    out += &seconds.to_string();
    out + "s"
}

use std::path::Path;

use toml::de::{DeTable, DeValue};

use super::{
    Config, Filter, Paths, SOURCE, Value, Warning,
    options::{self, string_list},
    quote,
};
use crate::{errs, errs::shown, fsio};

/// Reads the config file named by `paths`. It never fails: each problem
/// becomes a [`Warning`] and the affected option keeps its default.
///
/// A relative config path is opened from `cwd`, and messages keep the path
/// as given.
///
/// With `no_config` nothing is read and the defaults come back, marked.
pub fn load(
    paths: &Paths,
    cwd: &Path,
    no_config: bool,
) -> (Config, Vec<Warning>) {
    let mut cfg = Config::default();
    if no_config {
        cfg.no_config = true;
        return (cfg, Vec::new());
    }
    let data = match fsio::read_in(cwd, &paths.config_file) {
        Ok(Some(data)) => data,
        Ok(None) => {
            let missing = paths.explicit.then(|| {
                let shown = errs::lossy_path(&paths.config_file);
                Warning::config(format!("{shown} not found"))
            });
            return (cfg, missing.into_iter().collect());
        }
        Err(e) => return (cfg, vec![Warning::config(e.message().to_owned())]),
    };
    let warnings = apply_file(&mut cfg, &data, None);
    (cfg, warnings)
}

/// Layers the project file `file` over `cfg` and keeps it as the file
/// to save to: it sets only what it names,
/// a filter or hint replaces the one of the same name, and the options
/// only the home config sets are refused. Warnings name `file`, opened
/// from `cwd` when relative.
pub fn layer_project(
    cfg: &mut Config,
    file: &Path,
    cwd: &Path,
) -> Vec<Warning> {
    cfg.project_file = Some(file.to_path_buf());
    match fsio::read_in(cwd, file) {
        Ok(Some(data)) => apply_file(cfg, &data, Some(file)),
        Ok(None) => Vec::new(),
        Err(e) => {
            vec![Warning::new(
                &errs::lossy_path(file),
                e.message().to_owned(),
            )]
        }
    }
}

/// The options a project file may not set.
const HOME_ONLY: [&str; 3] = ["paste_command", "copy_command", "default_file"];

/// Reads a config file into `cfg`; `project` is the path of a project
/// file, `None` for the home one.
fn apply_file(
    cfg: &mut Config,
    data: &[u8],
    project: Option<&Path>,
) -> Vec<Warning> {
    let from = project.map_or_else(|| SOURCE.to_owned(), errs::lossy_path);
    match parse(data) {
        Ok(entries) => apply(cfg, entries, &from, project),
        Err(message) => vec![Warning::new(&from, message)],
    }
}

/// One thing the file sets, with where it starts.
struct Entry {
    start: usize,
    what: What,
}

enum What {
    /// A top-level key that is not `hints` or `filters`.
    Option(String, Value),
    /// A top-level `hints` or `filters` that is not a table.
    NotTable(String),
    /// An entry of `[hints]`.
    Hint(String, Value),
    /// An entry of `[filters]`.
    Filter(String, Value),
}

/// The entries of the file in file order, or the message of the syntax
/// problem.
fn parse(data: &[u8]) -> Result<Vec<Entry>, String> {
    let table = parse_table(data)?;
    let mut entries = Vec::new();
    for (key, value) in table.get_ref() {
        top_entries(&mut entries, key, value);
    }
    entries.sort_by_key(|e| e.start);
    Ok(entries)
}

/// The TOML table of a file, or the `line N: …` message of its first
/// byte that is not UTF-8, its syntax error or its first number out of
/// range.
pub(crate) fn parse_table(
    data: &[u8],
) -> Result<toml::Spanned<DeTable<'_>>, String> {
    let text = utf8_text(data)?;
    let table = DeTable::parse(text).map_err(|e| syntax_message(data, &e))?;
    match range_error(text, data, table.get_ref()) {
        Some(message) => Err(message),
        None => Ok(table),
    }
}

fn utf8_text(data: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(data).map_err(|e| {
        let at = e.valid_up_to();
        let line = line_at(data, at);
        let byte = data[at];
        format!("line {line}: invalid UTF-8 byte: 0x{byte:02x}")
    })
}

/// The `line N: …` message of a TOML syntax error in `data`.
fn syntax_message(data: &[u8], e: &toml::de::Error) -> String {
    let at = e.span().map_or(0, |s| s.start);
    format!("line {}: {}", error_line(data, at), e.message())
}

/// A parsed TOML table: keys and values with their spans.
pub(crate) type Table<'a> = toml::map::Map<Key<'a>, Val<'a>>;

pub(crate) type Key<'a> = toml::Spanned<std::borrow::Cow<'a, str>>;
pub(crate) type Val<'a> = toml::Spanned<DeValue<'a>>;

/// Adds what the top-level `key` sets.
fn top_entries(out: &mut Vec<Entry>, key: &Key<'_>, value: &Val<'_>) {
    let name = key.get_ref().to_string();
    let start = key.span().start;
    if !is_table_option(&name) {
        let what = What::Option(name, convert(value));
        out.push(Entry { start, what });
        return;
    }
    let Some(table) = value.get_ref().as_table() else {
        out.push(Entry {
            start,
            what: What::NotTable(name),
        });
        return;
    };
    for (k, v) in table {
        let entry = k.get_ref().to_string();
        let what = if name == "hints" {
            What::Hint(entry, convert(v))
        } else {
            What::Filter(entry, convert(v))
        };
        out.push(Entry {
            start: k.span().start,
            what,
        });
    }
}

pub(super) fn is_table_option(name: &str) -> bool {
    name == "hints" || name == "filters"
}

/// The value as an option sees it. Tables are not kept.
fn convert(value: &Val<'_>) -> Value {
    match value.get_ref() {
        DeValue::String(s) => Value::Str(s.to_string()),
        DeValue::Boolean(b) => Value::Bool(*b),
        DeValue::Integer(i) => i64::from_str_radix(i.as_str(), i.radix())
            .map_or(Value::Other, Value::Int),
        DeValue::Array(_) => {
            toml_strings(value.get_ref()).map_or(Value::Other, Value::List)
        }
        DeValue::Table(_) | DeValue::Float(_) | DeValue::Datetime(_) => {
            Value::Other
        }
    }
}

/// The strings of an array, or `None` for anything else.
pub fn toml_strings(value: &DeValue<'_>) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|value| value.get_ref().as_str().map(str::to_owned))
        .collect()
}

/// The `line N: … is out of range` message for the first integer that
/// does not fit an `i64` or float that does not fit an `f64` anywhere in
/// `table`, values of unknown keys and nested tables included.
fn range_error(text: &str, data: &[u8], table: &Table<'_>) -> Option<String> {
    let mut first = None;
    for value in table.values() {
        first_out_of_range(value, &mut first);
    }
    let (at, end, kind) = first?;
    let number = &text[at..end];
    Some(format!(
        "line {}: {number} is out of range for {kind}",
        line_at(data, at)
    ))
}

/// Keeps in `first` the start, end and type of the earliest number of
/// `value` that is out of range.
fn first_out_of_range(
    value: &Val<'_>,
    first: &mut Option<(usize, usize, &'static str)>,
) {
    let span = value.span();
    let kind = match value.get_ref() {
        DeValue::Integer(i)
            if i64::from_str_radix(i.as_str(), i.radix()).is_err() =>
        {
            "int64"
        }
        DeValue::Float(f) if is_infinite_literal(f.as_str()) => "float64",
        DeValue::Array(values) => {
            for value in values {
                first_out_of_range(value, first);
            }
            return;
        }
        DeValue::Table(table) => {
            for v in table.values() {
                first_out_of_range(v, first);
            }
            return;
        }
        DeValue::String(_)
        | DeValue::Integer(_)
        | DeValue::Float(_)
        | DeValue::Boolean(_)
        | DeValue::Datetime(_) => return,
    };
    if first.is_none_or(|(at, _, _)| span.start < at) {
        *first = Some((span.start, span.end, kind));
    }
}

/// Whether a float literal is a finite number written too large.
fn is_infinite_literal(literal: &str) -> bool {
    literal.parse::<f64>().is_ok_and(f64::is_infinite)
        && !literal.trim_start_matches(['+', '-']).starts_with("inf")
}

/// The 1-based line of the byte at `offset`.
fn line_at(data: &[u8], offset: usize) -> usize {
    let upto = &data[..offset.min(data.len())];
    upto.split(|&b| b == b'\n').count()
}

/// The line of a syntax error at `offset`. An error at the very end of
/// text that ends in a newline belongs to the line before it.
fn error_line(data: &[u8], offset: usize) -> usize {
    if offset >= data.len() && data.ends_with(b"\n") {
        line_at(data, data.len() - 1)
    } else {
        line_at(data, offset)
    }
}

/// Reads the entries in file order. `from` is the source of the warnings;
/// a `project` file also keeps the home-only options out and is noted as
/// the file of each option it sets.
fn apply(
    cfg: &mut Config,
    entries: Vec<Entry>,
    from: &str,
    project: Option<&Path>,
) -> Vec<Warning> {
    let mut warnings = Vec::new();
    let mut warn =
        |message: String| warnings.push(Warning::new(from, message));
    for Entry { what, .. } in entries {
        match what {
            What::Option(name, _)
                if project.is_some() && HOME_ONLY.contains(&name.as_str()) =>
            {
                warn(format!("{name}: only the home config sets it, ignored"));
            }
            What::Option(name, value) => {
                let problems = add_option(cfg, &name, &value);
                if problems.is_empty() {
                    note_file(cfg, name, project);
                }
                problems.into_iter().for_each(&mut warn);
            }
            What::NotTable(name) => warn(format!("{name}: expected table")),
            What::Hint(mode, value) => {
                add_hint(cfg, &mode, &value).into_iter().for_each(&mut warn);
            }
            What::Filter(name, value) => {
                add_filter(cfg, &name, &value)
                    .into_iter()
                    .for_each(&mut warn);
            }
        }
    }
    warnings
}

/// Notes that the option `name` was set by the project file `project`, or
/// by the home config when there is none.
fn note_file(cfg: &mut Config, name: String, project: Option<&Path>) {
    match project {
        Some(file) => cfg.project_files.insert(name, file.to_path_buf()),
        None => cfg.project_files.remove(&name),
    };
}

/// Reads one option; the problems come back as messages.
fn add_option(cfg: &mut Config, name: &str, value: &Value) -> Vec<String> {
    if name == "wrap" {
        return vec!["wrap is now list_rows".to_owned()];
    }
    let Some(problems) = options::apply(cfg, name, value) else {
        return vec![format!("unknown option {}", quote(name))];
    };
    problems
        .into_iter()
        .map(|p| format!("{name}: {p}"))
        .collect()
}

fn add_hint(cfg: &mut Config, mode: &str, value: &Value) -> Option<String> {
    let Some(list) = string_list(value) else {
        return Some(format!(
            "hints.{}: expected list of strings",
            shown(mode)
        ));
    };
    cfg.hints.insert(mode.to_owned(), list);
    None
}

fn add_filter(cfg: &mut Config, name: &str, value: &Value) -> Option<String> {
    let Value::Str(query) = value else {
        return Some(format!("filters.{}: expected string", shown(name)));
    };
    let filter = Filter {
        name: name.to_owned(),
        query: query.clone(),
    };
    match cfg.filters.iter_mut().find(|f| f.name == name) {
        Some(old) => *old = filter,
        None => cfg.filters.push(filter),
    }
    None
}

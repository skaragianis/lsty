//! The options of `config.toml`, where the file is, and how it is read.
//!
//! A config problem is never an error: the bad entry is ignored, its
//! default is used and a [`Warning`] says so. Nothing here reads the
//! process: the caller passes the variables and the home folder.

use std::{collections::BTreeMap, fmt, path::PathBuf, time::Duration};

use crate::{
    errs::{self, Msg, SetIn},
    sortfield::SortField,
    todotxt::Priority,
};

mod load;
mod options;
mod paths;

#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod paths_tests;

pub(crate) use load::{Key, Table, Val, parse_table};
pub use load::{layer_project, load, toml_strings};
pub use options::{is_option, set};
pub use paths::{Paths, find_paths};

/// The name of the file every warning of this module belongs to.
const SOURCE: &str = "config.toml";

/// The leader key until `leader` says another, and when it is not one key.
pub const DEFAULT_LEADER: char = '\\';

/// How line numbers are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineNumbers {
    /// The current line absolute, the others relative.
    Hybrid,
    /// Every line absolute.
    Absolute,
    /// Every line relative to the current one.
    Relative,
    /// No numbers.
    Off,
}

impl LineNumbers {
    /// Every mode, in the order warnings list them.
    pub(crate) const ALL: [Self; 4] =
        [Self::Hybrid, Self::Absolute, Self::Relative, Self::Off];

    /// The spelling in `config.toml`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hybrid => "hybrid",
            Self::Absolute => "absolute",
            Self::Relative => "relative",
            Self::Off => "off",
        }
    }
}

/// Where the detail panel goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailPosition {
    /// Beside the list when the terminal is wide enough, else below.
    Right,
    /// Always below the list.
    Bottom,
}

impl DetailPosition {
    /// Every position, in the order warnings list them.
    pub(crate) const ALL: [Self; 2] = [Self::Right, Self::Bottom];

    /// The spelling in `config.toml`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }
}

pub use crate::errs::Hidden;

impl Hidden {
    /// Every kind.
    pub(crate) const ALL: [Self; 4] =
        [Self::Later, Self::Blocked, Self::Done, Self::Archive];

    /// The spelling in `config.toml`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Later => "later",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Archive => "archive",
        }
    }
}

/// A saved filter: a name and its query string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    /// The name, as listed in `[filters]`.
    pub name: String,
    /// The query string; not validated here.
    pub query: String,
}

/// Every option of `config.toml`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per option, as the file has them"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// `theme`: a theme name; checked where themes are loaded.
    pub theme: String,
    /// `leader`: one key in key notation; checked where keys are read.
    pub leader: String,
    /// `include_creation`: write a creation date on new tasks.
    pub include_creation: bool,
    /// `auto_archive`: move completed tasks to the done file.
    pub auto_archive: bool,
    /// `keep_priority`: keep the priority of a completed task.
    pub keep_priority: bool,
    /// `keep_adding`: after a new task is written from INSERT mode, start
    /// another below it.
    pub keep_adding: bool,
    /// `inherit_project`: a new task starts with the projects of the task
    /// it is opened next to.
    pub inherit_project: bool,
    /// `inherit_context`: the same for the contexts.
    pub inherit_context: bool,
    /// `mouse`: ask the terminal for mouse reports and act on them; off,
    /// the mouse is ignored.
    pub mouse: bool,
    /// `default_priority`: the priority of new tasks, if any (`A`-`Z`).
    pub default_priority: Option<Priority>,
    /// `priority_range`: the last letter of the priority range (`A`-`Z`).
    pub priority_range: Priority,
    /// `upcoming_days`: 1 to 9999.
    pub upcoming_days: u64,
    /// `hidden_tasks`: without repeats, in the order given.
    pub hidden_tasks: Vec<Hidden>,
    /// `sort`: the order the TUI starts with.
    pub sort: SortField,
    /// `show_sidebar`.
    pub show_sidebar: bool,
    /// `sidebar_min_width`.
    pub sidebar_min_width: u64,
    /// `show_detail`.
    pub show_detail: bool,
    /// `list_rows`: the most rows a task takes in the tasks list.
    pub list_rows: u64,
    /// `show_ids`: show the ids of tasks in the id column of the tasks
    /// list, and the `dep:` tags in the text of a row.
    pub show_ids: bool,
    /// `detail_min_width`.
    pub detail_min_width: u64,
    /// `detail_position`.
    pub detail_position: DetailPosition,
    /// `line_numbers`.
    pub line_numbers: LineNumbers,
    /// `lock_timeout`: more than zero.
    pub lock_timeout: Duration,
    /// `claim_stale_after`: more than zero.
    pub claim_stale_after: Duration,
    /// `start_filter`; `None` if unset or empty.
    pub start_filter: Option<String>,
    /// `paste_command`; `None` if unset or empty.
    pub paste_command: Option<String>,
    /// `copy_command`; `None` if unset or empty.
    pub copy_command: Option<String>,
    /// `default_file`; `None` if unset or empty.
    pub default_file: Option<String>,
    /// `[hints]`: mode name to action names; checked where hints are used.
    pub hints: BTreeMap<String, Vec<String>>,
    /// `[filters]`, in the order the file lists them.
    pub filters: Vec<Filter>,
    /// The project config layered over the home one, when one applies.
    pub project_file: Option<PathBuf>,
    /// For each option a project file set, the file; an option the home
    /// config (or nothing) set has no entry.
    pub project_files: BTreeMap<String, PathBuf>,
    /// Set when `--no-config` left the user's files unread.
    pub no_config: bool,
}

impl Config {
    /// The `warnings` of loading the theme, with the one about its name
    /// put against the project file that set it.
    pub fn theme_warnings(&self, mut warnings: Vec<Warning>) -> Vec<Warning> {
        let Some(file) = self.project_files.get("theme") else {
            return warnings;
        };
        for w in &mut warnings {
            if matches!(&w.source, SetIn::File(f) if f == SOURCE) {
                w.source = SetIn::File(errs::lossy_path(file));
            }
        }
        warnings
    }
}

impl Default for Config {
    /// The built-in value of every option.
    fn default() -> Self {
        Self {
            theme: "catppuccin-frappe".to_owned(),
            leader: DEFAULT_LEADER.to_string(),
            include_creation: true,
            auto_archive: false,
            keep_priority: true,
            keep_adding: false,
            inherit_project: true,
            inherit_context: false,
            mouse: true,
            default_priority: None,
            priority_range: Priority::D,
            upcoming_days: 7,
            hidden_tasks: vec![Hidden::Later, Hidden::Archive, Hidden::Done],
            sort: SortField::File,
            show_sidebar: true,
            sidebar_min_width: 80,
            show_detail: true,
            list_rows: 3,
            show_ids: true,
            detail_min_width: 120,
            detail_position: DetailPosition::Right,
            line_numbers: LineNumbers::Hybrid,
            lock_timeout: Duration::from_secs(2),
            claim_stale_after: Duration::from_hours(4),
            start_filter: None,
            paste_command: None,
            copy_command: None,
            default_file: None,
            hints: BTreeMap::new(),
            filters: Vec::new(),
            project_file: None,
            project_files: BTreeMap::new(),
            no_config: false,
        }
    }
}

/// A value as `config.toml` or `:set` gives it to an option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `true` or `false`.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A string.
    Str(String),
    /// A list of strings.
    List(Vec<String>),
    /// A value of a kind no option accepts: a float, a date, a table, a
    /// list holding anything but strings.
    Other,
}

/// A config problem that was ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// Where the value the warning is about was set: the environment or
    /// a file, the line going into `said`.
    pub source: SetIn,
    /// What is wrong and what was done about it.
    pub said: Msg,
}

impl Warning {
    /// A warning about `source`.
    pub fn new(source: &str, said: impl Into<Msg>) -> Self {
        Self {
            source: SetIn::File(source.to_owned()),
            said: said.into(),
        }
    }

    /// A warning about `config.toml`.
    pub fn config(said: impl Into<Msg>) -> Self {
        Self::new(SOURCE, said)
    }

    /// What is wrong, as the command line words it.
    pub fn message(&self) -> String {
        errs::lossy(&self.said.cli())
    }
}

impl fmt::Display for Warning {
    /// The line the CLI prints on stderr:
    /// `lsty: warning: config.toml: auto_archive: expected bool`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "lsty: warning: {}: {}", self.source, self.message())
    }
}
